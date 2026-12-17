//! What a native-library function hands back, and what it does with what it
//! is handed, reaches the program (NATRET1). The package's entry declares its
//! functions as body-less `export declare function` (as @perryts/webgpu
//! does); an import of one is foreign code for the whole-program facts: its
//! result is unknown, the callbacks it is handed run, now or later, and what
//! it is handed may be written. Each program runs with the facts on and under
//! `PERRY_VERIFY_FACTS=1` (a false fact exits 86) and prints what it prints
//! with the facts off.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::path::Path;
use std::process::{Command, Output};

const LIB_C: &str = include_str!("fixtures/native_library_call_flows/natfix.c");
const LIB_TS: &str = include_str!("fixtures/native_library_call_flows/index.ts");
const LIB_JSON: &str = include_str!("fixtures/native_library_call_flows/package.json");
const MAIN: &str = include_str!("fixtures/native_library_call_flows/main.ts");
const MAIN_EXPECTED: &str = include_str!("fixtures/native_library_call_flows/main.expected");
const EXACT: &str = include_str!("fixtures/native_library_call_flows/exact.ts");
const EXACT_EXPECTED: &str = include_str!("fixtures/native_library_call_flows/exact.expected");

fn cc() -> String {
    std::env::var("CC").unwrap_or_else(|_| "cc".to_string())
}

fn run(mut command: Command, what: &str) -> Output {
    let output = command.output().unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(
        output.status.success(),
        "{what}: {:?}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// The fixture package in `root/node_modules/natfix`, or `None` without a C
/// toolchain.
fn package(root: &Path) -> Option<()> {
    for tool in [cc(), "ar".to_string()] {
        if Command::new(&tool).arg("--version").output().is_err() {
            eprintln!("SKIP: {tool} unavailable");
            return None;
        }
    }
    let package = root.join("node_modules/natfix");
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(package.join("natfix.c"), LIB_C).unwrap();
    std::fs::write(package.join("src/index.ts"), LIB_TS).unwrap();
    std::fs::write(package.join("package.json"), LIB_JSON).unwrap();
    run(
        {
            let mut c = Command::new(cc());
            c.current_dir(&package)
                .args(["-c", "-fPIC", "natfix.c", "-o", "natfix.o"]);
            c
        },
        "build natfix",
    );
    run(
        {
            let mut c = Command::new("ar");
            c.current_dir(&package)
                .args(["rcs", "libnatfix.a", "natfix.o"]);
            c
        },
        "archive natfix",
    );
    std::fs::write(
        root.join("package.json"),
        r#"{ "name": "natfix-host", "private": true,
  "perry": { "allow": { "nativeLibrary": ["natfix"] } } }"#,
    )
    .unwrap();
    Some(())
}

/// Compile `main.ts` of `root` with `env` set and run it: (exit code, stdout).
fn compile_run(root: &Path, env: &[(&str, &str)], out: &str) -> (Option<i32>, String) {
    let app = root.join(out);
    let mut compile = Command::new(env!("CARGO_BIN_EXE_perry"));
    compile
        .current_dir(root)
        .env(
            "PERRY_WORKSPACE_ROOT",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        )
        .env("PERRY_ALLOW_PERRY_FEATURES", "1")
        .args(["compile", "main.ts", "--no-cache", "-o"])
        .arg(&app);
    for (k, v) in env {
        compile.env(k, v);
    }
    run(compile, "compile");
    let _ = std::fs::remove_file(root.join("perry.lock"));
    let mut exe = Command::new(&app);
    for (k, v) in env {
        exe.env(k, v);
    }
    let output = exe.output().expect("run");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

fn check(main: &str, expected: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    if package(root).is_none() {
        return;
    }
    std::fs::write(root.join("main.ts"), main).unwrap();
    let (code, out) = compile_run(root, &[], "on");
    assert_eq!(code, Some(0), "facts on: {out}");
    assert_eq!(out, expected, "facts on print what facts off print");
    let (code, out) = compile_run(root, &[("PERRY_VERIFY_FACTS", "1")], "vf");
    assert_eq!(code, Some(0), "verify-facts finds no false fact: {out}");
    assert_eq!(out, expected);
}

#[test]
fn native_library_call_flows_reach_the_program() {
    check(MAIN, MAIN_EXPECTED);
}

#[test]
fn all_primitive_symbol_import_runs_kept_callbacks() {
    check(EXACT, EXACT_EXPECTED);
}
