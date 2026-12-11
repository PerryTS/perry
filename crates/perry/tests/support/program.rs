//! Compile one TypeScript entry with the `perry` binary under test and return what it prints.
//! Test files include this through `#[path]`, so each binary uses only some of these functions.
#![allow(dead_code)]

use std::path::Path;
use std::process::{Command, Output};

/// Writes `source` to `dir/main.ts`, compiles and runs it, and returns stdout; both steps must succeed.
pub fn compile_and_run(dir: &Path, source: &str) -> String {
    run_in(dir, source, &[])
}

pub fn compile_and_run_no_cache(dir: &Path, source: &str) -> String {
    run_in(dir, source, &["--no-cache"])
}

pub fn compile_and_run_in_tempdir(source: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    run_in(dir.path(), source, &["--no-cache"])
}

fn run_in(dir: &Path, source: &str, compile_args: &[&str]) -> String {
    let entry = dir.join("main.ts");
    let output = dir.join("main_bin");
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .args(compile_args)
        .output()
        .expect("run perry compile");
    assert_success("perry compile", &compile);
    let run = Command::new(&output)
        .current_dir(dir)
        .output()
        .expect("run compiled binary");
    assert_success("compiled binary", &run);
    String::from_utf8_lossy(&run.stdout).into_owned()
}

fn assert_success(step: &str, out: &Output) {
    assert!(
        out.status.success(),
        "{step} failed\nstatus: {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
