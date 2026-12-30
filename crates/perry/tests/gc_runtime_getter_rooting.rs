//! Runtime reads that run a getter in the middle, under a moving collection.
//!
//! Each fixture has a getter (or accessor) that allocates enough to collect,
//! reached from inside a runtime function that goes on using the receiver or
//! the key after the getter returns:
//!
//! * `language/class/gc/class-getter-method-site`: a class getter read at a
//!   method-call site runs inside the class prototype chain walk of
//!   `get_field_by_name_object_tail`, which then checked the template's lost
//!   methods on the receiver it held before the getter.
//! * `node-suite/child_process/gc/spawn-options-getter`: `spawnSync` validates its options
//!   bag field by field (`cp_validate_options`), each field a Get through a
//!   getter, holding one copy of the bag across all of them.
//! * `node-suite/child_process/gc/exec-sync-options-getters`: the sync forms then read the
//!   same bag again to build the command (`cp_apply_options`, its `env` loop,
//!   `cp_read_run_options`, ...).
//! * `node-suite/child_process/gc/sync-args-getters`: the sync forms check and copy the
//!   argument list element by element, each element a Get that can run an
//!   accessor (`cp_validate_args`, `cp_args_from_value`).
//! * `node-suite/child_process/gc/child-process-spawn-validation`: `ChildProcess#spawn` checks
//!   `file`, then `args`, on one copy of the options.
//!
//! Each is compiled with the evacuation verifier and run under the stress line
//! (seeded schedule at rate 1, forced evacuation, the evacuation verifier,
//! from-space protection) for two seeds. A run passes when its output is
//! node's, the schedule moved objects, and the verifier ran and reported
//! nothing. A stale receiver or key faults on the protected from-space.
use std::process::Command;

#[path = "support/gc_schedule.rs"]
mod gc_schedule;
#[path = "support/gc_verify.rs"]
mod gc_verify;

/// Collector knobs a developer's shell could export. Cleared before every
/// compile and run, then this test's own are set.
const GC_ENV_OVERRIDES: &[&str] = &[
    "PERRY_GEN_GC",
    "PERRY_GC_SCAVENGE",
    "PERRY_GC_SCAVENGE_NURSERY_MB",
    "PERRY_GC_MOVING_SAFEPOINT",
    "PERRY_GC_MOVING_LOOP_POLLS",
    "PERRY_GC_FORCE_EVACUATE",
    "PERRY_GC_VERIFY_EVACUATION",
    "PERRY_GC_DIAG",
    "PERRY_GC_STACK_MAP_CROSSCHECK",
    "PERRY_GC_NATIVE_SLOT_VERIFY",
    "PERRY_GC_PROTECT_FROMSPACE",
    "PERRY_GC_PROTECT_FROMSPACE_DEPTH",
    "PERRY_CONSERVATIVE_STACK_SCAN",
    "PERRY_WRITE_BARRIERS",
    "PERRY_GC_INCREMENTAL",
    "PERRY_GC_HEAP_LIMIT",
    "PERRY_GC_SCHEDULE_SEED",
    "PERRY_GC_SCHEDULE_RATE",
];

/// The stress line beside the schedule `gc_schedule` sets.
const STRESS_RUN_ENV: &[(&str, &str)] = &[
    ("PERRY_GC_FORCE_EVACUATE", "1"),
    ("PERRY_GC_PROTECT_FROMSPACE", "1"),
    ("PERRY_GC_MOVING_LOOP_POLLS", "1"),
];

/// The sum of `field=` over the schedule's exit summaries.
fn schedule_total(stderr: &str, field: &str) -> u64 {
    let key = format!("{field}=");
    stderr
        .lines()
        .filter_map(|line| line.strip_prefix("[gc-schedule] done: "))
        .flat_map(str::split_whitespace)
        .filter_map(|f| f.strip_prefix(key.as_str()))
        .filter_map(|n| n.parse::<u64>().ok())
        .sum()
}

