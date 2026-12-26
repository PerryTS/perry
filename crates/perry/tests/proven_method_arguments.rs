//! A method gets a clone for arguments of a known layout, which each call
//! tests first. Where the facts prove the arguments of every call, the method
//! itself reads their fields directly and there is no clone.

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

const VEC: &str = r#"class Vec { constructor(public x: number, public y: number) {}
  add(o: Vec): Vec { return new Vec(this.x + o.x, this.y + o.y); }
  dot(o: Vec): number { return this.x * o.x + this.y * o.y; } }
const vs: Vec[] = []; for (let i = 0; i < 40; i++) vs.push(new Vec(i, i * 0.5));
let sum = new Vec(0, 0), d = 0;
for (let r = 0; r < 50; r++) for (let i = 1; i < vs.length; i++) { sum = sum.add(vs[i]); d += vs[i].dot(vs[i - 1]); }
console.log(sum.x, sum.y, d);
"#;

#[test]
fn proven_arguments_need_no_clone() {
    let dir = tempfile::tempdir().unwrap();
    let (out, ir) = compile(dir.path(), "proven", VEC, &[]);
    assert_eq!(out, "39000 19500 1235000\n");
    assert!(
        !ir.contains("$pshape_args\"") && !ir.contains("$pshape_args("),
        "a clone"
    );
}

/// One call passes an object of another layout, another a subclass.
#[test]
fn other_arguments_read_their_own_fields() {
    let dir = tempfile::tempdir().unwrap();
    let source = format!(
        "{VEC}{}",
        r#"class Far extends Vec { z = 9; get y2() { return this.y; } }
const other: any = { y: 2, pad: 0, x: 3 }; const text: any = { x: "a", y: "b" };
const far = new Far(5, 6); let s = 0;
for (let i = 0; i < 30; i++) { s += vs[i].dot(i % 3 === 0 ? other : i % 3 === 1 ? far : vs[i]); }
console.log(s, vs[2].dot(far), new Vec(1, 2).add(text).x, vs[3].add(far).y);
"#
    );
    let (out, _) = compile(dir.path(), "mixed", &source, &[]);
    assert_eq!(out, "39000 19500 1235000\n5631.25 16 1a 7.5\n");
}
