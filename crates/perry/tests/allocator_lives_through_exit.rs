//! A thread that outlives `main` can still ask for memory while `perry` exits:
//! mimalloc's destructor, after which it cannot, never runs.
#![cfg(all(any(unix, windows), target_pointer_width = "64"))]

use std::process::Command;

fn allocator_log(args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_perry"))
        .args(args)
        .env("MIMALLOC_VERBOSE", "1")
        .output()
        .expect("run perry");
    let log = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.code(), log)
}

#[test]
fn the_allocator_is_not_taken_down_at_exit() {
    for (args, code) in [
        (&["--version"][..], 0),
        (&["compile", "no-such-file.ts"][..], 1),
    ] {
        let (status, log) = allocator_log(args);
        assert_eq!(status, Some(code), "{log}");
        assert!(log.contains("mimalloc: "), "no allocator log: {log}");
        assert!(!log.contains("process done"), "{log}");
    }
}
