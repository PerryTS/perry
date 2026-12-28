//! CTEVAL P1a: the candidate set and the roots-only capture on a small program.
//!
//! `PERRY_CTEVAL=1` compiles the program with the runner; the compiler runs it
//! to the cut and writes `<exe>.cteval.tsv` (the verdicts) and
//! `<exe>.cteval.txt` (the captured roots, per-module totals, cells). Linux
//! x86_64 only: the capture reads the allocators' cells there.

#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::path::Path;
use std::process::Command;

fn compile(dir: &Path, files: &[(&str, &str)]) -> (String, String, String) {
    for (name, src) in files {
        std::fs::write(dir.join(name), src).expect("write source");
    }
    let exe = dir.join("main_bin");
    let out = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .env("PERRY_CTEVAL", "1")
        .args(["compile", "main.ts", "-o"])
        .arg(&exe)
        .arg("--no-cache")
        .output()
        .expect("run perry compile");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "compile failed\n{stderr}");
    let tsv = std::fs::read_to_string(dir.join("main_bin.cteval.tsv")).expect("verdicts");
    let txt = std::fs::read_to_string(dir.join("main_bin.cteval.txt")).unwrap_or_default();
    // Without PERRY_CTEVAL_OUT the runner stays out of the way.
    let run = Command::new(&exe)
        .current_dir(dir)
        .output()
        .expect("run binary");
    assert!(
        run.status.success(),
        "binary failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    (tsv, txt, String::from_utf8_lossy(&run.stdout).into_owned())
}

fn verdict<'a>(tsv: &'a str, module: &str) -> Vec<&'a str> {
    tsv.lines()
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .find(|f| f[0].ends_with(module))
        .unwrap_or_else(|| panic!("no verdict for {module}\n{tsv}"))
}

const TABLE: &str = r#"
export const WIDTHS = new Uint8Array(4);
WIDTHS[0] = 1;
WIDTHS[1] = 2;
WIDTHS[3] = 7;
export const NAMES = new Set(["alpha", "beta"]);
export const GRID = [[1, 2], [3, [4, 5]], []];
export const TOTAL = GRID.length + WIDTHS.length;
"#;

#[test]
fn a_pure_table_module_is_captured_from_its_roots() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (tsv, txt, stdout) = compile(
        dir.path(),
        &[
            ("table.ts", TABLE),
            (
                "main.ts",
                r#"import { WIDTHS, NAMES, GRID, TOTAL } from "./table";
console.log(WIDTHS[3], NAMES.has("beta"), (GRID[1][1] as number[])[1], TOTAL);
"#,
            ),
        ],
    );
    assert_eq!(stdout, "7 true 5 7\n");
    let table = verdict(&tsv, "table_ts");
    assert_eq!(table[1], "yes", "{tsv}");
    assert_eq!(verdict(&tsv, "main_ts")[2], "entry");
    // The dump: the four module globals, each a cell or the number.
    let roots: Vec<&str> = txt.lines().filter(|l| l.starts_with("root\t")).collect();
    assert_eq!(roots.len(), 4, "{txt}");
    assert!(roots.iter().any(|r| r.ends_with("\tnumber 7")), "{txt}");
    assert_eq!(
        roots.iter().filter(|r| r.contains("\tcell ")).count(),
        3,
        "{txt}"
    );
    let module = txt
        .lines()
        .find(|l| l.starts_with("module\t") && l.contains("table_ts"))
        .unwrap_or_else(|| panic!("{txt}"));
    // Typed array + its buffer, a Set + its storage, four arrays at least.
    let cells: usize = module
        .split("\tcells ")
        .nth(1)
        .unwrap()
        .split('\t')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(cells >= 7, "{module}");
    eprintln!("{txt}");
}

