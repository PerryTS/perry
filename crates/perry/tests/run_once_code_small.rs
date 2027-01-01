//! Code that runs once is compiled small: each access, call and allocation in
//! it is a call of the runtime's complete operation. A loop in such code, and
//! what a loop calls, keeps the fast paths.

use std::path::Path;
use std::process::Command;

/// Compiles `source` and runs it: what it prints, and the LLVM text.
fn compile(dir: &Path, name: &str, source: &str) -> (String, String) {
    let dir = dir.join(name);
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("main.ts"), source).unwrap();
    let exe = dir.join("main.exe");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_perry"));
    for (key, _) in std::env::vars() {
        // The runtime a developer or a build bot points the compiler at stays.
        if key.starts_with("PERRY_") && key != "PERRY_RUNTIME_DIR" {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .current_dir(&dir)
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_SAVE_LL", &dir)
        .args(["compile", "--facts", "off", "main.ts", "-o"])
        .arg(&exe)
        .output()
        .expect("compile");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name}: compile failed\n{err}");
    let ran = Command::new(&exe).output().expect("run");
    assert!(ran.status.success(), "{name}: run failed: {:?}", ran.status);
    let ir = std::fs::read_to_string(dir.join("main_ts.ll")).expect("saved LLVM text");
    (
        String::from_utf8_lossy(&ran.stdout).replace("\r\n", "\n"),
        ir,
    )
}

/// The text of the program's entry function.
fn entry(ir: &str) -> &str {
    let start = ir.find("@main(").expect("an entry function");
    let end = ir[start..].find("\n}").expect("its end");
    &ir[start..start + end]
}

const SETUP: &str = "\
const o: any = { n: 1, add(k: number) { return this.n + k; }, list: [1, 2] };\n\
const b: any = new Uint8Array(4);\n\
let s = 0;\n";
const USE: &str = "b[1] = 3; s += o.n + o.add(2) + o.list.length + b[1] + o.list[1];\n";

#[test]
fn straight_top_level_code_is_small_and_a_loop_in_it_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let print = "console.log(s);\n";
    let (once_out, once) = compile(dir.path(), "once", &format!("{SETUP}{USE}{print}"));
    let (loop_out, looped) = compile(
        dir.path(),
        "loop",
        &format!("{SETUP}for (let i = 0; i < 100; i++) {{ {USE} }}\n{print}"),
    );
    assert_eq!((once_out.as_str(), loop_out.as_str()), ("11\n", "1100\n"));
    let (once, looped) = (entry(&once), entry(&looped));
    for block in ["pget.recv_ok", "msite.probe", "guarded_add."] {
        assert!(!once.contains(block), "`{block}` in code that runs once");
        assert!(looped.contains(block), "no `{block}` in a loop");
    }
}

/// The program names no `Map`, so it defines no `Map.prototype`: the small form
/// must not ask for it where the inline form does not.
#[test]
fn a_map_the_runtime_made_is_read_without_its_prototype() {
    let dir = tempfile::tempdir().unwrap();
    let source = "import { createHistogram } from 'node:perf_hooks';\n\
                  const h: any = createHistogram();\nh.record(5);\n\
                  const p: any = h.percentiles;\n\
                  console.log(p.size, p.get(100), p.has(100), p.set(1, 2) === p, p.delete(1));\n\
                  console.log(p.get(h.max), p.has(h.max));\n";
    let (out, ir) = compile(dir.path(), "map", source);
    assert_eq!(out, "2 5 true true true\nundefined false\n");
    assert!(entry(&ir).contains("@js_bm_lookup("));
}
