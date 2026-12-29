//! A monomorphized clone keeps the proofs of the body it copies.
//!
//! `readJson<T>(text, fallback: T)` is specialized per object type argument.
//! Each clone body holds the direct namespace call `JSON.parse(text)`, which
//! HIR lowers as the pair `NamespacePatched("JSON") ? globalThis.JSON.parse(..)
//! : JsonParse(..)`. The picker keeps the intrinsic arm only for a proven site
//! offset. The clone used to carry offset 0 on its property reads, so it kept
//! the generic arm and read the global object (`js_get_global_this`), which
//! completes the whole realm on first touch. A copy keeps the source offset
//! of the node it copies, so the clone site is a twin of the original's and
//! shares its proof.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Once;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonicalize workspace root")
}

fn profile() -> &'static str {
    Path::new(env!("CARGO_BIN_EXE_perry"))
        .parent()
        .and_then(|dir| dir.file_name()?.to_str())
        .expect("Perry binary directory")
}

fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PERRY_TEST_RUNTIME_DIR") {
        return PathBuf::from(dir);
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root().join("target"));
    if cfg!(windows) {
        target.join("x86_64-pc-windows-msvc").join(profile())
    } else {
        target.join(profile())
    }
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success(),
        "{label} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn ensure_runtime_archive() {
    static BUILD_RUNTIME: Once = Once::new();
    BUILD_RUNTIME.call_once(|| {
        let dir = runtime_dir();
        let (runtime, stdlib) = if cfg!(windows) {
            ("perry_runtime.lib", "perry_stdlib.lib")
        } else {
            ("libperry_runtime.a", "libperry_stdlib.a")
        };
        if !(dir.join(runtime).is_file() && dir.join(stdlib).is_file()) {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let mut command = Command::new(cargo);
            command.current_dir(workspace_root()).args([
                "build",
                "-p",
                "perry-runtime-static",
                "-p",
                "perry-stdlib-static",
            ]);
            let profile = profile();
            command.args([
                "--profile",
                if profile == "debug" { "dev" } else { profile },
            ]);
            if cfg!(windows) {
                command.args(["--target", "x86_64-pc-windows-msvc"]);
            }
            let build = command.output().expect("build static runtime archives");
            assert_success("static runtime build", &build);
        }
        // The GC effects sidecar beside the archives: perry refuses archives
        // without one in the workspace.
        assert!(
            Command::new("bash")
                .arg(workspace_root().join("scripts/gc_call_effects/sidecars.sh"))
                .args(["--cargo-profile", profile()])
                .status()
                .is_ok_and(|status| status.success()),
            "scripts/gc_call_effects/sidecars.sh failed"
        );
    });
}

/// The bodies of every `define` whose header line contains `marker`.
fn function_bodies<'a>(ir: &'a str, marker: &str) -> Vec<&'a str> {
    ir.match_indices("define ")
        .filter_map(|(start, _)| {
            let line_end = ir[start..].find('\n').map_or(ir.len(), |o| start + o);
            if !ir[start..line_end].contains(marker) {
                return None;
            }
            let end = ir[start..].find("\n}").map_or(ir.len(), |o| start + o);
            Some(&ir[start..end])
        })
        .collect()
}

fn run_in(dir: &Path, program: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> Output {
    let output = Command::new(program)
        .current_dir(dir)
        .args(args)
        .output()
        .expect("spawn");
    assert_success("run", &output);
    output
}

#[test]
fn a_generic_clone_calls_json_parse_without_reading_the_global_object() {
    ensure_runtime_archive();
    let temp = tempfile::tempdir().expect("tempdir");
    let dir = temp.path();
    std::fs::copy(
        workspace_root().join("tests/parity/language/function/generic-clone-namespace-call.ts"),
        dir.join("main.ts"),
    )
    .expect("copy fixture");

    let binary = dir.join("main.bin");
    let compiled = Command::new(perry_bin())
        .current_dir(dir)
        .args(["compile", "main.ts", "-o"])
        .arg(&binary)
        .args(["--no-cache", "--trace", "llvm"])
        .env("PERRY_RUNTIME_DIR", runtime_dir())
        .output()
        .expect("run perry compile");
    assert_success("perry compile", &compiled);

    let node = run_in(dir, "node", &["main.ts"]);
    let perry = run_in(dir, &binary, &[]);
    assert_eq!(
        String::from_utf8_lossy(&perry.stdout),
        String::from_utf8_lossy(&node.stdout),
        "the clones must print what Node prints"
    );

    let ir =
        std::fs::read_to_string(dir.join(".perry-trace/llvm/main_ts.ll")).expect("read LLVM IR");
    // Object type arguments name the clones `readJson$Config`, `readJson$Auth`,
    // `readJson$any` (`$` is spelled `.u24` in the symbol); each may be an
    // entry that forwards to its `$generic` body.
    let clones = function_bodies(&ir, "readJson.u24");
    assert!(
        clones.len() >= 2,
        "expected the object-typed readJson clones in the IR"
    );
    for body in &clones {
        let header = body.lines().next().unwrap_or_default();
        assert!(
            !body.contains("js_get_global_this"),
            "{header} reads the global object for a proven JSON.parse:\n{body}"
        );
    }
    assert!(
        clones.iter().any(|body| body.contains("js_json_parse")),
        "a readJson clone body must call the JSON.parse intrinsic:\n{}",
        clones.join("\n}\n")
    );
}