#[test]
fn an_impure_init_or_import_is_not_a_candidate() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (tsv, _txt, _) = compile(
        dir.path(),
        &[
            ("table.ts", TABLE),
            ("seed.ts", "export const SEED = Math.random();\n"),
            ("clock.ts", "export const T0 = Date.now();\n"),
            ("env.ts", "export const HOME = process.env.HOME;\n"),
            (
                "user.ts",
                "import { SEED } from \"./seed\";\nexport const S2 = [SEED, 2];\n",
            ),
            (
                "shape.ts",
                "export class Point { x = 1; }\nexport const ORIGIN = 3;\n",
            ),
            (
                "main.ts",
                r#"import { WIDTHS } from "./table";
import { T0 } from "./clock";
import { HOME } from "./env";
import { S2 } from "./user";
import { Point, ORIGIN } from "./shape";
console.log(WIDTHS[3], typeof T0, typeof HOME, S2.length, new Point().x + ORIGIN);
"#,
            ),
        ],
    );
    assert_eq!(verdict(&tsv, "table_ts")[1], "yes", "{tsv}");
    for m in ["seed_ts", "clock_ts", "env_ts"] {
        let v = verdict(&tsv, m);
        assert!(v[1] == "no" && v[2].starts_with("trip:"), "{m}: {tsv}");
    }
    assert_eq!(
        verdict(&tsv, "user_ts")[2],
        "dep:".to_owned() + verdict(&tsv, "seed_ts")[0],
        "{tsv}"
    );
    assert_eq!(verdict(&tsv, "shape_ts")[2], "class", "{tsv}");
}

fn image_status(dir: &Path, module: &str) -> String {
    let tsv = std::fs::read_to_string(dir.join("main_bin.cteval.image.tsv")).unwrap_or_default();
    tsv.lines()
        .find(|l| l.split('\t').next().is_some_and(|m| m.ends_with(module)))
        .map(|l| l.split('\t').nth(1).unwrap_or("").to_owned())
        .unwrap_or_else(|| panic!("no image status for {module}\n{tsv}"))
}

/// The dispatch gate: a by-value method call is allowed in a candidate (the
/// runner link wraps the dispatch entry), and at run time the native it
/// resolves decides. `push` is declared pure (`Array.prototype.push`), so its
/// module is imaged; `sort` is not, so its module trips and keeps its init.
/// Sabotage twin: `PERRY_CTEVAL_NO_GATE=1` links the runner without the gate,
/// the `sort` module is imaged, and this test fails.
#[test]
fn a_by_value_call_of_an_undeclared_native_trips_its_module() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (tsv, _txt, stdout) = compile(
        dir.path(),
        &[
            (
                "sorts.ts",
                "const box: any[] = [[3, 1, 2], \"s\"];\nexport const ORDER = box[0].sort();\n",
            ),
            (
                "pushes.ts",
                "function grow(x: any, v: number) { x.push(v); return x; }\nexport const LIST = grow([1], 2);\n",
            ),
            (
                "main.ts",
                "import { ORDER } from \"./sorts\";\nimport { LIST } from \"./pushes\";\nconsole.log(ORDER.join(\",\"), LIST.join(\",\"));\n",
            ),
        ],
    );
    assert_eq!(stdout, "1,2,3 1,2\n");
    assert_eq!(verdict(&tsv, "sorts_ts")[1], "yes", "{tsv}");
    assert_eq!(verdict(&tsv, "pushes_ts")[1], "yes", "{tsv}");
    let sorts = image_status(dir.path(), "sorts_ts");
    assert!(
        sorts.starts_with("not-imaged") && sorts.contains("trip:") && sorts.contains("sort"),
        "{sorts}"
    );
    assert_eq!(image_status(dir.path(), "pushes_ts"), "imaged");
}

