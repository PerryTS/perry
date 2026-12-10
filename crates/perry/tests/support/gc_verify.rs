//! Moving-GC tests that mean to check evacuation go through this module, so the evacuation
//! verifier is really compiled in and really ran.
//!
//! The verifier lives in the diagnostic collector body, which `perry compile` links in only if
//! `PERRY_GC_DIAG`, `PERRY_GC_VERIFY_EVACUATION` or `PERRY_GC_TRACE` is set WHILE COMPILING
//! (`gc_collector_diagnostics_requested`, optimized_libs/features.rs). Set only at run time the
//! verifier is silent: forced evacuation still moves objects, but nothing checks them. Its pass
//! line, `[gc-verify] minor=N evacuation_ok ...`, prints only under `PERRY_GC_DIAG=1` at run time.
//!
//! Test files include this through `#[path = "support/gc_verify.rs"] mod gc_verify;`.
#![allow(dead_code)]

use std::path::Path;
use std::process::{Command, Output};

/// Environment for the `perry compile` step: compiles the verifier into the program.
pub const COMPILE_ENV: [(&str, &str); 1] = [("PERRY_GC_VERIFY_EVACUATION", "1")];

/// Environment for a verified run: verifier on, and its pass line printed (to stderr).
/// Add `PERRY_GC_FORCE_EVACUATE=1` (or a schedule) so the run moves objects.
pub const RUN_ENV: [(&str, &str); 2] = [
    ("PERRY_GC_VERIFY_EVACUATION", "1"),
    ("PERRY_GC_DIAG", "1"),
];

/// How a verified run moves objects.
#[derive(Clone, Copy, Debug)]
pub enum Verify {
    /// `PERRY_GC_FORCE_EVACUATE=1`: every collection that happens evacuates. Works on the
    /// default archive, but a program that never reaches a safepoint in hot code does no minor
    /// collection and the verifier never runs.
    Forced,
    /// A seeded collection schedule (`PERRY_GC_SCHEDULE_SEED`, rate 1), which implies forced
    /// evacuation and fires collections at safepoints; needs the instrumented archive, so the
    /// compile also sets `PERRY_GC_INSTRUMENTS=1`.
    Scheduled { seed: u32 },
}

impl Verify {
    /// Environment for the `perry compile` step.
    pub fn compile_env(self) -> Vec<(&'static str, &'static str)> {
        let mut env = COMPILE_ENV.to_vec();
        if let Verify::Scheduled { .. } = self {
            env.push(("PERRY_GC_INSTRUMENTS", "1"));
        }
        env
    }

    /// Environment for the run: verifier on, pass line printed, objects moving.
    pub fn run_env(self) -> Vec<(&'static str, String)> {
        let mut env: Vec<(&'static str, String)> = RUN_ENV
            .iter()
            .map(|(k, v)| (*k, v.to_string()))
            .collect();
        match self {
            Verify::Forced => env.push(("PERRY_GC_FORCE_EVACUATE", "1".into())),
            Verify::Scheduled { seed } => {
                env.push(("PERRY_GC_SCHEDULE_SEED", seed.to_string()));
                env.push(("PERRY_GC_SCHEDULE_RATE", "1".into()));
            }
        }
        env
    }
}

/// The seeds the converted tests run under.
pub const SEEDS: [u32; 1] = [1];
pub const SCHEDULED: Verify = Verify::Scheduled { seed: SEEDS[0] };

fn is_pass_line(line: &str) -> bool {
    line.starts_with("[gc-verify] minor=") && line.contains(" evacuation_ok ")
}

/// Lines in `stderr` that report a verifier failure: any `[gc-verify]` line other than the
/// pass line, `verification failed`, `panicked`. (`PERRY_GC_DIAG` also prints routine telemetry
/// such as `[gc-trigger]`; only the verifiers' own lines count.)
pub fn verifier_reports(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|line| {
            !is_pass_line(line)
                && (line.starts_with("[gc-verify]")
                    || line.contains("verification failed")
                    || line.contains("panicked"))
        })
        .collect()
}

/// Panics unless `stderr` of a run made with `RUN_ENV` on a program compiled with
/// `COMPILE_ENV` shows at least one `evacuation_ok` line and no verifier failure line.
pub fn assert_verified(stderr: &str, label: &str) {
    let reports = verifier_reports(stderr);
    assert!(
        reports.is_empty(),
        "[{label}] the evacuation verifier reported:\n{}",
        reports.join("\n")
    );
    assert!(
        stderr.lines().any(is_pass_line),
        "[{label}] the evacuation verifier never ran (compile with PERRY_GC_VERIFY_EVACUATION=1, run with PERRY_GC_DIAG=1):\nstderr (tail):\n{}",
        stderr.lines().rev().take(20).collect::<Vec<_>>().join("\n")
    );
}

/// `assert_verified` on a finished run's stderr.
pub fn assert_output_verified(out: &Output, label: &str) {
    assert_verified(&String::from_utf8_lossy(&out.stderr), label);
}

/// Writes `source` to `dir/main.ts`, compiles it with the verifier compiled in (plus
/// `compile_env`), runs it with `RUN_ENV` plus `run_env`, and panics unless the compile and run
/// succeed and the verifier ran and reported nothing. Returns the run's output: stdout is the
/// program's own, the verifier telemetry is on stderr.
pub fn compile_and_run_verified(
    dir: &Path,
    source: &str,
    compile_env: &[(&str, &str)],
    run_env: &[(&str, &str)],
) -> Output {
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
        .envs(compile_env.iter().copied())
        .envs(COMPILE_ENV)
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
        .envs(run_env.iter().copied())
        .envs(RUN_ENV)
        .output()
        .expect("run compiled binary");
    assert!(
        run.status.success(),
        "compiled binary failed ({:?})\nstderr (tail):\n{}",
        run.status.code(),
        String::from_utf8_lossy(&run.stderr)
            .lines()
            .rev()
            .take(40)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert_output_verified(&run, "verified run");
    run
}
