//! Production mode (owner 2026-12-17): past its work budget the facts phase
//! claims nothing, the build finishes (exit 0) with one warning, and the
//! binary is the one a build with the pass off makes.

use std::process::Command;

const MAIN_TS: &str = r#"
class P { constructor(public x: number, public y: number) {} }
function sum(ps: P[]): number { let s = 0; for (const p of ps) s += p.x * p.y; return s; }
const ps: P[] = [];
for (let i = 0; i < 100; i++) ps.push(new P(i, i + 1));
console.log(sum(ps));
"#;

fn clean(cmd: &mut Command) -> &mut Command {
    for (key, _) in std::env::vars() {
        if key.starts_with("PERRY_") || key == "NODE_OPTIONS" {
            cmd.env_remove(key);
        }
    }
    cmd
}

fn compile(
    dir: &std::path::Path,
    exe: &str,
    env: &[(&str, &str)],
    args: &[&str],
) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_perry"));
    clean(&mut cmd).current_dir(dir).env("PERRY_NO_CACHE", "1");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.arg("compile")
        .arg("main.ts")
        .arg("-o")
        .arg(dir.join(exe))
        .args(args)
        .output()
        .expect("compile")
}

fn run(dir: &std::path::Path, exe: &str) -> String {
    let mut cmd = Command::new(dir.join(exe));
    let out = clean(&mut cmd).output().expect("run");
    assert!(out.status.success(), "{exe} failed: {:?}", out.status);
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn past_the_budget_the_build_finishes_without_facts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.ts"), MAIN_TS).unwrap();
    let want = "333300\n";

    let full = compile(dir.path(), "full", &[], &[]);
    assert!(
        full.status.success(),
        "{}",
        String::from_utf8_lossy(&full.stderr)
    );
    assert!(!String::from_utf8_lossy(&full.stderr).contains("stopped the whole-program analysis"));
    assert_eq!(run(dir.path(), "full"), want);

    // The variable and the option stop the analysis the same way.
    for (exe, env, args) in [
        ("cut_env", vec![("PERRY_FACTS_MAX_WORK", "1")], vec![]),
        ("cut_opt", vec![], vec!["--facts-budget", "1"]),
    ] {
        let out = compile(dir.path(), exe, &env, &args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{exe}: the build must finish\n{err}");
        assert_eq!(
            err.matches("stopped the whole-program analysis").count(),
            1,
            "{err}"
        );
        assert!(err.contains("runs correctly, but slower"), "{err}");
        assert!(err.contains("--facts-budget"), "{err}");
        assert_eq!(run(dir.path(), exe), want);
    }

    // The same binary as with the pass off.
    let off = compile(dir.path(), "off", &[("PERRY_PROGRAM_FACTS", "0")], &[]);
    assert!(
        off.status.success(),
        "{}",
        String::from_utf8_lossy(&off.stderr)
    );
    let off_opt = compile(dir.path(), "off_opt", &[], &["--facts", "off"]);
    assert!(
        off_opt.status.success(),
        "{}",
        String::from_utf8_lossy(&off_opt.stderr)
    );
    let bytes = |n: &str| std::fs::read(dir.path().join(n)).unwrap();
    assert!(
        bytes("cut_env") == bytes("off"),
        "a stopped analysis must build the facts-off binary"
    );
    assert!(
        bytes("off_opt") == bytes("off"),
        "--facts off is PERRY_PROGRAM_FACTS=0"
    );

    // `unlimited` is no budget: the facts are back.
    let unl = compile(dir.path(), "unl", &[], &["--facts-budget", "unlimited"]);
    assert!(unl.status.success());
    assert!(!String::from_utf8_lossy(&unl.stderr).contains("stopped the whole-program analysis"));
    assert!(
        bytes("unl") == bytes("full"),
        "unlimited = the default for a program under budget"
    );

    // An explicit limit also succeeds in an analysis-only run.
    let m = compile(
        dir.path(),
        "measure",
        &[("PERRY_FACTS_MAX_WORK", "1"), ("PERRY_FACTS_ONLY", "1")],
        &[],
    );
    let err = String::from_utf8_lossy(&m.stderr);
    assert_eq!(m.status.code(), Some(0), "{err}");
    assert!(err.contains("stopped the whole-program analysis"), "{err}");

    let bad = compile(dir.path(), "bad", &[], &["--facts-budget", "lots"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("--facts-budget lots"));
}

#[test]
fn activation_past_the_budget_keeps_dynamic_imports_and_finishes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dep.ts"), "export const n = 41;").unwrap();
    std::fs::write(
        dir.path().join("main.ts"),
        "async function run() { const m = await import('./dep'); console.log(m.n + 1); } run();",
    )
    .unwrap();
    for (exe, cap) in [("profile", "0"), ("higher", "999999999")] {
        let out = compile(
            dir.path(),
            exe,
            &[
                ("PERRY_DYNAMIC_REACH_MAX_WORK", cap),
                ("PERRY_FACTS_PROFILE", "1"),
                ("PERRY_FACTS_REPORT", "1"),
            ],
            &["--facts-budget", "1"],
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(
            err.matches("stopped the whole-program analysis").count(),
            1,
            "{err}"
        );
        assert!(
            err.contains("activation pass stopped at its limit: no facts"),
            "{err}"
        );
        assert!(!err.contains("read/call sites proven"), "{err}");
        assert_eq!(run(dir.path(), exe), "42\n");
    }
}

/// Programs that replace a built-in through a value of its holder, or may:
/// `(name, source, the output of Node)`.
const REPLACED: &[(&str, &str, &str)] = &[
    (
        "each_way_to_store",
        r#"const h: any = { N: Number }; h.N.isInteger = () => "alias";
function param(o: any) { o.from = () => "param"; } param(Array);
function assign(o: any) { Object.assign(o, { abs: () => "assign" }); } assign(Math);
function define(o: any) { Object.defineProperty(o, "stringify", { value: () => "define", configurable: true }); } define(JSON);
function reflect(o: any) { Reflect.set(o, "keys", () => "reflect"); } reflect(Object);
class P { t: any; constructor(t: any) { this.t = t; } set(f: any) { this.t.floor = f; } } new P(Math).set(() => "field");
const out: any[] = [Number.isInteger(1), Array.from([1]), Math.abs(-1), JSON.stringify([1]), Object.keys({ a: 1 }), Math.floor(1.5)];
for (const o of out) console.log(o);"#,
        "alias\nparam\nassign\ndefine\nreflect\nfield\n",
    ),
    (
        "before_after_restored",
        r#"function put(o: any, f: any) { const old = o.max; o.max = f; return old; }
const n = () => Math.max(1, 2);
console.log(n()); const old = put(Math, () => 7); console.log(n()); put(Math, old); console.log(n());"#,
        "2\n7\n2\n",
    ),
    (
        "handed_on_never_written",
        r#"function read(o: any) { return typeof o.min; }
console.log(read(Math), Math.min(3, 2), Math.max(3, 2), Object.keys({ a: 1 }).length);"#,
        "function 2 3 1\n",
    ),
    (
        "computed_method",
        r#"const k = "run"; class C { [k + process.argv.length]() { return Math.min(4, 5); } }
function patch(o: any) { o.min = () => 9; } patch(Math);
console.log((new C() as any)["run" + process.argv.length]());"#,
        "9\n",
    ),
    (
        "global_run_time_key",
        r#"const k = process.argv.length > 0 ? ["Ma", "th"].join("") : "x";
console.log(Math.max(1, 2)); (globalThis as any)[k] = { max: () => "mine" }; console.log(Math.max(1, 2) as any);"#,
        "2\nmine\n",
    ),
    (
        "global_function",
        r#"function patch(o: any) { o.parseInt = () => 5; } patch(globalThis); console.log(parseInt("7"));"#,
        "5\n",
    ),
];

/// With no facts the builtin-write scan decides each direct built-in call: a
/// stopped analysis uses a replacement the program made, and builds the binary
/// the pass off builds.
#[test]
fn past_the_budget_a_replaced_builtin_is_called() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source, want) in REPLACED {
        std::fs::write(dir.path().join("main.ts"), source).unwrap();
        // The switch of the run-time guard changes what the scan records.
        let switch = Some(("PERRY_ALLOW_COMPUTED_BUILTIN_WRITES", "1"));
        let guard_off = ["each_way_to_store", "global_run_time_key"].contains(name);
        for allow in [None, switch].into_iter().take(1 + usize::from(guard_off)) {
            for (exe, var) in [
                ("full", None),
                ("cut", Some(("PERRY_FACTS_MAX_WORK", "1"))),
                ("off", Some(("PERRY_PROGRAM_FACTS", "0"))),
            ] {
                let env: Vec<_> = var.into_iter().chain(allow).collect();
                let out = compile(dir.path(), exe, &env, &[]);
                let err = String::from_utf8_lossy(&out.stderr);
                assert!(out.status.success(), "{name} {exe}: {err}");
                assert_eq!(
                    err.contains("stopped the whole-program analysis"),
                    exe == "cut",
                    "{name} {exe}: {err}"
                );
                assert_eq!(run(dir.path(), exe), *want, "{name} {exe} {allow:?}");
            }
            let bytes = |n: &str| std::fs::read(dir.path().join(n)).unwrap();
            assert!(
                bytes("cut") == bytes("off"),
                "{name} {allow:?}: a stopped analysis must build the facts-off binary"
            );
        }
    }
}

