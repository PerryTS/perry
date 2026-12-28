//! A located compile error keeps its colours at a terminal (`NO_COLOR` unset),
//! with and without the progress line.
#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::Command;

/// Makes `isatty` say yes for the regular files the test passes as stdout and
/// stderr, and only for those: a pseudo terminal is not available everywhere.
const TERMINAL: &str = r#"
#include <sys/stat.h>
#include <unistd.h>
static int file_is_tty(int fd) {
    struct stat s;
    return fstat(fd, &s) == 0 && S_ISREG(s.st_mode);
}
__attribute__((used, section("__DATA,__interpose")))
static struct { const void *a; const void *b; } swap = {
    (const void *)file_is_tty, (const void *)isatty };
"#;

fn error_line(dir: &Path, flags: &[&str]) -> String {
    let log = dir.join("stderr");
    let status = Command::new(env!("CARGO_BIN_EXE_perry"))
        .arg("compile")
        .arg(dir.join("entry.ts"))
        .args(["--no-cache", "--no-link", "-o"])
        .arg(dir.join("out"))
        .args(flags)
        .env("DYLD_INSERT_LIBRARIES", dir.join("terminal.dylib"))
        .env("TERM", "xterm-256color")
        .env_remove("NO_COLOR")
        .env_remove("PERRY_CODEGEN_PROGRESS")
        .stdin(std::process::Stdio::null())
        .stdout(std::fs::File::create(dir.join("stdout")).unwrap())
        .stderr(std::fs::File::create(&log).unwrap())
        .status()
        .unwrap();
    assert!(!status.success());
    let text = String::from_utf8_lossy(&std::fs::read(&log).unwrap()).into_owned();
    text.lines()
        .find(|line| line.contains("statement is forbidden in strict mode"))
        .unwrap_or_else(|| panic!("no error line in {text:?}"))
        .to_string()
}

#[test]
fn a_compile_error_at_a_terminal_keeps_its_colours() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    std::fs::write(dir.join("entry.ts"), "export {};\nwith ({}) {}\n").unwrap();
    std::fs::write(dir.join("terminal.c"), TERMINAL).unwrap();
    let built = Command::new("cc")
        .args(["-dynamiclib", "-o"])
        .arg(dir.join("terminal.dylib"))
        .arg(dir.join("terminal.c"))
        .status()
        .unwrap();
    assert!(built.success());
    for flags in [&["-v"][..], &[]] {
        let line = error_line(dir, flags);
        assert!(
            line.contains("\x1b["),
            "no colours with {flags:?}: {line:?}"
        );
    }
}
