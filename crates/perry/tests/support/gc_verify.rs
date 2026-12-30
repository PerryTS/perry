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
//! `gc_schedule.rs` moves objects on a seeded schedule, `gc_verified_run.rs` does the whole run.

/// Environment for the `perry compile` step: compiles the verifier into the program.
pub const COMPILE_ENV: [(&str, &str); 1] = [("PERRY_GC_VERIFY_EVACUATION", "1")];

/// Environment for a verified run: verifier on, and its pass line printed (to stderr).
/// Add `PERRY_GC_FORCE_EVACUATE=1` (or a schedule) so the run moves objects.
pub const RUN_ENV: [(&str, &str); 2] =
    [("PERRY_GC_VERIFY_EVACUATION", "1"), ("PERRY_GC_DIAG", "1")];

fn is_pass_line(line: &str) -> bool {
    line.starts_with("[gc-verify] minor=") && line.contains(" evacuation_ok ")
}

/// Lines in `stderr` that report a verifier failure: any `[gc-verify]` line other than the
/// pass line, `verification failed`, `panicked`. (`PERRY_GC_DIAG` also prints routine telemetry
/// such as `[gc-trigger]`; only the verifiers' own lines count.)
fn verifier_reports(stderr: &str) -> Vec<&str> {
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