/// A store under a run-time key that a direct call would ignore is refused
/// after a stopped analysis as with the pass off, also when the key becomes a
/// constant only after the scan (an inlined parameter).
#[test]
fn past_the_budget_a_run_time_key_store_is_guarded() {
    let dir = tempfile::tempdir().unwrap();
    for source in [
        r#"function patch(o: any, k: string) { o[k] = () => "mine"; }
try { patch(Array, process.argv.length > 0 ? "isArray" : "x"); console.log("stored"); } catch (e: any) { console.log(e.name); }
console.log(Array.isArray([]) as any);"#,
        r#"function patch(o: any, k: string) { o[k] = () => "mine"; }
try { patch(Array, "isArray"); console.log("stored"); } catch (e: any) { console.log(e.name); }
console.log(Array.isArray([]) as any);"#,
    ] {
        std::fs::write(dir.path().join("main.ts"), source).unwrap();
        for (exe, var) in [
            ("cut", ("PERRY_FACTS_MAX_WORK", "1")),
            ("off", ("PERRY_PROGRAM_FACTS", "0")),
        ] {
            let out = compile(dir.path(), exe, &[var], &[]);
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let got = run(dir.path(), exe);
            assert!(
                ["TypeError\ntrue\n", "stored\nmine\n"].contains(&got.as_str()),
                "{exe}: {got}"
            );
        }
        let bytes = |n: &str| std::fs::read(dir.path().join(n)).unwrap();
        assert!(bytes("cut") == bytes("off"), "{source}");
    }
}

