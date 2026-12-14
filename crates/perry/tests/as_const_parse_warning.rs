//! Compiling TypeScript that uses `x as const` prints no parse warning.
//!
//! The compile's internal re-parses (the CommonJS require analysis, the class
//! family syntax census, the CJS-END exports scan) parse a TypeScript module as
//! TypeScript: as JavaScript, `as const` recovers with a TS1005 error that the
//! compile prints as "Parse warning: ...".
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn as_const_in_an_entry_and_a_wrapped_dependency_prints_no_parse_warning() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    // A CommonJS TypeScript dependency: wrapped, so its end-exports scan runs.
    std::fs::write(
        root.join("dep.ts"),
        "const k = { b: \"y\" } as const;\nmodule.exports = { k };\n",
    )
    .unwrap();
    let entry = root.join("main.ts");
    std::fs::write(
        &entry,
        "const o = { a: \"x\" } as const;\nconst dep = require(\"./dep.ts\");\nconsole.log(o.a, dep.k.b);\n",
    )
    .unwrap();
    let compiler = PathBuf::from(env!("CARGO_BIN_EXE_perry"));
    let runtime = std::env::var_os("PERRY_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| compiler.parent().unwrap().to_path_buf());
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let binary = root.join(if cfg!(windows) { "app.exe" } else { "app" });
    let compile = Command::new(compiler)
        .env("PERRY_RUNTIME_DIR", runtime)
        .env("PERRY_WORKSPACE_ROOT", workspace)
        .args(["compile", "--no-cache", "--no-auto-optimize"])
        .arg(&entry)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    let diagnostics = String::from_utf8_lossy(&compile.stderr);
    assert!(compile.status.success(), "{diagnostics}");
    assert!(!diagnostics.contains("Parse warning"), "{diagnostics}");
    let native = Command::new(binary).output().unwrap();
    assert!(
        native.status.success(),
        "{}",
        String::from_utf8_lossy(&native.stderr)
    );
    assert_eq!(native.stdout, b"x y\n");
}
