//! `perry.dynamicCode.exclude` end to end on WASI: a program whose `new Function`
//! body is built at run time keeps working with `intl` excluded (the body's
//! JSON, Math, RegExp and Date code runs), and the excluded `Intl` surface is
//! absent inside the interpreted code, while the same program without the
//! option still sees it. Needs wasi-sdk, wasmtime and a wasm32-wasip1 runtime
//! archive (`scripts/wasi/wasi_build_runtime.py wasm32-wasip1`); a host without
//! them skips, as the toolchain is not part of a plain `cargo test`.
#![cfg(all(unix, feature = "target-wasi"))]

use std::path::PathBuf;
use std::process::Command;

const PROGRAM: &str = r#"
// The body reaches the runtime as a run-time string, the way ajv and
// fast-json-stringify hand theirs over.
const parts: string[] = [
  'const o = JSON.parse(a);',
  'let intl;',
  'try { intl = typeof Intl.NumberFormat; } catch (e) { intl = "threw"; }',
  'return JSON.stringify([Math.max(o.x, 2), /b+/.test("abbc"), new Date(0).getTime(), a.length, intl]);',
];
const render = new Function("a", parts.join(" "));
console.log(render('{"x":5}'));
"#;

fn runtime_dir() -> Option<PathBuf> {
    let dir = std::env::var_os("PERRY_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("CARGO_TARGET_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"))
                .join("wasm32-wasip1/release")
        });
    dir.join("libperry_runtime.a").is_file().then_some(dir)
}

fn tool_available(name: &str, var: &str) -> bool {
    std::env::var_os(var).is_some()
        || Command::new(name)
            .arg("--version")
            .output()
            .is_ok_and(|out| out.status.success())
}

/// Compile `PROGRAM` for WASI preview 1 with the given package.json and run it.
fn run_with(package_json: &str) -> Option<String> {
    let runtime = runtime_dir()?;
    let sdk_ready = std::env::var_os("WASI_SDK_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/opt/wasi-sdk"))
        .join("share/wasi-sysroot")
        .is_dir();
    if !sdk_ready || !tool_available("wasmtime", "WASMTIME") {
        return None;
    }
    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("main.ts"), PROGRAM).unwrap();
    std::fs::write(work.path().join("package.json"), package_json).unwrap();
    let wasm = work.path().join("main.wasm");
    let compiled = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(work.path())
        .args([
            "compile",
            "main.ts",
            "--target",
            "wasi",
            "--wasi-preview",
            "1",
            "--no-cache",
            "-o",
        ])
        .arg(&wasm)
        .env("PERRY_RUNTIME_DIR", runtime)
        .output()
        .expect("run perry compile");
    assert!(
        compiled.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compiled.stdout),
        String::from_utf8_lossy(&compiled.stderr)
    );
    let wasmtime = std::env::var_os("WASMTIME").unwrap_or_else(|| "wasmtime".into());
    let run = Command::new(wasmtime)
        .args(["run", "-W", "exceptions=y"])
        .arg(&wasm)
        .output()
        .expect("run wasmtime");
    assert!(
        run.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    Some(String::from_utf8_lossy(&run.stdout).trim().to_string())
}

#[test]
fn excluded_intl_is_absent_from_interpreted_code_and_the_rest_runs() {
    let Some(without) = run_with(
        r#"{"private": true, "perry": {"dynamicCode": {"exclude": ["intl", "temporal"]}}}"#,
    ) else {
        eprintln!("skipped: wasi-sdk, wasmtime or the wasm32-wasip1 runtime archive is missing");
        return;
    };
    assert_eq!(without, r#"[5,true,0,7,"undefined"]"#);
    let with = run_with(r#"{"private": true}"#).expect("same toolchain");
    assert_eq!(with, r#"[5,true,0,7,"function"]"#);
}

#[test]
fn an_unknown_or_required_group_fails_the_compile_with_the_valid_names() {
    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("main.ts"), "console.log(1);\n").unwrap();
    for (group, expected) in [
        ("icu", "unknown group"),
        ("regex-unicode", "cannot exclude"),
    ] {
        std::fs::write(
            work.path().join("package.json"),
            format!(r#"{{"perry": {{"dynamicCode": {{"exclude": ["{group}"]}}}}}}"#),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_perry"))
            .current_dir(work.path())
            .args([
                "compile",
                "main.ts",
                "--target",
                "wasi",
                "--wasi-preview",
                "1",
                "--no-link",
                "--no-cache",
                "-o",
                "main.o",
            ])
            .output()
            .expect("run perry compile");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{group}: must fail");
        assert!(stderr.contains(expected), "{group}: {stderr}");
        assert!(
            stderr.contains("intl, temporal, diagnostics"),
            "{group}: {stderr}"
        );
    }
}