/// A function value from a read that is not a dispatch: `o.toString` hands
/// back `Object.prototype.toString` with no gate on the way, and the init
/// calls it through a typed parameter (`js_closure_call1`). The
/// call of the value is gated (`js_closure_call*` are dispatch entries), so
/// an undeclared native trips its module whatever produced the value.
/// Sabotage twin: `PERRY_CTEVAL_NO_GATE=1` links the runner without the gate,
/// the `calls` module is imaged, and this test fails.
#[test]
fn a_call_of_an_undeclared_native_value_trips_its_module() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (tsv, _txt, stdout) = compile(
        dir.path(),
        &[
            (
                "calls.ts",
                "function apply(g: (x: number) => string, v: number): string { return g(v); }\nconst o: any = { a: 1 };\nexport const S: string = apply(o.toString, 1);\n",
            ),
            (
                "main.ts",
                "import { S } from \"./calls\";\nconsole.log(S);\n",
            ),
        ],
    );
    assert_eq!(stdout, "[object Undefined]\n");
    assert_eq!(verdict(&tsv, "calls_ts")[1], "yes", "{tsv}");
    let calls = image_status(dir.path(), "calls_ts");
    assert!(
        calls.starts_with("not-imaged")
            && calls.contains("trip:")
            && calls.contains("js_closure_call"),
        "{calls}"
    );
}

/// A module global that is a function object is imaged: the closure's info
/// word (its body's `JsFunctionInfo`) is a link-time reference to the same
/// `$info` symbol in the program, not the runner's address. Before, the word
/// kept the runner's address, the program read a foreign arity and the call
/// threw "Maximum call width exceeded" (and the verify run found the cell's
/// slots differ).
#[test]
fn an_imaged_function_object_names_its_info_in_the_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_tsv, _txt, stdout) = compile(
        dir.path(),
        &[
            (
                "util.ts",
                "export function cached<T>(getter: () => T): () => T {\n  return () => getter();\n}\nexport const flag = cached(() => true);\nexport const pick = <T>(a: T, b: T): T => a;\n",
            ),
            (
                "main.ts",
                "import { flag, pick, cached } from \"./util\";\nconst box = cached(() => 5);\nconsole.log(flag(), pick(5, 6), box(), pick.length);\n",
            ),
        ],
    );
    assert_eq!(stdout, "true 5 5 2\n");
    assert_eq!(image_status(dir.path(), "util_ts"), "imaged");
    let verify = Command::new(dir.path().join("main_bin"))
        .current_dir(dir.path())
        .env("PERRY_CTEVAL_VERIFY", "1")
        .output()
        .expect("run binary (verify)");
    let err = String::from_utf8_lossy(&verify.stderr);
    assert!(
        verify.status.success() && err.contains("attached roots") && err.contains("diffs 0"),
        "{err}"
    );
}

/// A width table (Freehand's `text/width.js`): integer element reads of a
/// module-global `Uint8Array` under bitwise operators (`plane[p] | FLAG`)
/// lower to the int lane (R-TA-I32-LEAF), whose guard exit is the complete
/// keyed read `js_dyn_index_get`. That exit is declared pure, so the module
/// is imaged. Before, the undeclared exit tripped it
/// (`trip:js_dyn_index_get`) and the table was built at every start.
#[test]
fn an_integer_typed_array_read_under_a_bitwise_operator_is_imaged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (tsv, _txt, stdout) = compile(
        dir.path(),
        &[
            (
                "widths.ts",
                "const FLAG = 4;\nconst ranges = [0x20, 0x7e, 2, 0x2600, 0x26ff, FLAG];\nexport const plane = new Uint8Array(0x10000).fill(1);\nfunction mark(start: number, end: number, kind: number): void {\n  for (let p = start; p <= Math.min(end, 0xffff); p++) {\n    plane[p] = kind === FLAG ? plane[p] | FLAG : kind;\n  }\n}\nfor (let i = 0; i < ranges.length; i += 3) {\n  mark(ranges[i] | 0, ranges[i + 1] | 0, ranges[i + 2] | 0);\n}\nexport function kindOf(c: number): number {\n  return c < 0x10000 ? plane[c] | 0 : 1;\n}\n",
            ),
            (
                "main.ts",
                "import { kindOf } from \"./widths\";\nconsole.log(kindOf(0x41), kindOf(0x2601), kindOf(0x3000));\n",
            ),
        ],
    );
    assert_eq!(stdout, "2 5 1\n");
    assert_eq!(verdict(&tsv, "widths_ts")[1], "yes", "{tsv}");
    assert_eq!(image_status(dir.path(), "widths_ts"), "imaged");
    let verify = Command::new(dir.path().join("main_bin"))
        .current_dir(dir.path())
        .env("PERRY_CTEVAL_VERIFY", "1")
        .output()
        .expect("run binary (verify)");
    let err = String::from_utf8_lossy(&verify.stderr);
    assert!(
        verify.status.success() && err.contains("attached roots") && err.contains("diffs 0"),
        "{err}"
    );
}

