//! A compile must not leave its `perry_strip_<pid>` temp directory behind.
//!
//! Every compile that strips a native archive (`node:http` pulls
//! `libperry_ext_http.a`, trimmed to `_libperry_ext_http.a_nosharedeps.lib`)
//! used to leave `$TMPDIR/perry_strip_<pid>/` with full copies of the archive:
//! tens of MB per compile, 88 GB across ~2000 compiles on one build host.

use std::path::PathBuf;
use std::process::Command;

#[test]
fn http_compile_leaves_no_strip_tmp_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let tmp = root.join("tmp");
    std::fs::create_dir(&tmp).unwrap();
    let entry = root.join("h.ts");
    std::fs::write(
        &entry,
        "import * as http from \"node:http\";\nconsole.log(typeof http.createServer);\n",
    )
    .unwrap();
    let output = root.join("h_bin");

    let compile = Command::new(PathBuf::from(env!("CARGO_BIN_EXE_perry")))
        .current_dir(root)
        .env("TMPDIR", &tmp)
        .env("TMP", &tmp)
        .env("TEMP", &tmp)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let left: Vec<_> = std::fs::read_dir(&tmp)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    assert!(
        left.is_empty(),
        "compile left temp entries behind: {left:?}"
    );
}
