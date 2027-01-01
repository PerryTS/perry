//! #8619 — a proven-Number f64 accumulator derived from a typed-array read is
//! un-rooted (raw double, not a nanbox GC root) without corrupting the heap.
//!
//! A function that reads a spec-ABI-proven typed-array parameter and folds the
//! elements into an accumulator (`let x = arr[i] + 1.0; s = s + x`) need not keep
//! BOTH `x` and `s` in nanbox GC-root slots with a per-write root barrier, even
//! though every value is a genuine Number (a typed-array element is a Number
//! in-bounds and `undefined` — never a pointer — out of range, which `+`
//! launders into a Number). The number-by-construction fixpoint (#8619) knows that
//! a `TaPtr` view read is Number-or-`undefined`, so the accumulator drops
//! its root slot and its arithmetic becomes an inline `fadd`.
//!
//! The program runs under every moving-collector configuration and must print
//! Node's checksum. If the accumulator could ever hold a pointer that the
//! collector no longer tracks, a relocating minor would leave a stale pointer and
//! the checksum would diverge, or the run would crash. The interleaved `keep`
//! array forces nursery collections while the accumulator is live.
//!
//! `keep` pushes a fresh OBJECT rather than an unboxed number ON PURPOSE, and
//! that is load-bearing: with plain numbers the fixture measured
//! `copied_objects=0` over a single GC cycle, so nothing was ever relocated and
//! the differential degenerated into an arithmetic comparison. With objects it
//! measures ~100 copied objects per cycle across ~600 cycles. If you shrink this
//! fixture, re-check `PERRY_GC_DIAG=1 … | grep copied_objects` first: a GC test
//! that never moves anything cannot fail for the reason it exists.

use std::path::PathBuf;
use std::process::Command;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

const SOURCE: &str = r#"
// Hot reducer over a typed-array PARAMETER: spec-ABI proves `arr` is one
// specific Float64Array, so `arr[i]` inlines and `x`/`s` are Number by
// construction under #8619. The `keep` array churns the nursery so a moving
// minor runs while the (un-rooted) accumulator is live.
function reduce(arr: Float64Array, n: number): number {
  let s = 0.0;
  const keep: { v: number; tag: string }[] = [];
  for (let i = 0; i < n; i++) {
    let x = arr[i] + 1.0;
    s = s + x * 0.5;
    if ((i & 3) === 0) {
      // A fresh OBJECT per push, not an unboxed number: the nursery has to
      // actually fill and relocate for this test to mean anything. Measured
      // copied=0 when this pushed plain numbers -- the collector never moved,
      // so the differential was nearly vacuous as a GC test.
      keep.push({ v: x, tag: "k" + (i & 7) });
      if (keep.length > 96) keep.shift();
    }
  }
  let t = 0.0;
  for (const k of keep) { t = t + k.v + k.tag.length; }
  return s + t;
}

// Out-of-range / negative integer indices: a typed-array read is `undefined`
// there, and `undefined + 1.0` is the Number NaN — never a pointer or a string.
function edges(arr: Float64Array): number {
  let acc = 0.0;
  for (let i = -2; i < 6; i++) {
    let x = arr[i] + 1.0;
    acc = acc + (x !== x ? 100.0 : x);
  }
  return acc;
}

// A different numeric kind, folded with subtraction.
function reduceI32(arr: Int32Array, n: number): number {
  let s = 0.0;
  for (let i = 0; i < n; i++) {
    let x = arr[i] - 3.0;
    s = s + x;
  }
  return s;
}

let f = new Float64Array(256);
for (let i = 0; i < 256; i++) { f[i] = i * 0.25; }
let g = new Int32Array(256);
for (let i = 0; i < 256; i++) { g[i] = i - 128; }

let acc = 0.0;
for (let r = 0; r < 6000; r++) {
  acc = acc + reduce(f, 256) + reduceI32(g, 256) + edges(f);
}
console.log("acc:" + acc);
"#;

const EXPECTED: &str = "acc:34378500\n";

/// Collector knobs cleared before each run so a developer's exported kill switch
/// cannot turn every arm into the never-relocates control.
const GC_ENV_OVERRIDES: &[&str] = &[
    "PERRY_GEN_GC",
    "PERRY_GC_SCAVENGE",
    "PERRY_GC_SCAVENGE_NURSERY_MB",
    "PERRY_GC_MOVING_SAFEPOINT",
    "PERRY_GC_MOVING_LOOP_POLLS",
    "PHEAP_STRESS",
    "PHEAP_POISON",
    "PERRY_CONSERVATIVE_STACK_SCAN",
    "PERRY_WRITE_BARRIERS",
    "PERRY_GC_INCREMENTAL",
    "PERRY_GC_HEAP_LIMIT",
];

/// The binary and the LLVM IR of its one module.
fn compile(dir: &std::path::Path) -> (PathBuf, String) {
    let entry = dir.join("main.ts");
    let output = dir.join(format!("main_bin{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&entry, SOURCE).expect("write entry");
    let out = Command::new(perry_bin())
        .current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .args(["--no-cache", "--no-auto-optimize", "--trace", "llvm"])
        .output()
        .expect("run perry compile");
    assert!(
        out.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let ir = std::fs::read_to_string(dir.join(".perry-trace/llvm/main_ts.ll")).expect("read IR");
    (output, ir)
}

#[test]
fn ta_view_accumulator_unroot_is_gc_correct() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (binary, ir) = compile(dir.path());

    // The subject: a body of `reduce` that adds raw doubles.
    let reduce: Vec<&str> = ir
        .split("\ndefine ")
        .filter(|function| {
            function
                .lines()
                .next()
                .is_some_and(|line| line.contains("__reduce"))
        })
        .collect();
    assert!(
        reduce.iter().any(|body| body.contains(" = fadd double ")
            && !body.contains("js_dynamic_string_or_number_add")),
        "no body of `reduce` keeps its accumulator as a raw double:\n{}",
        reduce.join("\n")
    );

    let mut arms: Vec<Option<(&str, &str)>> = vec![None, Some(("PERRY_GEN_GC", "0"))];
    for mb in ["1", "2", "4"] {
        arms.push(Some(("PERRY_GC_SCAVENGE_NURSERY_MB", mb)));
    }
    for arm in arms {
        let mut cmd = Command::new(&binary);
        cmd.current_dir(dir.path());
        for key in GC_ENV_OVERRIDES {
            cmd.env_remove(key);
        }
        cmd.envs(arm);
        let run = cmd.output().expect("run compiled binary");
        assert!(
            run.status.success(),
            "[{arm:?}] compiled binary failed (exit {:?})\nstderr:\n{}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr),
        );
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            EXPECTED,
            "[{arm:?}] a moving minor left a stale root in this configuration"
        );
    }
}