/// A candidate init that throws marks only its own module: the capture goes
/// on and images the others.
#[test]
fn a_throwing_init_trips_only_its_module() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_tsv, _txt, stdout) = compile(
        dir.path(),
        &[
            (
                "table.ts",
                "export const GRID = [[1, 2], [3]];\nexport const TOTAL = GRID.length + 5;\n",
            ),
            (
                "bad.ts",
                "export const XS: number[] = [1];\nif (XS.length > 0) {\n  throw 7;\n}\n",
            ),
            (
                "main.ts",
                "import { TOTAL } from \"./table\";\nasync function main() {\n  try {\n    await import(\"./bad\");\n    console.log(\"no throw\");\n  } catch (e) {\n    console.log(\"caught\", e);\n  }\n}\nconsole.log(TOTAL);\nmain();\n",
            ),
        ],
    );
    assert_eq!(stdout, "7\ncaught 7\n");
    let bad = image_status(dir.path(), "bad_ts");
    assert!(
        bad.starts_with("not-imaged") && bad.contains("trip:throw"),
        "{bad}"
    );
    assert_eq!(image_status(dir.path(), "table_ts"), "imaged");
}

/// Compile `main.ts` with `PERRY_CTEVAL=1` and return the compiler's stderr;
/// the compile must succeed.
fn compile_stderr(dir: &Path, main: &str) -> String {
    std::fs::write(dir.join("table.ts"), TABLE).expect("write table");
    std::fs::write(dir.join("main.ts"), main).expect("write main");
    let out = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .env("PERRY_CTEVAL", "1")
        .args(["compile", "main.ts", "-o"])
        .arg(dir.join("main_bin"))
        .arg("--no-cache")
        .output()
        .expect("run perry compile");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "compile failed\n{stderr}");
    stderr
}

/// A program that may start another agent is never imaged: its program cells
/// would be the primary agent's, and a worker evaluates its modules itself.
/// Every path that reaches a Worker without naming worker_threads counts.
fn assert_off(main: &str, why: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let stderr = compile_stderr(dir.path(), main);
    assert!(
        stderr.contains(&format!("[cteval] off: {why}")),
        "expected CTEVAL off ({why})\n{stderr}"
    );
    assert!(
        !dir.path().join("main_bin.cteval.tsv").exists(),
        "no verdicts when off"
    );
}

/// The builtin's name built at run time. String concatenation is not enough:
/// the compiler folds `"work" + "er_threads"` into the literal, and the
/// literal alone turns CTEVAL off as "the program has a Worker", so the test
/// would not reach the run-time-name path it is about.
const NAME: &str = "const n = [\"node\", [\"work\", \"er_threads\"].join(\"\")].join(\":\");\n";
/// Every fixture also runs under node (type stripping), which needs the
/// extension on a relative specifier.
const HEAD: &str = "import { WIDTHS } from \"./table.ts\";\n";
const BY_NAME: &str = "the program may resolve a builtin module by a run-time name";

#[test]
fn a_literal_worker_turns_cteval_off() {
    assert_off(
        "import { WIDTHS } from \"./table.ts\";\nimport { isMainThread } from \"node:worker_threads\";\nconsole.log(WIDTHS[3], isMainThread);\n",
        "the program has a Worker",
    );
}

#[test]
fn a_computed_import_turns_cteval_off() {
    assert_off(
        &format!(
            "{HEAD}{NAME}console.log(WIDTHS[3]);\nif (WIDTHS[3] === 0) import(n).then((m: any) => console.log(typeof m));\n"
        ),
        BY_NAME,
    );
}

#[test]
fn a_computed_get_builtin_module_turns_cteval_off() {
    assert_off(
        &format!(
            "{HEAD}{NAME}const wt: any = process.getBuiltinModule(n);\nconsole.log(WIDTHS[3], typeof wt);\n"
        ),
        BY_NAME,
    );
}

