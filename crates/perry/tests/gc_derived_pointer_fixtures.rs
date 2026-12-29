//! Derived GC pointers under a moving collection: the two fixtures of the
//! late statepoint rewrite (rewrite-statepoints-for-gc after the optimizer).
//!
//! * `language/array/gc/derived-push-loop`: the GC owner's push loop. `a[i]` is
//!   read before and after `out.push(...)`, whose growth allocates; every
//!   collection in the loop moves `a`'s element storage. An element address
//!   computed before a safepoint and used after it reads the old copy.
//! * `language/class/gc/receiver-handle-relocation`: the run receiver handle of
//!   `class_guard_memo`, the derived reference with a nonzero offset from its
//!   base. A getter on some receivers runs user code inside the run's miss
//!   call, so a collection moves the receiver while the handle is live.
//! * `language/array/gc/index-append-grow`: R-APPEND-GROW. Index appends into full
//!   arrays grow through `js_array_grow_for_push` right after the stored
//!   value's allocation; the grown head is written back to the binding and
//!   every later read and store goes through it while collections move it.
//!
//! Each is compiled with the evacuation verifier and loop polls, and run under
//! the stress line (seeded schedule at rate 1, forced evacuation, the
//! evacuation verifier, from-space protection) for two seeds. A run passes
//! when its output is node's, the schedule ran at loop polls and moved
//! objects, and the verifier ran and reported nothing. The stack-map side
//! (which of the two has derived entries at all) is the codegen test
//! `native_root_coverage::derived_pointers`.
use std::process::Command;

#[path = "support/gc_stress.rs"]
mod gc_stress;

/// Collector knobs a developer's shell could export. Cleared before every
/// compile and run, then this test's own are set.
const GC_ENV_OVERRIDES: &[&str] = &[
    "PERRY_GEN_GC",
    "PERRY_GC_SCAVENGE",
    "PERRY_GC_SCAVENGE_NURSERY_MB",
    "PERRY_GC_MOVING_SAFEPOINT",
    "PERRY_GC_MOVING_LOOP_POLLS",
    "PHEAP_STRESS",
    "PHEAP_POISON",
    "PERRY_GC_DIAG",
    "PERRY_GC_STACK_MAP_CROSSCHECK",
    "PERRY_CONSERVATIVE_STACK_SCAN",
    "PERRY_WRITE_BARRIERS",
    "PERRY_GC_INCREMENTAL",
    "PERRY_GC_HEAP_LIMIT",
    "PERRY_GC_SCHEDULE_SEED",
    "PERRY_GC_SCHEDULE_RATE",
];

/// The stress line of the late-rewrite design (memory-model.md, the moving
/// collector's verification knobs), beside the schedule `Verify` sets.
const STRESS_RUN_ENV: &[(&str, &str)] = &[
    gc_stress::STRESS,
    gc_stress::POISON,
    ("PERRY_GC_MOVING_LOOP_POLLS", "1"),
];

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
    compile.env("PERRY_GC_MOVING_LOOP_POLLS", "1");
    let compiled = compile.output().expect("run perry compile");
    assert!(
        compiled.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compiled.stdout),
        String::from_utf8_lossy(&compiled.stderr),
    );

    let mut run = Command::new(&output);
    run.current_dir(dir.path());
    for key in GC_ENV_OVERRIDES {
        run.env_remove(key);
    }
    run.envs(STRESS_RUN_ENV.iter().copied());
    let ran = run.output().expect("run compiled binary");
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(
        ran.status.success(),
        "compiled binary failed (exit {:?})\nstderr (tail):\n{}",
        ran.status.code(),
        stderr.lines().rev().take(40).collect::<Vec<_>>().join("\n")
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        node_oracle,
        "a derived pointer read a freed object\nstderr:\n{stderr}"
    );
    gc_stress::assert_ran(&stderr, "stress run");
}

#[test]
fn push_loop_element_reads_follow_the_moved_array() {
    run_fixture(
        include_str!("../../../tests/parity/language/array/gc/derived-push-loop.ts"),
        // node tests/parity/language/array/gc/derived-push-loop.ts
        "813884880\n",
    );
}

#[test]
fn run_receiver_handle_follows_the_moved_receiver() {
    run_fixture(
        include_str!("../../../tests/parity/language/class/gc/receiver-handle-relocation.ts"),
        // node tests/parity/language/class/gc/receiver-handle-relocation.ts
        "24005000\n",
    );
}

#[test]
fn index_append_grow_follows_the_moved_array() {
    run_fixture(
        include_str!("../../../tests/parity/language/array/gc/index-append-grow.ts"),
        // node tests/parity/language/array/gc/index-append-grow.ts
        "310800463\n",
    );
}
