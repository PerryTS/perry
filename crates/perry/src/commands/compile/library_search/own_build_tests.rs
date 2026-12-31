//! The runtime comes from the build of the running perry when it lies beside
//! the binary, and the stdlib from the directory of the runtime. The files of
//! a case are a list, so no test depends on the cwd, the environment or an
//! installed perry.

use super::missing_stdlib::{missing_stdlib_message, stdlib_elsewhere};
use super::{collect_library_candidates_with, locate_among, stdlib_beside, stdlib_candidates};
use std::path::{Path, PathBuf};

const RUNTIME: &str = if cfg!(windows) {
    "perry_runtime.lib"
} else {
    "libperry_runtime.a"
};
const STDLIB: &str = if cfg!(windows) {
    "perry_stdlib.lib"
} else {
    "libperry_stdlib.a"
};
const CWD_RELEASE: &str = "target/release";
const OWN: &str = "/checkout/target/lane";
const OWN_EXE: &str = "/checkout/target/lane/perry";

fn at(dir: &str, name: &str) -> PathBuf {
    Path::new(dir).join(name)
}

fn pair(dir: &str) -> Vec<PathBuf> {
    vec![at(dir, RUNTIME), at(dir, STDLIB)]
}

/// The first candidate for `name` that is among `files`.
fn find(
    name: &str,
    target: Option<&str>,
    exe: &str,
    overrides: &[PathBuf],
    files: &[PathBuf],
) -> Option<PathBuf> {
    collect_library_candidates_with(name, target, Some(Path::new(exe)), None, overrides)
        .into_iter()
        .find(|candidate| files.contains(candidate))
}

/// The runtime and the stdlib a host compile links.
fn linked(
    exe: &str,
    overrides: &[PathBuf],
    files: &[PathBuf],
) -> (Option<PathBuf>, Option<PathBuf>) {
    let runtime = find(RUNTIME, None, exe, overrides, files);
    let stdlib = runtime.as_deref().and_then(|runtime| {
        stdlib_candidates(runtime, overrides)
            .into_iter()
            .find(|candidate| files.contains(candidate))
    });
    (runtime, stdlib)
}

fn both(dir: &str) -> (Option<PathBuf>, Option<PathBuf>) {
    (Some(at(dir, RUNTIME)), Some(at(dir, STDLIB)))
}

fn runtime_only(dir: &str) -> (Option<PathBuf>, Option<PathBuf>) {
    (Some(at(dir, RUNTIME)), None)
}

#[test]
fn the_archives_beside_the_binary_win_over_the_release_dir_of_the_cwd() {
    let files = [pair(OWN), pair(CWD_RELEASE)].concat();
    assert_eq!(linked(OWN_EXE, &[], &files), both(OWN));
}

#[test]
fn a_lone_runtime_beside_the_binary_wins_and_takes_no_other_stdlib() {
    let mut files = pair(CWD_RELEASE);
    files.push(at(OWN, RUNTIME));
    assert_eq!(linked(OWN_EXE, &[], &files), runtime_only(OWN));
}

#[test]
fn a_lone_stdlib_beside_the_binary_is_not_linked() {
    let mut files = pair(CWD_RELEASE);
    files.push(at(OWN, STDLIB));
    assert_eq!(linked(OWN_EXE, &[], &files), both(CWD_RELEASE));
}

#[test]
fn a_fresh_runtime_in_the_checkout_takes_no_stdlib_of_an_install() {
    let mut files = pair("/usr/local/lib");
    files.push(at(CWD_RELEASE, RUNTIME));
    let exe = "/usr/local/bin/perry";
    assert_eq!(linked(exe, &[], &files), runtime_only(CWD_RELEASE));
}

#[test]
fn an_override_directory_wins_over_everything() {
    let overrides = [PathBuf::from("/override")];
    let files = [pair("/override"), pair(OWN), pair(CWD_RELEASE)].concat();
    assert_eq!(linked(OWN_EXE, &overrides, &files), both("/override"));
}

