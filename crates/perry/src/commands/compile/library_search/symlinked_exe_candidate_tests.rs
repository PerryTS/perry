//! A perry reached through a symlink still finds the archives that ship
//! beside the real binary.

use super::collect_library_candidates_from;
use std::fs;

const LIB: &str = "libperry_runtime.a";

#[test]
fn symlinked_exe_probes_real_binary_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let real_bin = root.join("real").join("bin");
    let link_bin = root.join("link").join("bin");
    fs::create_dir_all(&real_bin).unwrap();
    fs::create_dir_all(&link_bin).unwrap();
    fs::write(real_bin.join("perry"), b"").unwrap();
    fs::write(real_bin.join(LIB), b"").unwrap();
    std::os::unix::fs::symlink(real_bin.join("perry"), link_bin.join("perry")).unwrap();

    let cands = collect_library_candidates_from(LIB, None, Some(&link_bin.join("perry")), None);
    let real = cands.iter().position(|c| *c == real_bin.join(LIB));
    let link = cands.iter().position(|c| *c == link_bin.join(LIB));
    assert!(real.is_some(), "real bin dir missing from {cands:?}");
    assert!(link.is_some(), "invoked bin dir missing from {cands:?}");
    assert!(real < link, "real bin dir must come first in {cands:?}");
}