/// A debug build past a budget is the debug build with the pass off, and an
/// explicit budget wins over the debug build's own.
#[test]
fn a_debug_build_past_the_budget_is_the_facts_off_build() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.ts"), MAIN_TS).unwrap();
    let build = |exe: &str, env: &[(&str, &str)], args: &[&str]| {
        let args: Vec<&str> = [&["--debug"], args].concat();
        let out = compile(dir.path(), exe, env, &args);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{exe}: {err}");
        assert_eq!(run(dir.path(), exe), "333300\n");
        (
            std::fs::read(
                dir.path()
                    .join(exe)
                    .with_extension(std::env::consts::EXE_EXTENSION),
            )
            .unwrap(),
            err,
        )
    };
    let (own, own_err) = build("own", &[], &[]);
    let (unlimited, _) = build("unlimited", &[], &["--facts-budget", "unlimited"]);
    let (cut, cut_err) = build("cut", &[("PERRY_FACTS_MAX_WORK", "1")], &[]);
    let (off, off_err) = build("off", &[("PERRY_FACTS_MODE", "off")], &[]);
    assert!(
        own == unlimited,
        "a small program is under the debug budget"
    );
    assert!(cut == off, "past the budget: the facts-off build");
    assert!(own != off, "the program must observe its facts");
    for err in [&own_err, &off_err] {
        assert!(!err.contains("the whole-program analysis"), "{err}");
    }
    assert!(cut_err.contains("work budget of 1 units"), "{cut_err}");
}

