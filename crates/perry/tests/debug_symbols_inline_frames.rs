//! `perry compile --debug-symbols` of a program whose index-specialized method
//! follows its entry into a caller. Both are local to the module and deleted
//! once inlined; the inline chain of the calls copied with them
//! (R-INLINE-FRAMES) goes through the deleted entry's debug scope, which the
//! compile did not know ("has a scope no function owns"). Only a build with
//! debug locations has that scope before the entry is inlined.

use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonicalize workspace root")
}

/// `libperry_runtime.a` of this test's own profile, beside the `perry` binary.
fn runtime_dir() -> PathBuf {
    let dir = Path::new(env!("CARGO_BIN_EXE_perry"))
        .parent()
        .expect("target directory");
    let profile = dir.file_name().and_then(|name| name.to_str()).unwrap();
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut build = Command::new(cargo);
    build
        .current_dir(workspace_root())
        .args(["build", "-p", "perry-runtime", "--profile"])
        .arg(if profile == "debug" { "dev" } else { profile });
    let built = build.output().expect("run cargo build -p perry-runtime");
    assert!(
        built.status.success(),
        "cargo build -p perry-runtime failed\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    dir.to_path_buf()
}

#[test]
fn an_inlined_index_clone_compiles_with_debug_symbols() {
    let source =
        workspace_root().join("tests/parity/language/function/inline_frames_index_clone.ts");
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    std::fs::copy(&source, &entry).expect("copy the program");
    let runtime = runtime_dir();
    let mut outputs = Vec::new();
    for flags in [&[][..], &["--debug-symbols"][..]] {
        let binary = dir.path().join(format!("main_bin{}", flags.len()));
        let compiled = Command::new(env!("CARGO_BIN_EXE_perry"))
            .current_dir(dir.path())
            .arg("compile")
            .arg(&entry)
            .arg("-o")
            .arg(&binary)
            .args(flags)
            .env("PERRY_NO_CACHE", "1")
            .env("PERRY_RUNTIME_DIR", &runtime)
            .output()
            .expect("run perry compile");
        assert!(
            compiled.status.success(),
            "perry compile {flags:?} failed\n{}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        let ran = Command::new(&binary).output().expect("run the program");
        assert!(ran.status.success(), "{flags:?}: {:?}", ran.status);
        outputs.push(String::from_utf8_lossy(&ran.stdout).into_owned());
    }
    assert_eq!(outputs[0], "[1,\"own\",3] [1,\"z\",3] true 3\n");
    assert_eq!(outputs[1], outputs[0]);
}