#[test]
fn a_loader_held_as_a_value_turns_cteval_off() {
    // A ⊤ callee: the loader is read as a value and called through it.
    assert_off(
        &format!(
            "{HEAD}{NAME}const load: any = process.getBuiltinModule;\nconsole.log(WIDTHS[3], typeof load.call(process, n));\n"
        ),
        BY_NAME,
    );
}

#[test]
fn a_computed_global_read_turns_cteval_off() {
    // A ⊤ callee reached through the global object by a run-time key.
    assert_off(
        &format!(
            "{HEAD}{NAME}const key = [\"pro\", \"cess\"].join(\"\");\nconst p: any = (globalThis as any)[key];\nconsole.log(WIDTHS[3], typeof p.getBuiltinModule(n));\n"
        ),
        BY_NAME,
    );
}

#[test]
fn a_create_require_turns_cteval_off() {
    assert_off(
        &format!(
            "{HEAD}import {{ createRequire }} from \"node:module\";\n{NAME}const r = createRequire(import.meta.url);\nconsole.log(WIDTHS[3], typeof r(n));\n"
        ),
        BY_NAME,
    );
}

#[test]
fn dynamic_code_turns_cteval_off() {
    assert_off(
        "import { WIDTHS } from \"./table.ts\";\nconst src = [\"typeof process.getBuiltinModule\", \"('node:work\" + \"er_threads')\"].join(\"\");\nconsole.log(WIDTHS[3], eval(src));\n",
        BY_NAME,
    );
}

#[test]
fn perry_thread_agents_turn_cteval_off() {
    assert_off(
        "import { WIDTHS } from \"./table.ts\";\nimport { parallelMap } from \"perry/thread\";\nconsole.log(WIDTHS[3], parallelMap([1, 2], (x: number) => x * 2).length);\n",
        "the program starts perry/thread agents",
    );
}

#[test]
fn process_held_as_a_value_turns_cteval_off() {
    assert_off(
        &format!(
            "{HEAD}{NAME}const p: any = process;\nconsole.log(WIDTHS[3], typeof p.getBuiltinModule(n));\n"
        ),
        BY_NAME,
    );
}

#[test]
fn the_global_object_held_as_a_value_turns_cteval_off() {
    assert_off(
        &format!(
            "{HEAD}{NAME}const g: any = globalThis;\nconsole.log(WIDTHS[3], typeof g.process.getBuiltinModule(n));\n"
        ),
        BY_NAME,
    );
}

#[test]
fn the_function_constructor_by_value_turns_cteval_off() {
    // Dynamic code reached without naming `eval` or `Function`.
    assert_off(
        &format!(
            "{HEAD}{NAME}const F: any = (() => 0).constructor;\nconsole.log(WIDTHS[3], typeof F(\"return process\")().getBuiltinModule(n));\n"
        ),
        BY_NAME,
    );
}

#[test]
fn import_meta_held_as_a_value_turns_cteval_off() {
    assert_off(
        &format!(
            "{HEAD}{NAME}const m: any = import.meta;\nconsole.log(WIDTHS[3], typeof m.url);\n"
        ),
        BY_NAME,
    );
}

/// Compile `m.ts` (one export `N`) beside a `main.ts` that prints it, and
/// return the module's image status and the program's output.
fn runtime_call_case(m: &str) -> (String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let (tsv, _txt, stdout) = compile(
        dir.path(),
        &[
            ("m.ts", m),
            (
                "main.ts",
                "import { N } from \"./m\";\nconsole.log(String(N));\n",
            ),
        ],
    );
    assert_eq!(verdict(&tsv, "m_ts")[1], "yes", "{tsv}");
    (image_status(dir.path(), "m_ts"), stdout)
}

/// The runner's runtime checks the callee in the funnel itself, so a native
/// that a declared-pure entry calls from inside the runtime trips its module.
fn assert_runtime_call_trip(status: &str) {
    assert!(
        status.starts_with("not-imaged")
            && status.contains("trip:")
            && status.contains("runtime call of a native function"),
        "{status}"
    );
}

