//! #9342: in-function reads of a module-global / parameter `Uint8Array`.
//!
//! A perry `Uint8Array` is a `BufferHeader` in the buffer registries, invisible
//! to `lookup_typed_array_kind`. Before the fix, two stacked defects:
//!
//!  1. **Wrong answers** — the typed-array read lane never matched a
//!     `BufferHeader`, and its miss answered `undefined` for every in-range
//!     element.
//!  2. **12× slowness** — the `Uint8ArrayGet` fallback was a per-element
//!     runtime call feeding a dynamic add (bench_buffer_readwrite's
//!     in-function cliff: 560 ms vs node 38 ms).
//!
//! The byte read is inline, and only its cold arm calls the runtime.

#[path = "support/gc_stress.rs"]
mod gc_stress;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn perry_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_perry"))
}

/// Module-global receiver read in a function, plus a typed-parameter receiver:
/// the two shapes the tracked-view fast path cannot serve.
///
/// Expected values (node-checked):
///  * `sum(buf)` over `buf[i] = i % 256` for N=4096: 16 full 0..=255 blocks →
///    16 * 32640 = 522240.
///  * OOB read `buf[4096]` is `undefined`; `undefined + 0` shows as NaN via
///    `Number()` coercion in the harness — asserted as the string "NaN".
///  * A Uint8Array view over a Uint32Array's materialized buffer observes all
///    four backing bytes after the u32 write → 1 + 2 + 3 + 4 = 10.
const SOURCE: &str = r#"
const N = 4096;
const buf = new Uint8Array(N);
for (let i = 0; i < N; i++) buf[i] = i % 256;

function viaGlobal(): number {
    let s = 0;
    for (let i = 0; i < N; i++) s += buf[i];
    return s;
}

function viaParam(b: Uint8Array): number {
    let s = 0;
    for (let i = 0; i < N; i++) s += b[i];
    return s;
}

function oobGlobal(): number {
    // In-bounds proof intentionally absent for index N.
    let x = 0;
    x += buf[N];
    return x;
}

function viaAliasedView(): number {
    const words = new Uint32Array(1);
    const bytes = new Uint8Array(words.buffer);
    words[0] = 0x01020304;
    return bytes[0] + bytes[1] + bytes[2] + bytes[3];
}

console.log(viaGlobal() + "," + viaParam(buf) + "," + oobGlobal() + "," + viaAliasedView());
"#;

const EXPECTED: &str = "522240,522240,NaN,10\n";

fn compile(dir: &Path, source: &str, extra_env: &[(&str, &str)]) -> (PathBuf, String) {
    let entry = dir.join("main.ts");
    let output = dir.join("main_bin");
    std::fs::write(&entry, source).expect("write entry");
    let mut cmd = Command::new(perry_bin());
    cmd.current_dir(dir)
        .arg("compile")
        .arg(&entry)
        .arg("-o")
        .arg(&output)
        .env("PERRY_NO_CACHE", "1")
        .env("PERRY_LLVM_KEEP_IR", "1")
        .envs(["TMPDIR", "TEMP", "TMP"].map(|name| (name, dir)));
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let compile = cmd.output().expect("run perry compile");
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

/// Count CALL sites of `name`, not the `declare` line every module emits for
/// every runtime symbol.
fn call_count(ir: &str, name: &str) -> usize {
    let needle = format!("@{name}(");
    ir.lines()
        .filter(|l| l.contains(&needle) && l.contains("call "))
        .count()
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

fn run(bin: &Path, dir: &Path, gc_stress: bool) -> Output {
    let mut command = Command::new(bin);
    command.current_dir(dir);
    if gc_stress {
        command.env("PERRY_GC_HEAP_LIMIT", "8").envs(gc_stress::ENV);
    }
    command.output().expect("run compiled binary")
}

fn assert_stdout(output: &Output, label: &str) {
    assert!(
        output.status.success(),
        "{label}: binary failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        EXPECTED,
        "{label}: wrong element values"
    );
}

/// The inline lane fires (guard + slow helper present), values are node-exact,
/// and they stay node-exact under heap-limit + forced-evacuation GC stress
/// (the cache is address-keyed; a stale hit would read recycled memory).
#[test]
fn u8_inline_read_lane_fires_and_is_correct() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (bin, stderr) = compile(dir.path(), SOURCE, &[]);
    let ir = kept_ir(&stderr);
    assert!(
        call_count(&ir, "js_typed_array_get_number_key") > 0,
        "the u8 inline lane's slow arm must be CALLED — the lane did not fire"
    );
    assert!(
        ir.contains("bytes.header") && !ir.contains("@PERRY_U8_INLINE_CACHE"),
        "the emitted guard must resolve the common header without an address cache"
    );
    assert_stdout(&run(&bin, dir.path(), false), "plain");
    assert_stdout(&run(&bin, dir.path(), true), "gc-stress");
}

/// Kill switch: `PERRY_U8_INLINE_READ=0` at build time removes the lane and
/// the program still answers node-exact values through the runtime helpers
/// (which, post-#9342, recover buffer elements on a registry miss instead of
/// inventing `undefined`/`0`).
#[test]
fn kill_switch_stays_correct() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (bin, stderr) = compile(dir.path(), SOURCE, &[("PERRY_U8_INLINE_READ", "0")]);
    let ir = kept_ir(&stderr);
    assert_eq!(
        call_count(&ir, "js_typed_array_get_number_key"),
        0,
        "kill switch must remove the inline lane"
    );
    assert_stdout(&run(&bin, dir.path(), false), "kill-switch");
}