/// The memory limit: half of the memory by default, so an ordinary program
/// never meets it. Past it the program is built as with the analysis off,
/// told once, and the next build of the same source does not try again.
#[test]
fn past_the_memory_limit_the_build_finishes_without_facts() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.ts"), MAIN_TS).unwrap();
    let build = |exe: &str, env: &[(&str, &str)], args: &[&str]| {
        let out = compile(dir.path(), exe, env, args);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{exe}: {err}");
        assert_eq!(run(dir.path(), exe), "333300\n");
        let bytes = std::fs::read(
            dir.path()
                .join(exe)
                .with_extension(std::env::consts::EXE_EXTENSION),
        )
        .unwrap();
        (bytes, err)
    };
    let (full, err) = build("full", &[], &[]);
    assert!(!err.contains("whole-program analysis"), "{err}");
    let (off, _) = build("off", &[], &["--facts", "off"]);

    // Less than the compiler holds before the analysis starts.
    let variable = [("PERRY_FACTS_MAX_MEMORY", "0.001")];
    let option = ["--facts-memory", "0.001"];
    for (exe, env, args) in [
        ("cut_env", &variable[..], &[][..]),
        ("cut_opt", &[], &option),
        // The work budget is another limit.
        (
            "cut_both",
            &[],
            &["--facts-memory", "0.001", "--facts-budget", "unlimited"],
        ),
    ] {
        let (cut, err) = build(exe, env, args);
        let told = err.matches("stopped the whole-program analysis").count();
        assert_eq!(told, 1, "{exe}: {err}");
        assert!(err.contains("--facts-memory <GB>"), "{err}");
        assert!(cut == off, "{exe} must be the binary of --facts off");
    }
    let (unlimited, err) = build("unl", &variable, &["--facts-memory", "unlimited"]);
    assert!(!err.contains("whole-program analysis"), "{err}");
    assert!(unlimited == full, "the option wins over the variable");

    // With the cache: the second build knows. Another output name, so the
    // build itself is not the kept one.
    let cached = |exe: &str, args: &[&str]| build(exe, &[("PERRY_NO_CACHE", "0")], args).1;
    assert!(cached("first", &option).contains("stopped the whole-program analysis"));
    let err = cached("second", &option);
    let told = err.matches("skipped the whole-program analysis").count();
    assert_eq!(told, 1, "{err}");
    assert!(err.contains("in an earlier build of this program"), "{err}");
    // No build without the analysis is served as it is: the next one may get
    // more memory, which nothing in its key says.
    for _ in 0..2 {
        assert!(cached("first", &option).contains("skipped the whole-program analysis"));
    }
    // More memory or an edit: it tries again.
    let err = cached("more", &["--facts-memory", "unlimited"]);
    assert!(!err.contains("whole-program analysis"), "{err}");
    let edited = MAIN_TS.replace("p.x * p.y", "p.y * p.x");
    std::fs::write(dir.path().join("main.ts"), edited).unwrap();
    assert!(cached("edited", &option).contains("stopped the whole-program analysis"));

    let bad = compile(dir.path(), "bad", &[], &["--facts-memory", "lots"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("--facts-memory lots"));
}

/// Both passes of the analysis run for a program with a module that only a
/// dynamic import reaches. Whichever of them is stopped, one warning says so.
#[test]
fn a_program_with_a_dynamic_import_and_a_worker_is_told_once() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"import { Worker } from "node:worker_threads";
const w = new Worker(new URL("./w.ts", import.meta.url));
w.on("message", async (n: number) => {
  const late = await import("./late");
  console.log(late.twice(n));
  await w.terminate();
});
"#;
    let worker = r#"import { parentPort } from "node:worker_threads";
parentPort!.postMessage(21);
"#;
    for (name, text) in [
        ("main.ts", main),
        ("w.ts", worker),
        ("late.ts", "export const twice = (n: number) => n * 2;\n"),
    ] {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    for said in ["perry stopped the", "perry skipped the"] {
        let env = [("PERRY_NO_CACHE", "0")];
        let out = compile(dir.path(), "app", &env, &["--facts-memory", "0.001"]);
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{err}");
        assert_eq!(err.matches("whole-program analysis: ").count(), 1, "{err}");
        assert!(err.contains(said), "{said}: {err}");
        assert_eq!(run(dir.path(), "app"), "42\n");
    }
}