/// ToPrimitive: `p - 1` is the declared-pure `js_dynamic_sub`, whose
/// ToPrimitive calls `p.valueOf`, here `Object.prototype.toString` (a native
/// not declared pure), from inside the runtime. The runner's call funnel
/// trips the module.
/// Sabotage twin: `PERRY_CTEVAL_NO_GATE=1` links the runner with the
/// program's archives (no funnel check), the module is imaged, and this test
/// fails.
#[test]
fn to_primitive_reaching_an_undeclared_native_trips_its_module() {
    let (status, stdout) = runtime_call_case(
        "const o: any = { a: 1 };\nconst p: any = { valueOf: o.toString };\nexport const N: number = p - 1;\n",
    );
    assert_eq!(stdout, "NaN\n");
    assert_runtime_call_trip(&status);
}

/// An iteration callback: the declared-pure `js_array_filter` calls its
/// callback, here `Object.prototype.toString`, from inside the runtime.
/// Sabotage twin: `PERRY_CTEVAL_NO_GATE=1`, the module is imaged, this test
/// fails.
#[test]
fn an_iteration_callback_that_is_an_undeclared_native_trips_its_module() {
    let (status, stdout) = runtime_call_case(
        "const o: any = { a: 1 };\nconst xs: number[] = [1, 2, 3];\nexport const N: number[] = xs.filter(o.toString);\n",
    );
    assert_eq!(stdout, "1,2,3\n");
    assert_runtime_call_trip(&status);
}

/// A native getter run by a read: `o.__proto__` is the declared-pure read,
/// which runs the `Object.prototype.__proto__` getter (a native not declared
/// pure) from inside the runtime.
/// Sabotage twin: `PERRY_CTEVAL_NO_GATE=1`, the module is imaged, this test
/// fails.
#[test]
fn a_native_getter_run_by_a_read_trips_its_module() {
    let (status, stdout) = runtime_call_case(
        "const o: any = { a: 1 };\nexport const N: any = o.__proto__ === null;\n",
    );
    assert_eq!(stdout, "false\n");
    assert_runtime_call_trip(&status);
}

/// Compile `main.ts` beside TABLE with `PERRY_CTEVAL` as given (`None`:
/// unset, the default) and return (compile stderr, the binary's stdout, its
/// stderr under `PERRY_CTEVAL_VERIFY=1`, which names the attached roots of an
/// imaged program).
fn compile_mode(dir: &Path, cteval: Option<&str>) -> (String, String, String) {
    std::fs::write(dir.join("table.ts"), TABLE).expect("write table");
    std::fs::write(
        dir.join("main.ts"),
        "import { WIDTHS, NAMES, TOTAL } from \"./table\";\nconsole.log(WIDTHS[3], NAMES.has(\"beta\"), TOTAL);\n",
    )
    .expect("write main");
    let exe = dir.join("main_bin");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_perry"));
    cmd.current_dir(dir).env_remove("PERRY_CTEVAL");
    if let Some(v) = cteval {
        cmd.env("PERRY_CTEVAL", v);
    }
    let out = cmd
        .args(["compile", "main.ts", "-o"])
        .arg(&exe)
        .arg("--no-cache")
        .output()
        .expect("run perry compile");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "compile failed\n{stderr}");
    let run = Command::new(&exe)
        .current_dir(dir)
        .output()
        .expect("run binary");
    assert!(
        run.status.success(),
        "binary failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let verify = Command::new(&exe)
        .current_dir(dir)
        .env("PERRY_CTEVAL_VERIFY", "1")
        .output()
        .expect("run binary (verify)");
    assert!(
        verify.status.success(),
        "verify run failed: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    (
        stderr,
        String::from_utf8_lossy(&run.stdout).into_owned(),
        String::from_utf8_lossy(&verify.stderr).into_owned(),
    )
}

