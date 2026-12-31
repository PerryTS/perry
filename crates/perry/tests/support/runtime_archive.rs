//! The runtime archives of the default cargo profile, built if missing, with their
//! GC effects sidecar, for suites that link against them.
//!
//! Not `--profile dev`: at opt-level 0 nothing removes the diagnostics-channel
//! arm from the console functions that never publish, so the effects check of
//! `sidecars.sh` refuses the archive.
//!
//! `panic = "abort"` runs every test in a process of its own, so a `Once` does
//! not keep two tests from writing one sidecar. A file lock does.

use std::path::{Path, PathBuf};
use std::process::Command;

fn is_current(dir: &Path, prefix: &str, ext: &str) -> bool {
    let written = |name: String| std::fs::metadata(dir.join(name)).and_then(|m| m.modified());
    let archive = format!("{prefix}perry_runtime{ext}");
    match (
        written(archive.clone()),
        written(format!("{archive}.gc-effects")),
    ) {
        (Ok(archive), Ok(sidecar)) => sidecar >= archive,
        _ => false,
    }
}

/// The directory for `PERRY_RUNTIME_DIR`. `PERRY_TEST_RUNTIME_DIR` names one
/// that is ready. Archives with a sidecar are used as they are, like the ones
/// of `scripts/dev_build.sh`: a build with other packages would replace them.
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PERRY_TEST_RUNTIME_DIR") {
        return PathBuf::from(dir);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let target = root.join(std::env::var_os("CARGO_TARGET_DIR").unwrap_or("target".into()));
    let (dir, prefix, ext) = if cfg!(windows) {
        (target.join("x86_64-pc-windows-msvc/perry-dev"), "", ".lib")
    } else {
        (target.join("perry-dev"), "lib", ".a")
    };
    std::fs::create_dir_all(&dir).expect("create the archive directory");
    let lock = std::fs::File::create(dir.join(".test-runtime-archive.lock")).expect("lock file");
    lock.lock().expect("lock the archive directory");
    if is_current(&dir, prefix, ext) {
        return dir;
    }

    let mut build = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()));
    build.current_dir(&root).args([
        "build",
        "--profile=perry-dev",
        "-p",
        "perry",
        "-p",
        "perry-runtime-static",
        "-p",
        "perry-stdlib-static",
    ]);
    if cfg!(windows) {
        build.args(["--target", "x86_64-pc-windows-msvc"]);
    }
    assert!(
        build.status().is_ok_and(|status| status.success()),
        "static runtime build failed"
    );
    assert!(
        Command::new("bash")
            .arg(root.join("scripts/gc_call_effects/sidecars.sh"))
            .arg(&dir)
            .status()
            .is_ok_and(|status| status.success()),
        "scripts/gc_call_effects/sidecars.sh failed"
    );
    dir
}
