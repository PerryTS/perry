//! A seeded collection schedule for a run that `gc_verify` checks: it implies forced evacuation
//! and fires collections at safepoints. `PERRY_GC_FORCE_EVACUATE=1` alone moves objects only when
//! the program collects by itself, so a hot loop without a safepoint would verify nothing.

use super::gc_verify::{COMPILE_ENV, RUN_ENV};

/// Environment for the `perry compile` step; the schedule needs the instrumented archive.
pub fn compile_env() -> Vec<(&'static str, &'static str)> {
    let mut env = COMPILE_ENV.to_vec();
    env.push(("PERRY_GC_INSTRUMENTS", "1"));
    env
}

/// Environment for the run: verifier on, pass line printed, objects moving.
pub fn run_env(seed: u32) -> Vec<(&'static str, String)> {
    let mut env: Vec<(&'static str, String)> =
        RUN_ENV.iter().map(|(k, v)| (*k, v.to_string())).collect();
    env.push(("PERRY_GC_SCHEDULE_SEED", seed.to_string()));
    env.push(("PERRY_GC_SCHEDULE_RATE", "1".into()));
    env
}
