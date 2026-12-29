//! A function the whole-program reach calls inactive is compiled small: every
//! access in it is a call of the runtime's complete operation. The small form
//! means the same as the usual one, which `PERRY_FACTS_COLD=all` shows by
//! compiling every body so.

use std::path::Path;
use std::process::Command;

fn clean(cmd: &mut Command) -> &mut Command {
    for (key, _) in std::env::vars() {
        // The runtime a developer or a build bot points the compiler at stays.
        if key.starts_with("PERRY_") && key != "PERRY_RUNTIME_DIR" {
            cmd.env_remove(key);
        }
    }
    cmd
}

/// Compiles `source`: what it prints, and the LLVM text of its module.
fn compile(dir: &Path, name: &str, source: &str, env: &[(&str, &str)]) -> (String, String) {
    let dir = dir.join(name);
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("main.ts"), source).unwrap();
    let exe = dir.join("main.exe");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_perry"));
    let out = clean(&mut cmd)
        .current_dir(&dir)
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_SAVE_LL", &dir)
        .envs(env.iter().copied())
        .args(["compile", "main.ts", "-o"])
        .arg(&exe)
        .output()
        .expect("compile");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name}: compile failed\n{err}");
    let ran = clean(&mut Command::new(&exe)).output().expect("run");
    assert!(ran.status.success(), "{name}: run failed: {:?}", ran.status);
    let ir = std::fs::read_to_string(dir.join("main_ts.ll")).expect("saved LLVM text");
    (
        String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
        ir,
    )
}

/// Lines of the bodies of the function `name`, all its variants.
fn body_lines(ir: &str, name: &str) -> usize {
    let mut lines = 0;
    let mut inside = false;
    for line in ir.lines() {
        if line.starts_with("define ") {
            let symbol = line.split('@').nth(1).unwrap_or_default();
            let symbol = symbol.split('(').next().unwrap_or_default();
            inside = symbol.starts_with("perry_fn_")
                && symbol.split('$').next().unwrap_or_default().ends_with(name);
        }
        lines += usize::from(inside);
        inside &= line != "}";
    }
    lines
}

const NEVER: &str = r#"
function caller() { return never([], 3); }
function never(o: any, n: number): any { let s = o.first + o.second; for (let i = 0; i < n; i++) s = s + o.third * o.fourth - i; return s + o.fifth; }
console.log("done");
"#;

#[test]
fn a_function_that_never_runs_is_compiled_small() {
    let dir = tempfile::tempdir().unwrap();
    let (full_out, full) = compile(dir.path(), "full", NEVER, &[("PERRY_FACTS_COLD", "0")]);
    let (small_out, small) = compile(dir.path(), "small", NEVER, &[]);
    assert_eq!(
        (full_out.as_str(), small_out.as_str()),
        ("done\n", "done\n")
    );
    // What keeps LLVM's optimizer off the body (`inprocess/never_runs.rs`).
    let held = |ir: &str| ir.contains("\"perry-never-runs\"");
    assert!(held(&small) && !held(&full));
    let (full, small) = (body_lines(&full, "__never"), body_lines(&small, "__never"));
    assert!(small > 0, "the body is kept");
    assert!(small * 2 < full, "{small} lines, {full} in the usual form");
}

/// Node's output of the same program.
const RUNS: &str = r#"
class P { n = 1; get twice() { return this.n * 2; } add(o: any) { return this.n + o; } }
function mix(o: any, k: any): any { return o[k] + o.n; }
function sum(xs: any[]): any { let s: any = 0; for (const x of xs) s = s + x; return s; }
const p = new P(); const q: any = { n: "s", 7: "seven" };
console.log(p.twice, p.add(2), p.add("x"), mix(p, "n"), mix(q, 7), mix(q, "gone"));
console.log(sum([1, 2.5, 3]), sum([1, "a", 2]), sum([null, undefined, true]));
let calls = 0; const loud: any = { get n() { calls++; return 4; }, valueOf() { calls++; return 5; } };
console.log(loud.n + loud, loud * 2 - loud, calls, (5 as any) & loud, 1 / (loud - 5));
try { (null as any).n; } catch (e) { console.log(e instanceof TypeError); }
try { console.log((undefined as any) + p.missing.x); } catch (e) { console.log(e instanceof TypeError); }
console.log((3n as any) + 4n, [1, 2, 3].map(x => x * 2 + p.n).join());
"#;
const RUNS_OUT: &str =
    "2 3 1x 2 sevens undefineds\n6.5 1a2 NaN\n9 5 4 5 Infinity\ntrue\ntrue\n7n 3,5,7\n";

#[test]
fn the_small_form_means_the_same() {
    let dir = tempfile::tempdir().unwrap();
    for cold in ["0", "1", "all"] {
        let (out, _) = compile(dir.path(), cold, RUNS, &[("PERRY_FACTS_COLD", cold)]);
        assert_eq!(out, RUNS_OUT, "PERRY_FACTS_COLD={cold}");
    }
}
