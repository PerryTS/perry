//! A checked build's reports name the commit perry was built from. The perry
//! crate holds it and hands it to codegen when it starts.
//!
//! Sabotage check: drop the `set_compile_sha` call in main.rs and the field
//! reads "unknown".

use std::path::Path;
use std::process::Command;

const PROGRAM: &str = r#"
class Point {
  constructor(public x: number, public y: number) {}
  sum(): number {
    return this.x + this.y;
  }
}
let total = 0;
for (let i = 0; i < process.argv.length; i++) total += new Point(i, 1).sum();
console.log(total);
"#;

#[test]
fn the_reports_name_the_commit_of_the_build() {
    let head = Command::new("git")
        .arg("-C")
        .arg(env!("CARGO_MANIFEST_DIR"))
        .args(["rev-parse", "HEAD"])
        .output();
    let Some(head) = head.ok().filter(|out| out.status.success()) else {
        return; // Not a git checkout: there is no commit to name.
    };
    let head = String::from_utf8(head.stdout).unwrap().trim().to_owned();
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("main.ts");
    std::fs::write(&entry, PROGRAM).unwrap();
    let object = dir.path().join("main.o");
    let out = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir.path())
        .env("PERRY_VERIFY_FACTS", "1")
        .arg("compile")
        .arg(&entry)
        .arg("--no-link")
        .arg("-o")
        .arg(&object)
        .output()
        .expect("run perry compile");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    let named = commits(dir.path());
    assert!(!named.is_empty(), "no report in the objects:\n{said}");
    assert!(named.iter().all(|sha| *sha == head), "{head}: {named:?}");
}

/// The value of every `compile_sha` field in the files of `dir`.
fn commits(dir: &Path) -> Vec<String> {
    const FIELD: &[u8] = b"\"compile_sha\":\"";
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(commits(&path));
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        for (at, _) in bytes
            .windows(FIELD.len())
            .enumerate()
            .filter(|(_, window)| *window == FIELD)
        {
            let value = &bytes[at + FIELD.len()..];
            let end = value.iter().position(|&b| b == b'"').unwrap();
            found.push(String::from_utf8_lossy(&value[..end]).into_owned());
        }
    }
    found
}
