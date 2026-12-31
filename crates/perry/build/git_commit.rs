//! The commit perry is built from, for the `compile_sha` of the checked-mode
//! reports (`perry_codegen::verify_facts::set_compile_sha`).

use std::path::{Path, PathBuf};
use std::process::Command;

fn git(workspace: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(workspace)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Sets `PERRY_BUILD_GIT_SHA`. A build from a git checkout names its commit or
/// fails; only a build from a source package has none.
pub fn emit(workspace: &Path) {
    println!("cargo:rerun-if-env-changed=PERRY_BUILD_COMMIT");
    let commit = git(workspace, &["rev-parse", "HEAD"]).or_else(|| {
        std::env::var("PERRY_BUILD_COMMIT")
            .ok()
            .map(|commit| commit.trim().to_owned())
            .filter(|commit| !commit.is_empty())
    });
    assert!(
        commit.is_some() || !workspace.join(".git").exists(),
        "`git rev-parse HEAD` fails in {}: make git work there, or name the commit in PERRY_BUILD_COMMIT",
        workspace.display()
    );
    println!(
        "cargo:rustc-env=PERRY_BUILD_GIT_SHA={}",
        commit.as_deref().unwrap_or("unknown")
    );

    let git_path =
        |path: &str| git(workspace, &["rev-parse", "--git-path", path]).map(|p| workspace.join(p));
    // Cargo treats a missing watched path as always changed, so a packed
    // branch ref (no loose file) would rebuild this crate on every build.
    // `logs/HEAD` moves on every commit, including one that recreates the
    // loose ref; `packed-refs` holds the value while the loose ref is absent.
    // Without a reflog only the missing loose ref can see that commit, so it
    // stays watched and the crate rebuilds every time.
    let exists = |path: &PathBuf| path.exists();
    let reflog = git_path("logs/HEAD").filter(exists);
    let loose =
        git(workspace, &["symbolic-ref", "-q", "HEAD"]).and_then(|branch| git_path(&branch));
    let loose_exists = loose.as_ref().is_some_and(exists);
    let packed = (!loose_exists).then(|| git_path("packed-refs")).flatten();
    let loose = loose.filter(|_| loose_exists || reflog.is_none());
    for path in [
        git_path("HEAD").filter(exists),
        reflog,
        loose,
        packed.filter(exists),
    ]
    .into_iter()
    .flatten()
    {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
