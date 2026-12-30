//! The stress run of a compiled program: a collection at every birth of a small object, and freed
//! memory that is poisoned and never handed out again. A value the collector does not see is
//! freed at the next birth, and the next use of it ends the program.
//!
//! The switches are those of `scripts/gc/stress.env`, which the parity runner (`parity-gc: stress`)
//! and the scripts read; a test of the parity runner compares the two. They work on every runtime
//! archive, so the compile needs no switch of its own.
//!
//! Test files include this through `#[path = "support/gc_stress.rs"] mod gc_stress;`.
#![allow(dead_code)]

use std::path::Path;
use std::process::{Command, Output};

pub const STRESS: (&str, &str) = ("PHEAP_STRESS", "everyalloc");
pub const POISON: (&str, &str) = ("PHEAP_POISON", "1");

/// Environment of a stress run.
pub const ENV: [(&str, &str); 2] = [STRESS, POISON];

/// The collections a stress run reports, from the `[poison] ... youngs=N fulls=N` line each
/// thread prints when it ends.
pub fn collections(stderr: &str) -> u64 {
    (stderr.lines())
        .filter(|line| line.starts_with("[poison] freed_cells="))
        .flat_map(str::split_whitespace)
        .filter_map(|word| (word.strip_prefix("youngs=")).or_else(|| word.strip_prefix("fulls=")))
        .map(|count| count.parse::<u64>().expect("a count of collections"))
        .sum()
}

/// Panics unless `stderr` shows that the run collected: a run without a collection tests nothing.
pub fn assert_ran(stderr: &str, label: &str) {
    assert!(
        collections(stderr) > 0,
        "[{label}] the stress run did not collect\nstderr (tail):\n{}",
        tail(stderr)
    );
}

/// `assert_ran` on a finished run's stderr.
pub fn assert_output_ran(out: &Output, label: &str) {
    assert_ran(&String::from_utf8_lossy(&out.stderr), label);
}

/// What the program itself wrote to stderr: `stderr` without the lines of the stress run.
pub fn program_stderr(stderr: &str) -> String {
    (stderr.lines())
        .filter(|line| !line.starts_with("[poison] ") || line.starts_with("[poison] FATAL"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(40)..].join("\n")
}

/// Writes `source` to `dir/main.ts`, compiles it, and runs it with `ENV` plus `run_env`. Panics
/// unless both succeed and the run collected. Returns the run's output.
pub fn compile_and_run(dir: &Path, source: &str, run_env: &[(&str, &str)]) -> Output {
    let entry = dir.join("main.ts");
    let binary = dir.join("main_bin");
    std::fs::write(&entry, source).expect("write entry");
    let compile = Command::new(env!("CARGO_BIN_EXE_perry"))
        .current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&binary)
        .arg("--no-cache")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    let run = Command::new(&binary)
        .current_dir(dir)
        .envs(ENV)
        .envs(run_env.iter().copied())
        .output()
        .expect("run compiled binary");
    assert!(
        run.status.success(),
        "compiled binary failed ({:?})\nstderr (tail):\n{}",
        run.status.code(),
        tail(&String::from_utf8_lossy(&run.stderr))
    );
    assert_output_ran(&run, "stress run");
    run
}