/// CTEVAL is on by default: with `PERRY_CTEVAL` unset the pure table module is
/// imaged (the verify run attaches its roots and finds no diff), the compile
/// prints nothing about it and leaves no report beside the executable. Needs
/// the runner archives beside the runtime (scripts/build_cteval_runtime.sh).
#[test]
fn cteval_is_on_by_default_and_quiet() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (stderr, stdout, verify) = compile_mode(dir.path(), None);
    assert_eq!(stdout, "7 true 7\n");
    assert!(
        !stderr.contains("[cteval]") && !stderr.contains("CTEVAL"),
        "{stderr}"
    );
    assert!(
        verify.contains("cteval verify: attached roots") && verify.contains("diffs 0"),
        "not imaged by default\ncompile: {stderr}\nverify: {verify}"
    );
    for suffix in [
        ".cteval",
        ".cteval.tsv",
        ".cteval.txt",
        ".cteval.trips",
        ".cteval.image.tsv",
    ] {
        assert!(
            !dir.path().join(format!("main_bin{suffix}")).exists(),
            "default build left main_bin{suffix} beside the executable"
        );
    }
}

/// `PERRY_CTEVAL=0` is the off switch: nothing is imaged and the program runs
/// its inits.
#[test]
fn perry_cteval_zero_turns_it_off() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (stderr, stdout, verify) = compile_mode(dir.path(), Some("0"));
    assert_eq!(stdout, "7 true 7\n");
    assert!(
        !verify.contains("cteval verify: attached"),
        "imaged with PERRY_CTEVAL=0\n{stderr}\n{verify}"
    );
}

/// Helpers that loop over a typed array are copied into the functions of a
/// module that runs at build time: the image holds what the copies computed,
/// and the program goes on with it at run time.
#[test]
fn a_module_with_copied_loop_helpers_is_imaged() {
    let table = r#"// Runs at build time: its helpers are copied into `build` and `mix`.
function fill(a: Uint8Array, n: number, v: number): void { for (let i = 0; i < n; i++) a[i] = (i ^ (v << 1)) & 255; }
function sum(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = s ^ (a[i] << (i & 7)); return s; }
function both(a: Uint8Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s = (s << 1) ^ a[i]; return s; }
function build(v: number): Uint8Array {
  const a = new Uint8Array(6000);
  for (let r = 1; r < 4; r++) { fill(a, 1500 * r, v ^ r); a[r] = sum(a, 40 * r) & 255; a[r + 9] = both(a, 9) & 255; }
  return a;
}
export const table = build(5);
export const small = build(11);
export function mix(n: number): number { let r = 0; for (let j = 0; j < 3; j++) { r = r ^ both(table, n + j); fill(small, n, j + 1); r = r ^ sum(small, n); } return r; }
"#;
    let main = r#"import { table, small, mix } from "./tables.ts";
console.log(table[1], table[2], table[3], table[10], table[21], table[5999], small[4], small[11]);
for (let n = 0; n < 6100; n += 700) console.log(n, mix(n), table[n], small[n]);
"#;
    let expected = "13 14 222 6 25 0 20 27\n0 25 12 16\n700 1403961436 176 172\n1400 -1254440910 116 104\n2100 1420580798 56 36\n2800 -984956232 252 224\n3500 1403729748 160 188\n4200 356161482 100 120\n4900 498 0 0\n5600 0 0 0\n";
    let dir = tempfile::tempdir().expect("tempdir");
    let (_tsv, _txt, stdout) = compile(dir.path(), &[("main.ts", main), ("tables.ts", table)]);
    assert_eq!(image_status(dir.path(), "tables_ts"), "imaged");
    assert_eq!(stdout, expected);
    let out = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .env("PERRY_CTEVAL", "1")
        .env("PERRY_INLINE_LOOP_HELPER", "diag")
        .args(["compile", "main.ts", "-o", "again", "--no-cache"])
        .output()
        .expect("run perry compile");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    for name in ["fill", "sum", "both"] {
        let line = format!("# loop helper {name} copied");
        assert!(stderr.contains(&line), "no copy of {name}\n{stderr}");
    }
}

