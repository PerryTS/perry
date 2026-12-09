//! A `--no-link` static-library compile emits the embedded-assets object that
//! defines `perry_embedded_assets_link_anchor` (the module entry references it),
//! beside `_perry_feature_installs.o`; other output types do not get it.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

fn compile_no_link(dir: &Path, output_type: &str) {
    std::fs::write(dir.join("main.ts"), "console.log(1);\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .args([
            "compile",
            "main.ts",
            "-o",
            "out",
            "--no-auto-optimize",
            "--no-link",
        ])
        .args(["--output-type", output_type])
        .env("PERRY_NO_CACHE", "1")
        .output()
        .expect("run perry compile");
    assert!(
        output.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn staticlib_no_link_defines_the_anchor_with_zero_assets() {
    let dir = tempfile::tempdir().unwrap();
    compile_no_link(dir.path(), "staticlib");
    assert!(dir.path().join("_perry_feature_installs.o").exists());
    let object = dir.path().join("__perry_embedded_assets.o");
    assert!(
        object.exists(),
        "the embedded-assets object must be emitted"
    );
    let nm = Command::new("nm").arg(&object).output().expect("run nm");
    let text = String::from_utf8_lossy(&nm.stdout);
    assert!(
        text.lines().any(|l| {
            l.contains("perry_embedded_assets_link_anchor")
                && l.split_whitespace()
                    .nth(1)
                    .is_some_and(|t| t.eq_ignore_ascii_case("t"))
        }),
        "anchor must be defined:\n{text}"
    );
}

#[test]
fn executable_no_link_emits_no_embedded_assets_object() {
    let dir = tempfile::tempdir().unwrap();
    compile_no_link(dir.path(), "executable");
    assert!(!dir.path().join("__perry_embedded_assets.o").exists());
}