fn run_fixture(source: &str, node_oracle: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    std::fs::write(&entry, source).expect("write entry");

    let mut compile = Command::new(env!("CARGO_BIN_EXE_perry"));
    compile
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache");
    for key in GC_ENV_OVERRIDES {
        compile.env_remove(key);
    }
    // The seed only picks the run's schedule; every seed compiles the same.
    compile
        .envs(gc_schedule::compile_env())
        .env("PERRY_GC_MOVING_LOOP_POLLS", "1");
    let compiled = compile.output().expect("run perry compile");
    assert!(
        compiled.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compiled.stdout),
        String::from_utf8_lossy(&compiled.stderr),
    );

    for seed in [1, 2] {
        let mut run = Command::new(&output);
        run.current_dir(dir.path());
        for key in GC_ENV_OVERRIDES {
            run.env_remove(key);
        }
        run.envs(gc_schedule::run_env(seed))
            .envs(STRESS_RUN_ENV.iter().copied());
        let ran = run.output().expect("run compiled binary");
        let stderr = String::from_utf8_lossy(&ran.stderr);
        assert!(
            ran.status.success(),
            "[seed {seed}] compiled binary failed (exit {:?})\nstderr (tail):\n{}",
            ran.status.code(),
            stderr.lines().rev().take(40).collect::<Vec<_>>().join("\n")
        );
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            node_oracle,
            "[seed {seed}] a runtime read used a moved object's old copy\nstderr:\n{stderr}"
        );
        assert!(
            schedule_total(&stderr, "moved_objects") > 0,
            "[seed {seed}] no collection moved anything:\n{stderr}"
        );
        gc_verify::assert_verified(&stderr, &format!("seed {seed}"));
    }
}

#[test]
fn class_getter_at_a_method_site_follows_the_moved_receiver() {
    run_fixture(
        include_str!("../../../tests/parity/language/class/gc/class-getter-method-site.ts"),
        // node tests/parity/language/class/gc/class-getter-method-site.ts
        "27\n",
    );
}

#[test]
fn spawn_options_getters_follow_the_moved_bag() {
    run_fixture(
        include_str!("../../../tests/parity/node-suite/child_process/gc/spawn-options-getter.ts"),
        // node tests/parity/node-suite/child_process/gc/spawn-options-getter.ts
        "9\n",
    );
}

// The command of the fixture is for a POSIX shell.
#[cfg(unix)]
#[test]
fn sync_child_process_options_follow_the_moved_bag() {
    // The fixture's shell prints its working directory with the symlinks
    // resolved, and `/tmp` is one on macOS.
    let tmp = std::fs::canonicalize("/tmp").expect("resolve /tmp");
    let tmp = tmp.to_str().expect("UTF-8 path");
    run_fixture(
        include_str!(
            "../../../tests/parity/node-suite/child_process/gc/exec-sync-options-getters.ts"
        ),
        // node tests/parity/node-suite/child_process/gc/exec-sync-options-getters.ts
        &format!(
            "one0 two0 {tmp}\none0 two0 {tmp}0\none0 two0 {tmp}0\n\
             one1 two1 {tmp}\none1 two1 {tmp}1\none1 two1 {tmp}1\n"
        ),
    );
}

#[test]
fn sync_child_process_arguments_follow_the_moved_list() {
    run_fixture(
        include_str!("../../../tests/parity/node-suite/child_process/gc/sync-args-getters.ts"),
        // node tests/parity/node-suite/child_process/gc/sync-args-getters.ts
        "got00 got10 third0 fourth0\ngot00 got10 third0 fourth0\n\
         got01 got11 third1 fourth1\ngot01 got11 third1 fourth1\n",
    );
}

#[test]
fn child_process_spawn_checks_follow_the_moved_options() {
    run_fixture(
        include_str!(
            "../../../tests/parity/node-suite/child_process/gc/child-process-spawn-validation.ts"
        ),
        // node tests/parity/node-suite/child_process/gc/child-process-spawn-validation.ts
        "ERR_INVALID_ARG_TYPE ERR_INVALID_ARG_TYPE ERR_INVALID_ARG_TYPE\n",
    );
}
