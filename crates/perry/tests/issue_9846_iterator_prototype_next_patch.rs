//! The built-in iterator prototypes are locked in a compiled program (DEC 250):
//! every way of changing `next` is a TypeError and every driver (`for…of`,
//! spread, `Array.from`, a manual call) keeps the builtin.
//!
//! The program is the parity case `language/iterator/iterator-prototype-next-patch`,
//! judged by the same stored answer, here with the default compile options.

use std::path::PathBuf;
use std::process::Command;

const SOURCE: &str =
    include_str!("../../../tests/parity/language/iterator/iterator-prototype-next-patch.ts");

const EXPECTED: &str = include_str!(
    "../../../tests/parity/expected/language/iterator/iterator-prototype-next-patch.txt"
);

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

#[test]
fn locked_iterator_prototypes_keep_the_builtin_next() {
    let dir = tempfile::tempdir().expect("tempdir");
    // A module, as the parity case is: sloppy code ignores a refused write.
    let entry = dir.path().join("iterator_next_patch.mts");
    let output = dir.path().join("iterator_next_patch_bin");
    std::fs::write(&entry, SOURCE).expect("write entry");

    let compile = Command::new(perry_bin())
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );

    let run = Command::new(&output)
        .current_dir(dir.path())
        .output()
        .expect("run compiled binary");
    assert!(
        run.status.success(),
        "compiled binary failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        EXPECTED,
        "output must match tests/parity/expected\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
}