#[test]
fn an_override_directory_with_only_the_runtime_takes_no_other_stdlib() {
    let overrides = [PathBuf::from("/override")];
    let mut files = [pair(OWN), pair(CWD_RELEASE)].concat();
    files.push(at("/override", RUNTIME));
    assert_eq!(
        linked(OWN_EXE, &overrides, &files),
        runtime_only("/override")
    );
}

#[test]
fn a_second_override_directory_may_name_the_stdlib() {
    let overrides = [PathBuf::from("/runtime"), PathBuf::from("/libs")];
    let mut files = pair(OWN);
    files.extend([at("/runtime", RUNTIME), at("/libs", STDLIB)]);
    assert_eq!(
        linked(OWN_EXE, &overrides, &files),
        (Some(at("/runtime", RUNTIME)), Some(at("/libs", STDLIB)))
    );
    // The one beside the runtime goes first.
    files.push(at("/runtime", STDLIB));
    assert_eq!(linked(OWN_EXE, &overrides, &files), both("/runtime"));
}

#[test]
fn an_override_directory_with_only_the_stdlib_is_not_mixed_with_another_runtime() {
    let overrides = [PathBuf::from("/override")];
    let mut files = pair(OWN);
    files.push(at("/override", STDLIB));
    assert_eq!(linked(OWN_EXE, &overrides, &files), both(OWN));
}

/// An install with the archives in `lib`, not beside the binary: they are
/// found, and a release dir of the cwd still comes before them.
fn assert_install_keeps_its_order(exe: &str, lib: &str) {
    assert_eq!(linked(exe, &[], &pair(lib)), both(lib));
    let files = [pair(lib), pair(CWD_RELEASE)].concat();
    assert_eq!(linked(exe, &[], &files), both(CWD_RELEASE));
}

#[test]
fn the_npm_layout_keeps_its_order() {
    assert_install_keeps_its_order(
        "/project/node_modules/@perryts/perry-host/bin/perry",
        "/project/node_modules/@perryts/perry-host/lib",
    );
}

#[test]
fn the_homebrew_layout_keeps_its_order() {
    assert_install_keeps_its_order(
        "/opt/homebrew/Cellar/perry/1.0.0/bin/perry",
        "/opt/homebrew/Cellar/perry/1.0.0/lib",
    );
}

#[test]
fn the_install_script_layout_keeps_its_order() {
    assert_install_keeps_its_order("/usr/local/bin/perry", "/usr/local/lib");
}

#[cfg(not(windows))]
#[test]
fn the_debian_layout_keeps_its_order() {
    assert_install_keeps_its_order("/usr/bin/perry", "/usr/lib/perry");
}

#[test]
fn the_docker_layout_links_its_lone_runtime() {
    let files = [at("/usr/local/lib", RUNTIME)];
    assert_eq!(
        linked("/usr/local/bin/perry", &[], &files),
        runtime_only("/usr/local/lib")
    );
}

#[test]
fn an_unpacked_release_archive_links_its_own_archives() {
    let own = "/opt/perry-release";
    let exe = "/opt/perry-release/perry";
    assert_eq!(linked(exe, &[], &pair(own)), both(own));
    let files = [pair(own), pair(CWD_RELEASE)].concat();
    assert_eq!(linked(exe, &[], &files), both(own));
}

#[test]
fn another_archive_beside_the_binary_goes_first_too() {
    let ui = "libperry_ui_gtk4.a";
    let files = [at(OWN, ui), at(CWD_RELEASE, ui)];
    assert_eq!(find(ui, None, OWN_EXE, &[], &files), Some(at(OWN, ui)));
}

#[test]
fn a_cross_target_never_takes_the_host_archives_beside_the_binary() {
    let runtime = "libperry_runtime.a";
    let cross = at("target/aarch64-apple-ios/debug", runtime);
    let files = [at(OWN, runtime), cross.clone()];
    assert_eq!(
        find(runtime, Some("ios"), OWN_EXE, &[], &files),
        Some(cross)
    );
}

