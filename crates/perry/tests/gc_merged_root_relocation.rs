//! A GC root merged with its initial `null` (or another constant) at a phi,
//! live across collecting calls, moved by real collections.
//!
//! Every root store is the opaque root box until rewrite-statepoints-for-gc
//! (`precise_roots::ROOT_BOX`). Before the box, sccp folded the constant arm
//! of such a merge to a constant expression and RS4GC gave it a `null` base,
//! so `merged` below had a `.base` phi with a null arm; with the box, that arm
//! stays an instruction and is its own base. This runs the fixture under a
//! seeded schedule with forced evacuation and every root verifier, so each
//! collection moves the merged object and a root that was not relocated reads
//! its old address.
use std::path::{Path, PathBuf};
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

const SOURCE: &str =
    include_str!("../../../tests/parity/language/class/test_gap_gc_merged_root_relocation.ts");

/// `node tests/parity/language/class/test_gap_gc_merged_root_relocation.ts`.
const NODE_ORACLE: &str = "9060316\n";

/// Collector knobs a developer's shell could export. Cleared before every run.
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
    "PERRY_CONSERVATIVE_STACK_SCAN",
    "PERRY_WRITE_BARRIERS",
    "PERRY_GC_INCREMENTAL",
    "PERRY_GC_HEAP_LIMIT",
    "PERRY_GC_SCHEDULE_SEED",
    "PERRY_GC_SCHEDULE_RATE",
];

fn saved_ir(dir: &Path) -> String {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("PERRY_SAVE_LL wrote the module IR")
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "ll"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| std::fs::read_to_string(path).expect("read saved IR"))
        .collect()
}

/// The body of the first defined function whose symbol ends in `name` (the
/// typed body a function's `$sig` twin carries, when it has one).
fn function_body<'a>(ir: &'a str, name: &str) -> &'a str {
    function_body_named(ir, &format!("_{name}$sig"))
        .or_else(|| function_body_named(ir, &format!("_{name}")))
        .unwrap_or_else(|| panic!("no defined function `{name}` in the saved IR"))
}

fn function_body_named<'a>(ir: &'a str, suffix: &str) -> Option<&'a str> {
    let start = ir
        .match_indices("\ndefine ")
        .map(|(at, _)| at + 1)
        .find(|&at| {
            let header = &ir[at..ir[at..].find('\n').map_or(ir.len(), |end| at + end)];
            header
                .split_once('(')
                .is_some_and(|(head, _)| head.trim_end_matches('"').ends_with(suffix))
        })?;
    let end = ir[start..].find("\n}").map_or(ir.len(), |end| start + end);
    Some(&ir[start..end])
}

#[test]
fn merged_roots_relocate_under_a_seeded_evacuating_schedule() {
    let dir = tempfile::tempdir().expect("tempdir");
    let entry = dir.path().join("main.ts");
    let output = dir.path().join("main_bin");
    let ir_dir = dir.path().join("ir");
    std::fs::create_dir_all(&ir_dir).unwrap();
    std::fs::write(&entry, SOURCE).expect("write entry");

    let mut compile = Command::new(perry_bin());
    compile
        .current_dir(dir.path())
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .arg("--no-cache")
        // The schedule knobs live only in the instrumented runtime.
        .env("PERRY_GC_INSTRUMENTS", "1")
        .env("PERRY_SAVE_LL", &ir_dir);
    for key in GC_ENV_OVERRIDES {
        compile.env_remove(key);
    }
    // The evacuation verifier lives in the diagnostic collector body, compiled
    // in only if a GC diagnostics knob is on WHILE COMPILING; set after the
    // removals so a developer shell cannot clear it. The other knobs stay
    // removed: they are run-time flags and do not change the compile.
    compile.env("PERRY_GC_VERIFY_EVACUATION", "1");
    let compiled = compile.output().expect("run perry compile");
    let compile_stderr = String::from_utf8_lossy(&compiled.stderr);
    assert!(
        compiled.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{compile_stderr}",
        String::from_utf8_lossy(&compiled.stdout),
    );
    // A box the lowering after the rewrite left in place is reported.
    assert!(
        !compile_stderr.contains("root box"),
        "a root box survived the lowering:\n{compile_stderr}"
    );

    // The subject is live: `merged` stores its roots through the box, and no
    // root of it is a plain cast (which sccp could fold into a constant arm).
    let ir = saved_ir(&ir_dir);
    let merged = function_body(&ir, "merged");
    assert!(
        merged.contains("call ptr addrspace(1) asm \"\", \"=r,0\""),
        "`merged` stores no boxed root; the test's subject never ran:\n{merged}"
    );
    assert!(
        !merged.contains("to ptr addrspace(1)"),
        "`merged` has a root that is a plain cast:\n{merged}"
    );

    for seed in 1..=5 {
        let mut run = Command::new(&output);
        run.current_dir(dir.path());
        for key in GC_ENV_OVERRIDES {
            run.env_remove(key);
        }
        run.env("PERRY_GC_SCHEDULE_SEED", seed.to_string())
            .env("PERRY_GC_SCHEDULE_RATE", "1")
            .env("PERRY_GC_FORCE_EVACUATE", "1")
            .env("PERRY_GC_VERIFY_EVACUATION", "1")
            // Makes the verifier print its pass line, which is asserted below.
            .env("PERRY_GC_DIAG", "1")
            .env("PERRY_GC_NATIVE_SLOT_VERIFY", "1");
        // Not PERRY_GC_STACK_MAP_CROSSCHECK: under a seeded schedule its lazy
        // and whole-section indexes disagree on one ip of this program on main
        // too (independent of the root box); this test would only carry that.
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
            NODE_ORACLE,
            "[seed {seed}] a merged root read a moved object's old address\nstderr:\n{stderr}"
        );
        // The schedule moved objects; otherwise this seed proved nothing.
        let moved: u64 = stderr
            .lines()
            .filter_map(|line| line.strip_prefix("[gc-schedule] done: "))
            .flat_map(str::split_whitespace)
            .filter_map(|field| field.strip_prefix("moved_objects="))
            .filter_map(|n| n.parse::<u64>().ok())
            .sum();
        assert!(
            moved > 0,
            "[seed {seed}] no collection moved anything:\n{stderr}"
        );
        let is_pass_line = |line: &&str| {
            line.starts_with("[gc-verify] minor=") && line.contains(" evacuation_ok ")
        };
        assert!(
            stderr.lines().any(|l| is_pass_line(&l)),
            "[seed {seed}] the evacuation verifier never ran (compile with PERRY_GC_VERIFY_EVACUATION=1):\n{stderr}"
        );
        let reports: Vec<&str> = stderr
            .lines()
            // PERRY_GC_DIAG also prints routine telemetry ([gc-trigger], [gc-copy-minor],
            // ...); only the verifiers' own lines can be a report.
            .filter(|line| {
                !is_pass_line(line)
                    && (line.starts_with("[gc-verify]")
                        || line.contains("verification failed")
                        || line.contains("panicked"))
            })
            .collect();
        assert!(
            reports.is_empty(),
            "[seed {seed}] a verifier reported:\n{}",
            reports.join("\n")
        );
    }
}
