//! `--output-type` takes one of five values. Any other value is an error
//! that names it and lists the five, and nothing is compiled.

use std::process::Command;

const KNOWN: [&str; 5] = ["executable", "dylib", "staticlib", "cdylib", "cstaticlib"];

#[test]
fn an_unknown_output_type_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.ts"), "console.log(1);\n").unwrap();
    // With the `compile` command and without it (`perry main.ts ...`).
    for command in [&["compile", "main.ts"][..], &["main.ts"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_perry"))
            .current_dir(dir.path())
            .args(command)
            .args(["--output-type", "nonsense", "-o", "out", "--no-cache"])
            .output()
            .expect("run perry compile");
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success(),
            "{command:?} accepted --output-type nonsense\nstderr:\n{message}"
        );
        assert!(message.contains("'nonsense'"), "{message}");
        assert!(message.contains("--output-type"), "{message}");
        for known in KNOWN {
            assert!(message.contains(known), "{known} is not listed:\n{message}");
        }
        let mut files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        files.sort();
        assert_eq!(files, ["main.ts"], "{command:?} wrote files");
    }
}
