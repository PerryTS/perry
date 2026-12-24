//! The event loop waits for a near deadline, and does not take a chain of due
//! callbacks for a spinning loop.
//!
//! `PERRY_LOOP_STATS=1` counts the turns that found a deadline due
//! (`zero_budget`) and those of them the #1114 guard slept on
//! (`throttle_sleeps`). A program that only awaits `node:timers/promises` has
//! no agent loop and takes the condvar park, which cut its deadline to whole
//! milliseconds: a timer 0.9 ms away read as due, and the loop turned until
//! the millisecond was over.

use std::path::PathBuf;
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn runtime_dir() -> PathBuf {
    std::env::var_os("PERRY_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| perry_bin().parent().expect("compiler directory").into())
}

/// Compile and run `source`: its `zero_budget` and `throttle_sleeps`.
fn loop_counts(source: &str) -> (u64, u64) {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    std::fs::write(&entry, source).expect("write fixture");
    let output = dir.path().join("main_bin");
    let compile = Command::new(perry_bin())
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_RUNTIME_DIR", runtime_dir())
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&output)
        .env("PERRY_LOOP_STATS", "1")
        .env_remove("PERRY_SPIN_THROTTLE")
        .output()
        .expect("run compiled binary");
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "done\n");
    let count = |name: &str| {
        stderr
            .split_whitespace()
            .find_map(|word| word.strip_prefix(name)?.strip_prefix('=')?.parse().ok())
            .unwrap_or_else(|| panic!("no {name} in {stderr}"))
    };
    (count("zero_budget"), count("throttle_sleeps"))
}

#[test]
fn a_promise_timer_loop_waits_for_its_deadline() {
    for delay in [1, 2] {
        let (due, slept) = loop_counts(&format!(
            r#"import {{ setTimeout as sleep }} from "node:timers/promises";
for (let i = 0; i < 400; i++) await sleep({delay});
console.log("done");
"#
        ));
        assert!(
            due <= 3 * 400,
            "400 waits of {delay} ms found a due deadline {due} times"
        );
        assert_eq!(slept, 0, "the guard slept in a loop of {delay} ms waits");
    }
}

#[test]
fn a_chain_of_due_callbacks_is_not_slowed_down() {
    let (due, slept) = loop_counts(
        r#"import * as crypto from "node:crypto";
import * as fs from "node:fs";
const chain = (start: (done: () => void) => void) =>
  new Promise<void>((resolve) => {
    let ran = 0;
    const next = () => (ran++ < 5000 ? start(next) : resolve());
    next();
  });
await chain((done) => fs.stat(".", () => done()));
await chain((done) => crypto.randomBytes(8, () => done()));
console.log("done");
"#,
    );
    assert!(due <= 2 * 10_000, "10,000 callbacks took {due} due turns");
    assert_eq!(slept, 0, "the guard slept in a chain of callbacks");
}