/// A program that takes uncaught errors evaluates its modules under a trap.
/// Its pure modules run at build time all the same. An error there reaches no
/// listener: the module runs again at run time, where its error does.
#[test]
fn a_program_with_an_uncaught_exception_listener_is_imaged() {
    let table = r#"export const WIDTHS = new Uint8Array(4);
WIDTHS[3] = 7;
export const GRID = [[1, 2], [3, [4, 5]], []];
"#;
    let bad = r#"export const BAD = new Uint8Array(2);
if (BAD.length === 2) throw new Error("bad table");
"#;
    let listener = r#"process.on("uncaughtException", (e) => console.log("caught", (e as Error).message));
"#;
    let main = r#"console.log(WIDTHS[3]);
setTimeout(() => console.log("later"), 1);
throw new Error("top level");
"#;
    for (imports, expected) in [
        ("", "7\ncaught top level\nlater\n"),
        ("import \"./bad.ts\";\n", "caught bad table\n"),
    ] {
        let main = format!(
            "import \"./listener.ts\";\nimport {{ WIDTHS }} from \"./table.ts\";\n{imports}{main}"
        );
        let dir = tempfile::tempdir().expect("tempdir");
        let (_tsv, _txt, stdout) = compile(
            dir.path(),
            &[
                ("table.ts", table),
                ("listener.ts", listener),
                ("bad.ts", bad),
                ("main.ts", main.as_str()),
            ],
        );
        assert_eq!(image_status(dir.path(), "table_ts"), "imaged");
        if !imports.is_empty() {
            assert_eq!(image_status(dir.path(), "bad_ts"), "not-imaged trip:throw");
        }
        assert_eq!(stdout, expected);
    }
}

/// An image holds a large typed array behind its own header, a fresh one has
/// its bytes in a native block: code that knows such an array's length still
/// asks the header where they are (codegen `expr::fixed_owner`).
#[test]
fn a_large_typed_array_of_an_imaged_module_is_read_where_it_is() {
    let dir = tempfile::tempdir().expect("tempdir");
    let main = "import { get, put, sum } from \"./t.ts\";\nconsole.log(get(7), sum());\nput(9, 200);\nconsole.log(get(9), get(6000), sum());\n";
    let table = "const T = new Uint8Array(6000);\nfor (let i = 0; i < 6000; i++) T[i] = (i * 3) & 255;\n\
export function get(i: number): number { return T[i]; }\n\
export function put(i: number, v: number): void { T[i] = v; }\n\
export function sum(): number { let s = 0; for (let i = 0; i < 6000; i++) s += T[i]; return s; }\n";
    let (_tsv, _txt, stdout) = compile(dir.path(), &[("main.ts", main), ("t.ts", table)]);
    assert_eq!(image_status(dir.path(), "t_ts"), "imaged");
    assert_eq!(stdout, "21 762712\n200 undefined 762885\n");
}

/// In an import cycle a module's init calls the entry module, so an image can
/// also hold what entry code makes: the entry asks the header there too.
#[test]
fn a_large_typed_array_that_entry_code_made_at_build_time() {
    let dir = tempfile::tempdir().expect("tempdir");
    let main = "import { table, one, at } from \"./dep.ts\";\n\
export function make(): Uint8Array { const a = new Uint8Array(5000); a[1] = 7; return a; }\n\
export function plain(): Uint8Array { return new Uint8Array(5000); }\n\
const mine = table;\nconst own = one;\n\
function read(i: number): number { return mine[i] + own[i]; }\n\
let s = 0;\nfor (let i = 0; i < 5000; i++) s += read(i);\nconsole.log(s, read(130), at(4999));\n";
    let dep = "import { make, plain } from \"./main.ts\";\nexport const table = make();\nexport const one = plain();\n\
for (let i = 0; i < 5000; i++) table[i] = i & 127;\nexport function at(i: number): number { return table[i]; }\n";
    let (tsv, _txt, stdout) = compile(dir.path(), &[("main.ts", main), ("dep.ts", dep)]);
    assert_eq!(stdout, "317020 2 7\n");
    assert_eq!(verdict(&tsv, "dep_ts")[1], "yes", "{tsv}");
    assert_eq!(image_status(dir.path(), "dep_ts"), "imaged");
}
