//! Regression coverage for #9254 phase 3: ordinary `i < arr.length` loops can
//! validate a numeric receiver once, then carry its address through the loop
//! instead of repeating the full structural guard at every read.
//!
//! On native targets due collector work is served at the allocations
//! themselves, so the loop holds no poll (and this subject allocates nothing
//! in it). On WASI the loop keeps its poll, and the address is refreshed there.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[path = "support/gc_stress.rs"]
mod gc_stress;

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

fn compile(dir: &Path, source: &str) -> (PathBuf, String) {
    let entry = dir.join("main.ts");
    let output = dir.join("main_bin");
    std::fs::write(&entry, source).expect("write entry");

    let compile = Command::new(perry_bin())
        .current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_NO_AUTO_OPTIMIZE", "1")
        .env("PERRY_LLVM_KEEP_IR", "1")
        .envs(["TMPDIR", "TEMP", "TMP"].map(|name| (name, dir)))
        .env_remove("PERRY_GC_MOVING_LOOP_POLLS")
        .output()
        .expect("run perry compile");
    assert!(
        compile.status.success(),
        "perry compile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr)
    );
    (
        output,
        String::from_utf8_lossy(&compile.stderr).into_owned(),
    )
}

fn kept_ir(stderr: &str) -> String {
    let path = stderr
        .lines()
        .find_map(|line| line.split("kept LLVM IR: ").nth(1))
        .map(str::trim)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("PERRY_LLVM_KEEP_IR did not report an IR path\n{stderr}"));
    std::fs::read_to_string(path).expect("read kept LLVM IR")
}

/// The LLVM IR of `source` compiled for WASI, compile only. There an
/// allocation only notes that collector work is due, so loops keep their poll.
#[cfg(feature = "target-wasi")]
fn wasi_ir(source: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("main.ts"), source).expect("write entry");
    let out = Command::new(perry_bin())
        .current_dir(dir.path())
        .args(["compile", "main.ts", "--target", "wasi", "--no-link"])
        .args(["--no-auto-optimize", "--no-cache", "--trace", "llvm"])
        .args(["-o", "main.o"])
        .env_remove("PERRY_GC_MOVING_LOOP_POLLS")
        .output()
        .expect("run compile-only WASI");
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let mut ir = String::new();
    for entry in std::fs::read_dir(dir.path().join(".perry-trace/llvm")).expect("traced IR") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_some_and(|x| x == "ll") {
            ir.push_str(&std::fs::read_to_string(path).expect("read traced IR"));
        }
    }
    ir
}

fn run(bin: &Path, dir: &Path, scheduled_gc: bool) -> Output {
    let mut command = Command::new(bin);
    command.current_dir(dir);
    for key in [
        "PERRY_GC_SCHEDULE_SEED",
        "PERRY_GC_SCHEDULE_RATE",
        "PERRY_GC_SCHEDULE_ALLOC_KB",
        "PHEAP_STRESS",
        "PHEAP_POISON",
    ] {
        command.env_remove(key);
    }
    if scheduled_gc {
        command.envs(gc_stress::ENV);
    }
    let out = command.output().expect("run compiled binary");
    if scheduled_gc {
        gc_stress::assert_output_ran(&out, "scheduled gc");
    }
    out
}

const VALUES: &str = "[0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5, 8.5, 9.5, 10.5, 11.5, 12.5, \
     13.5, 14.5, 15.5, 16.5, 17.5, 18.5, 19.5, 20.5, 21.5, 22.5, 23.5, 24.5, \
     25.5, 26.5, 27.5, 28.5, 29.5, 30.5, 31.5]";

fn admitted_source() -> &'static str {
    include_str!("../../../tests/parity/language/array/receiver-descriptor-counted-loop.ts")
}

#[test]
fn ordinary_counted_loop_consumes_the_descriptor_and_holds_no_native_poll() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (bin, compile_stderr) = compile(dir.path(), admitted_source());
    let ir = kept_ir(&compile_stderr);

    let fast_start = ir
        .find("\nbidx.num.receiver_region.fast")
        .unwrap_or_else(|| panic!("the ordinary bounded read did not consume a descriptor\n{ir}"));
    let fast_tail = &ir[fast_start + 1..];
    let fast_end = fast_tail
        .find("\nbidx.num.receiver_region.fallback")
        .expect("receiver-region fallback block follows its fast block");
    let fast_block = &fast_tail[..fast_end];
    assert!(
        fast_block.contains("load i64") && fast_block.contains("load double"),
        "descriptor fast block must load the refreshed handle and raw element\n{fast_block}"
    );
    assert!(
        !fast_block.contains("call "),
        "the descriptor fast block repeated a runtime guard/call\n{fast_block}"
    );
    assert!(
        ir.contains("call i32 @js_typed_feedback_numeric_array_index_get_guard")
            && ir.contains("i32 0, i32 0"),
        "receiver-only numeric validation was not emitted in the preheader\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_gc_loop_safepoint"),
        "a native loop polls although every allocation serves due collector work\n{ir}"
    );

    let plain = run(&bin, dir.path(), false);
    assert!(
        plain.status.success(),
        "plain run failed\nstderr:\n{}",
        String::from_utf8_lossy(&plain.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&plain.stdout), "32\n0\n");

    let scheduled = run(&bin, dir.path(), true);
    assert!(
        scheduled.status.success(),
        "scheduled moving-GC run failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&scheduled.stdout),
        String::from_utf8_lossy(&scheduled.stderr)
    );
    assert_eq!(scheduled.stdout, plain.stdout);
}

#[cfg(feature = "target-wasi")]
#[test]
fn counted_loop_descriptor_is_refreshed_at_the_wasi_poll() {
    let ir = wasi_ir(admitted_source());
    assert!(
        ir.contains("\nbidx.num.receiver_region.fast"),
        "the ordinary bounded read did not consume a descriptor\n{ir}"
    );
    assert!(
        ir.contains("call void @js_gc_loop_safepoint"),
        "the subject has no real poll and cannot prove refresh safety\n{ir}"
    );
}

#[test]
fn allocating_region_keeps_the_per_read_guard() {
    let source = format!(
        r#"
function sum(a: number[]): number {{
  let total = 0;
  for (let i = 0; i < a.length; i++) {{
    const scratch = {{ value: i }};
    if (scratch.value < -1) total = total + 1000000;
    total = total + a[i];
  }}
  return total;
}}
const values: number[] = {VALUES};
console.log(sum(values));
// A receiver the program facts cannot name (parsed at run time): with only
// the literal above, the facts prove `a` and its reads need no guard at all.
console.log(sum(JSON.parse(process.argv[2] ?? "[1, 2]")));
"#
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let (_, compile_stderr) = compile(dir.path(), &source);
    let ir = kept_ir(&compile_stderr);
    assert!(
        !ir.contains("receiver_region.fast"),
        "an allocation/user-code-capable region incorrectly carried the descriptor\n{ir}"
    );
    // The per-read guard: the numeric index guard, or the unified array read
    // whose fast arm falls back to the shared cold read (119da3bb12).
    assert!(
        ir.contains("bidx.num.guard.deref")
            || ir.contains("call i32 @js_typed_feedback_numeric_array_index_get_guard")
            || ir.contains("call double @perry_array_read_cold_shared("),
        "negative control did not retain the established per-read guard\n{ir}"
    );
}