#[test]
fn the_stdlib_keeps_the_variant_of_the_runtime() {
    for (runtime, stdlib) in [
        ("lib/libperry_runtime.a", "lib/libperry_stdlib.a"),
        ("lib/perry_runtime.lib", "lib/perry_stdlib.lib"),
        (
            "lib/libperry_runtime_instr.a",
            "lib/libperry_stdlib_instr.a",
        ),
        (
            "lib/libperry_runtime_ios_sim.a",
            "lib/libperry_stdlib_ios_sim.a",
        ),
    ] {
        assert_eq!(stdlib_beside(Path::new(runtime)), Path::new(stdlib));
    }
}

#[test]
fn the_stdlib_is_located_beside_the_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let candidates = stdlib_candidates(&dir.path().join(RUNTIME), &[]);
    assert!(locate_among(candidates.clone(), STDLIB, None).is_err());
    let stdlib = dir.path().join(STDLIB);
    std::fs::write(&stdlib, b"").unwrap();
    let located = locate_among(candidates, STDLIB, None).unwrap();
    assert_eq!(located.candidate, stdlib);
}

/// A runtime without a stdlib, and a stdlib later in the search order.
#[test]
fn a_stdlib_of_another_build_is_named_and_not_taken() {
    let dir = tempfile::tempdir().unwrap();
    let (own, other) = (dir.path().join("own"), dir.path().join("other"));
    for dir in [&own, &other] {
        std::fs::create_dir(dir).unwrap();
        std::fs::write(dir.join(RUNTIME), b"").unwrap();
    }
    let foreign = other.join(STDLIB);
    std::fs::write(&foreign, b"").unwrap();
    let runtime = own.join(RUNTIME);
    let allowed = stdlib_candidates(&runtime, &[]);
    assert!(locate_among(allowed.clone(), STDLIB, None).is_err());

    let searched = vec![own.join(STDLIB), foreign.clone()];
    let found = stdlib_elsewhere(searched, &allowed);
    assert_eq!(found.as_ref(), Some(&foreign));
    let warning = missing_stdlib_message(&runtime, found.as_deref(), None).unwrap();
    for part in [
        format!("Warning: this program needs `{STDLIB}`"),
        format!("Runtime used:    {}\n", runtime.display()),
        format!("Stdlib expected: {}\n", own.join(STDLIB).display()),
        format!("Stdlib not used: {} (", foreign.display()),
        "from another build".to_string(),
        "-p perry-runtime-static -p perry-stdlib-static".to_string(),
        "set PERRY_RUNTIME_DIR to a directory that holds both".to_string(),
    ] {
        assert!(warning.contains(&part), "no `{part}` in {warning}");
    }
}

#[test]
fn a_packed_stdlib_of_another_build_is_named_too() {
    let dir = tempfile::tempdir().unwrap();
    let foreign = dir.path().join(STDLIB);
    assert_eq!(stdlib_elsewhere(vec![foreign.clone()], &[]), None);
    std::fs::write(dir.path().join(format!("{STDLIB}.zst")), b"").unwrap();
    assert_eq!(
        stdlib_elsewhere(vec![foreign.clone()], &[]),
        Some(foreign.clone())
    );
    assert_eq!(
        stdlib_elsewhere(vec![foreign.clone()], std::slice::from_ref(&foreign)),
        None
    );
}

#[test]
fn a_missing_stdlib_fails_only_a_cross_link() {
    let warning = missing_stdlib_message(&at(OWN, RUNTIME), None, None).unwrap();
    assert!(!warning.contains("not used"), "{warning}");
    // A triple no host perry is published for.
    let runtime = at("target/aarch64-linux-android/release", "libperry_runtime.a");
    let error = missing_stdlib_message(&runtime, None, Some("android"))
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with(
            "this program links `libperry_stdlib.a`, which was not found beside the runtime for target `android` (aarch64-linux-android)."
        ),
        "{error}"
    );
    assert!(error.contains(&runtime.display().to_string()), "{error}");
}
