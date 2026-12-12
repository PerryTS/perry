//! An uncaught exception ends the process without `atexit` handlers, the way
//! `process.exit()` does, and still delivers everything the program wrote:
//! a `process.stdout.write` with no newline, `console.log` lines and the
//! report on stderr, with exit status 1.

use std::process::Command;

fn clean(cmd: &mut Command) -> &mut Command {
    for (key, _) in std::env::vars() {
        if key.starts_with("PERRY_") || key == "NODE_OPTIONS" {
            cmd.env_remove(key);
        }
    }
    cmd
}

#[test]
fn an_uncaught_error_keeps_the_output_written_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.ts");
    std::fs::write(
        &main,
        r#"
process.on("exit", (code) => { console.log("exit listener", code); });
console.log("line one");
process.stdout.write("tail without a newline");
throw new Error("the uncaught one");
"#,
    )
    .unwrap();
    let exe = dir.path().join("main.out");
    let mut compile = Command::new(env!("CARGO_BIN_EXE_perry"));
    let out = clean(&mut compile)
        .current_dir(dir.path())
        .env("PERRY_NO_CACHE", "1")
        .arg("compile")
        .arg(&main)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("compile");
    assert!(
        out.status.success(),
        "compile failed\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Both streams are pipes: block-buffered in C, so nothing reaches them
    // unless the exit path flushes.
    let mut run = Command::new(&exe);
    let ran = clean(&mut run).output().unwrap();
    let stdout = String::from_utf8_lossy(&ran.stdout);
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(
        ran.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(
        stdout, "line one\ntail without a newlineexit listener 1\n",
        "stderr:\n{stderr}"
    );
    assert!(stderr.contains("the uncaught one"), "stderr:\n{stderr}");
}
