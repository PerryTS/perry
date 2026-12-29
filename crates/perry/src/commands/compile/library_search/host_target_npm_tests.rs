use super::{collect_library_candidates_from, rust_target_triple};
use crate::commands::compile::target_packages::HOST_TRIPLE;

#[test]
fn the_host_target_probes_the_npm_lib_directory() {
    let package = std::path::Path::new("node_modules/@perryts/perry-host");
    let exe = package.join("bin").join("perry");
    let bundled = package.join("lib").join("perry_runtime.lib");
    let probes_lib = |target| {
        collect_library_candidates_from("perry_runtime.lib", target, Some(&exe), None)
            .contains(&bundled)
    };
    assert!(probes_lib(None), "no --target");
    let mut host_targets = 0;
    for target in [
        "linux",
        "linux-arm64",
        "linux-musl",
        "linux-aarch64-musl",
        "macos",
        "windows",
        "windows-aarch64",
        "android",
    ] {
        let host = rust_target_triple(Some(target)) == Some(HOST_TRIPLE);
        host_targets += usize::from(host);
        assert_eq!(probes_lib(Some(target)), host, "--target {target}");
    }
    let expected = match HOST_TRIPLE {
        // `--target macos` is the Apple silicon triple on every host.
        "x86_64-apple-darwin" => 0,
        // `windows` is the host's own architecture.
        "aarch64-pc-windows-msvc" => 2,
        _ => 1,
    };
    assert_eq!(host_targets, expected);
}

#[test]
fn the_compiler_directory_wins_over_development_builds_of_the_checkout() {
    let name = "perry_runtime.lib";
    let exe = std::path::Path::new("checkout/target/perry-dev/perry");
    for target in [None, Some("macos"), Some("linux"), Some("windows")] {
        if target.is_some() && rust_target_triple(target) != Some(HOST_TRIPLE) {
            continue;
        }
        let candidates = collect_library_candidates_from(name, target, Some(exe), None);
        let position = |path: &std::path::Path| {
            candidates
                .iter()
                .position(|candidate| candidate == path)
                .unwrap_or_else(|| panic!("{target:?}: no {path:?} in {candidates:?}"))
        };
        let own = position(&exe.with_file_name(name));
        for profile in ["perry-dev", "debug"] {
            let leftover = position(&std::path::Path::new("target").join(profile).join(name));
            assert!(own < leftover, "{target:?}: {candidates:?}");
        }
    }
}
