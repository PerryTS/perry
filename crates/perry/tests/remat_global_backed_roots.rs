//! Global-backed values across collections, end to end.
//!
//! A string literal's local and a class-keys array are copies of what a global
//! holds. This test compiles
//! `tests/parity/language/class/remat-global-backed-roots.ts`, which holds them
//! across allocation-heavy calls, and runs it under several collector
//! configurations, each of which must print the node oracle.
//!
//! The stress arms must report collections; with freed memory poisoned, a value
//! the collector lost ends the program at its next use.

#[path = "support/gc_stress.rs"]
mod gc_stress;

use std::path::PathBuf;
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

const SOURCE: &str =
    include_str!("../../../tests/parity/language/class/remat-global-backed-roots.ts");

/// node 26.12.1 (`.node-version`) on the program above.
const NODE_ORACLE: &str = "\
setup-banner-literal|setup-banner-literal|setup-banner-literal|setup-tail|x,y,label|kind,n
3|7z 3z|10.5 6.5|10
hello-remat-literal::0::57000::96120::429::busy::x,y,label/x,y,label/kind,n::the-end
hello-remat-literal::5::57000::96120::429::busy::x,y,label/x,y,label/kind,n::the-end
hello-remat-literal::10::57000::96120::429::busy::x,y,label/x,y,label/kind,n::the-end
hello-remat-literal::15::57000::96120::429::busy::x,y,label/x,y,label/kind,n::the-end
hello-remat-literal::19::57000::96120::429::busy::x,y,label/x,y,label/kind,n::the-end
captured-literal#0 captured-literal#1 captured-literal#2
";

/// Collector knobs a developer's shell could export, which would silently turn
/// an arm into something else. Cleared before every run.
const GC_ENV_OVERRIDES: &[&str] = &[
    "PERRY_GEN_GC",
    "PERRY_GC_SCAVENGE",
    "PERRY_GC_SCAVENGE_NURSERY_MB",
    "PERRY_GC_MOVING_SAFEPOINT",
    "PERRY_GC_MOVING_LOOP_POLLS",
    "PHEAP_STRESS",
    "PHEAP_POISON",
    "PERRY_GC_DIAG",
    "PERRY_CONSERVATIVE_STACK_SCAN",
    "PERRY_WRITE_BARRIERS",
    "PERRY_GC_INCREMENTAL",
    "PERRY_GC_HEAP_LIMIT",
    "PERRY_GC_SCHEDULE_SEED",
    "PERRY_GC_SCHEDULE_RATE",
];

#[test]
fn global_backed_roots_survive_collections() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    std::fs::write(&entry, SOURCE).expect("write entry");

    let mut compile = Command::new(perry_bin());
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
    let compiled = compile.output().expect("run perry compile");
    assert!(
        compiled.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compiled.stdout),
        String::from_utf8_lossy(&compiled.stderr)
    );

    let forced: &[(&str, &str)] = &[gc_stress::STRESS, gc_stress::POISON, ("PERRY_GC_DIAG", "1")];
    type Arm<'a> = (String, Vec<(&'a str, &'a str)>, bool);
    let mut arms: Vec<Arm<'_>> = vec![
        ("default".into(), vec![], false),
        ("forced-evacuation".into(), forced.to_vec(), true),
    ];
    for mb in ["1", "2", "4"] {
        let mut env = forced.to_vec();
        env.push(("PERRY_GC_SCAVENGE_NURSERY_MB", mb));
        arms.push((format!("forced-evacuation nursery={mb}MB"), env, true));
    }
    // Control: every collection is a full one.
    arms.push(("PERRY_GEN_GC=0".into(), vec![("PERRY_GEN_GC", "0")], false));

    for (label, env, must_collect) in &arms {
        let mut cmd = Command::new(&output);
        cmd.current_dir(dir.path());
        for key in GC_ENV_OVERRIDES {
            cmd.env_remove(key);
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        let run = cmd.output().expect("run compiled binary");
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.success(),
            "[{label}] compiled binary failed (exit {:?})\nstderr (tail):\n{}",
            run.status.code(),
            stderr.lines().rev().take(40).collect::<Vec<_>>().join("\n")
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            NODE_ORACLE,
            "[{label}] a string literal or class-keys array was read wrong \
             after a collection"
        );
        if *must_collect {
            gc_stress::assert_ran(&stderr, label);
        }
    }
}
