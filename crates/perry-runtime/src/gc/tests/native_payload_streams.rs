//! STREAM-PAYLOAD-DESIGN Z8/Z9/Z10: the collector-facing witnesses of
//! native-payload streams, on the test rot13 family
//! (`node_stream::native_hooks::tests`). Their sabotages run from
//! `every_stream_sabotage_makes_its_witness_red` there.
use crate::node_stream::native_hooks::tests::{
    CREATED, DATA, DROPPED, FamilyReset, RELEASED, Rot13Opts, STEP_JOBS_SEEN, STEPS, new_rot13,
    pump, rot13_bytes,
};
use crate::value::{JSValue, TAG_UNDEFINED};
use std::sync::atomic::Ordering;

/// Restores the thread's lazy-registration suppression on drop.
struct AutoGcInitRestore(bool);

impl Drop for AutoGcInitRestore {
    fn drop(&mut self) {
        crate::gc::set_auto_gc_init_suppressed(self.0);
    }
}

fn finalized() -> usize {
    crate::native_handle::PAYLOAD_FINALIZED.load(Ordering::SeqCst)
}

fn sv(s: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

use crate::node_stream::native_hooks::tests::name;

fn handle(stream: f64) -> i64 {
    (stream.to_bits() & crate::value::POINTER_MASK) as i64
}

extern "C" fn sink_data(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let mut out = Vec::new();
    crate::node_stream::test_append_chunk_bytes(chunk, &mut out);
    DATA.with(|d| d.borrow_mut().extend_from_slice(&out));
    f64::from_bits(TAG_UNDEFINED)
}

fn on_data(stream: f64, info: *const crate::closure::JsFunctionInfo) {
    let l = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(info, 0) as i64);
    crate::node_stream::js_node_stream_method_on(handle(stream), name("data"), l);
}

fn buffer(bytes: &[u8]) -> f64 {
    crate::node_stream::test_buffer_value_from_bytes(bytes)
}

/// Anonymous resident bytes: heap growth, not code-page residency. Total RSS
/// also counts file-backed text pages, which fault in with whatever code
/// first runs and differ between binaries by hundreds of KB with no heap
/// meaning. `smaps_rollup` "Anonymous:" is the heap; where it is missing, Rss
/// minus RssFile from `/proc/self/status`.
fn anon_rss_bytes() -> usize {
    fn kb(text: &str, key: &str) -> Option<usize> {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|r| r.split_whitespace().next())
            .and_then(|n| n.parse::<usize>().ok())
            .map(|k| k * 1024)
    }
    if let Ok(t) = std::fs::read_to_string("/proc/self/smaps_rollup")
        && let Some(b) = kb(&t, "Anonymous:")
    {
        return b;
    }
    let t = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    match (kb(&t, "VmRSS:"), kb(&t, "RssFile:")) {
        (Some(rss), Some(file)) => rss.saturating_sub(file),
        _ => 0,
    }
}

/// Z8: churn. Every stream that completes releases its codec at autoDestroy
/// (no GC needed), every destroyed one at destroy(), and once the objects are
/// unreachable a full collection finalizes every cell: nothing keeps a
/// finished stream alive (no static holds a step job).
#[test]
fn z8_churn_releases_every_codec_at_completion_and_drops_every_payload() {
    let Some(_isolated) = crate::test_support::isolated_process_guard() else {
        return;
    };
    // This churn can reach an automatic copying minor with either block size.
    // Isolate scanner/cache roots just like the other copying-GC witnesses.
    let _gc = super::support::CopyingNurseryTestGuard::new(0);
    let _reset = FamilyReset::new();
    // The isolation guard empties the scanner registry and suppresses lazy
    // registration. This workload fills caches no hand-picked subset covers
    // (canonical key lists, interned key names, shape caches, the payload
    // prototype): a cache scanner missing from the set leaves a stale address
    // after the first collection (a forwarded keys array read as live,
    // #12136). Register the production set, exactly as an agent has it.
    let _auto_init = AutoGcInitRestore(crate::gc::set_auto_gc_init_suppressed(false));
    crate::gc::gc_init();
    // Warm the larger backing before measuring six complete churn batches.
    // Keep the RSS bound and all release/drop/finalization checks unchanged.
    // Rounded up: in-band metadata keeps a block just under a whole MiB.
    const BLOCK_SCALE: usize = crate::arena::BLOCK_SIZE.div_ceil(1024 * 1024);
    const WARMUP_BATCHES: usize = 2 * BLOCK_SCALE;
    const BATCHES: usize = WARMUP_BATCHES + 6;
    const PER_BATCH: usize = 250 * BLOCK_SCALE;
    const N: usize = BATCHES * PER_BATCH;
    let input = vec![b'q'; 1024];
    let before_cells = finalized();
    let mut rss = Vec::new();
    for batch in 0..BATCHES {
        for _ in 0..PER_BATCH {
            let scope = crate::gc::RuntimeHandleScope::new();
            let rot = scope.root_nanbox_f64(new_rot13(Rot13Opts::default()));
            on_data(rot.get_nanbox_f64(), crate::fn_info!(sink_data, 1));
            crate::node_stream::js_node_stream_method_write(
                handle(rot.get_nanbox_f64()),
                buffer(&input),
                f64::from_bits(TAG_UNDEFINED),
                f64::from_bits(TAG_UNDEFINED),
            );
            crate::node_stream::js_node_stream_method_end(
                handle(rot.get_nanbox_f64()),
                f64::from_bits(TAG_UNDEFINED),
            );
            pump();
        }
        DATA.with(|d| d.borrow_mut().clear());
        // Measure what survives a full collection, not the garbage a run of
        // minors has not reclaimed yet.
        crate::gc::js_gc_collect();
        rss.push(anon_rss_bytes());
        eprintln!("z8 batch {batch}: anon_rss={}", rss[rss.len() - 1]);
    }
    assert_eq!(CREATED.load(Ordering::SeqCst), N);
    assert_eq!(
        RELEASED.load(Ordering::SeqCst),
        N,
        "autoDestroy released every completed codec, before any collection"
    );
    for _ in 0..N {
        let scope = crate::gc::RuntimeHandleScope::new();
        let rot = scope.root_nanbox_f64(new_rot13(Rot13Opts::default()));
        crate::node_stream::js_node_stream_method_destroy(
            handle(rot.get_nanbox_f64()),
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
        pump();
    }
    assert_eq!(RELEASED.load(Ordering::SeqCst), 2 * N, "destroy() released");
    assert_eq!(DROPPED.load(Ordering::SeqCst), 2 * N, "created == dropped");
    crate::gc::js_gc_collect();
    crate::gc::js_gc_collect();
    let cells = finalized() - before_cells;
    eprintln!(
        "z8: created={} released={} dropped={} cells finalized={cells} anon rss warm={} peak={} growth={}",
        CREATED.load(Ordering::SeqCst),
        RELEASED.load(Ordering::SeqCst),
        DROPPED.load(Ordering::SeqCst),
        rss[WARMUP_BATCHES],
        rss[WARMUP_BATCHES..].iter().max().unwrap(),
        rss[WARMUP_BATCHES..]
            .iter()
            .max()
            .unwrap()
            .saturating_sub(rss[WARMUP_BATCHES])
    );
    assert!(
        cells >= 2 * N - 16,
        "the dead streams' cells were swept: {cells} of {}",
        2 * N
    );
    // Growth is measured from the first batch after warmup. A batch the
    // collector ends BELOW that baseline (it returned blocks) is not growth:
    // main's `max - min` turned a decommit after the peak into a failure (the
    // peak was the same on both: 24.20 MB here, 24.29 MB on main). A steady
    // leak still fails: it raises the peak above the first batch.
    let warm = rss[WARMUP_BATCHES];
    let peak = *rss[WARMUP_BATCHES..].iter().max().unwrap();
    assert!(
        peak.saturating_sub(warm) < 4 << 20,
        "anonymous RSS flat after warmup: {}",
        peak.saturating_sub(warm)
    );
    // Catches one thing the peak assertion misses: a leak whose dip falls in
    // the first three post-warmup batches. The first-three floor is then low,
    // the leak raises the last-three floor above it by more than the bound, yet
    // the peak stays within the bound of the warm level. Nothing stronger is claimed.
    let post = &rss[WARMUP_BATCHES..];
    let n = post.len();
    let first_floor = *post[..3.min(n)].iter().min().unwrap();
    let last_floor = *post[n.saturating_sub(3)..].iter().min().unwrap();
    let rise = last_floor.saturating_sub(first_floor);
    assert!(
        rise < 4 << 20,
        "anonymous RSS floor rose: {rise} (per batch: {:?})",
        &rss[WARMUP_BATCHES..]
    );
}

thread_local! {
    static Z9_REACHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// In every `data`: a minor collection (which moves young strings) and a
/// burst of young garbage that reuses the evacuated space.
extern "C" fn data_then_collect(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let mut out = Vec::new();
    crate::node_stream::test_append_chunk_bytes(chunk, &mut out);
    DATA.with(|d| d.borrow_mut().extend_from_slice(&out));
    let stream = crate::closure::js_closure_get_capture_f64(closure, 0);
    let before = crate::node_stream::native_hooks::test_inflight_chunk(stream);
    crate::gc::gc_collect_minor();
    for i in 0..2000 {
        let s = format!("garbage-garbage-garbage-{i:08}");
        let _ = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    }
    let after = crate::node_stream::native_hooks::test_inflight_chunk(stream);
    if crate::gc::testing::kept(after, before) {
        Z9_REACHED.with(|m| m.set(m.get() + 1));
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// The listener of Z9b: at the first chunk the program takes the input's bytes away.
extern "C" fn data_then_transfer(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let mut out = Vec::new();
    crate::node_stream::test_append_chunk_bytes(chunk, &mut out);
    let first = DATA.with(|d| {
        let mut d = d.borrow_mut();
        d.extend_from_slice(&out);
        d.len() == out.len()
    });
    if first {
        let stream = crate::closure::js_closure_get_capture_f64(closure, 0);
        let input = crate::node_stream::native_hooks::test_inflight_chunk(stream);
        let input = crate::value::js_nanbox_get_pointer(input) as usize;
        let bytes = crate::buffer::buffer_backing_array_buffer(input);
        // The new owner stays reachable: its bytes are live memory for as long as
        // the stream runs, and a held address would read them.
        let moved = crate::buffer::array_buffer_transfer(bytes, &[], false);
        crate::closure::js_closure_set_capture_f64(closure.cast_mut(), 1, moved);
        assert_eq!(unsafe { crate::buffer::store::length(input) }, 0);
        Z9_REACHED.with(|m| m.set(1));
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Z9b: the runner borrows the input for one step only. Cells do not move, so a
/// collection leaves a held address valid; a listener that transfers the chunk's
/// ArrayBuffer does not. The next step sees the detached chunk: no byte more of it.
#[test]
fn z9b_a_chunk_transferred_inside_data_is_read_no_further() {
    let _reset = FamilyReset::new();
    Z9_REACHED.with(|m| m.set(0));
    let scope = crate::gc::RuntimeHandleScope::new();
    let rot = scope.root_nanbox_f64(new_rot13(Rot13Opts {
        step_out: 64,
        decode_strings: false,
        ..Default::default()
    }));
    let l = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
        crate::fn_info!(data_then_transfer, 1),
        2,
    ) as i64);
    crate::closure::js_closure_set_capture_f64(
        crate::value::js_nanbox_get_pointer(l) as *mut crate::closure::ClosureHeader,
        0,
        rot.get_nanbox_f64(),
    );
    crate::node_stream::js_node_stream_method_on(handle(rot.get_nanbox_f64()), name("data"), l);
    let text = b"The quick brown fox jumps over the lazy dog. ".repeat(64);
    crate::node_stream::js_node_stream_method_write(
        handle(rot.get_nanbox_f64()),
        buffer(&text),
        f64::from_bits(TAG_UNDEFINED),
        f64::from_bits(TAG_UNDEFINED),
    );
    pump();
    assert_eq!(Z9_REACHED.with(|m| m.get()), 1, "the listener ran");
    let out = DATA.with(|d| d.borrow().clone());
    assert!(
        out == rot13_bytes(&text[..64], 1),
        "{} bytes came out, the first step had 64",
        out.len()
    );
}

/// Z9: a collection that runs while a chunk is in flight, between two steps of one
/// write, leaves the output correct: the runner borrows the input for one
/// step only and the chunk stays alive through the traced stream.
#[test]
fn z9_gc_inside_data_keeps_the_output_correct() {
    let _reset = FamilyReset::new();
    // Only precise roots: the chunk lives through the stream, not through a
    // word of this stack.
    struct Barriers;
    impl Drop for Barriers {
        fn drop(&mut self) {
            crate::gc::js_gc_write_barriers_emitted(0);
        }
    }
    crate::gc::js_gc_write_barriers_emitted(1);
    let _barriers = Barriers;
    let _no_stack = super::support::ConservativeScanDisabledGuard::new();
    let copies_before = crate::gc::collections_run();
    Z9_REACHED.with(|m| m.set(0));
    let scope = crate::gc::RuntimeHandleScope::new();
    let rot = scope.root_nanbox_f64(new_rot13(Rot13Opts {
        step_out: 64,
        decode_strings: false,
        ..Default::default()
    }));
    let l = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
        crate::fn_info!(data_then_collect, 1),
        1,
    ) as i64);
    crate::closure::js_closure_set_capture_f64(
        crate::value::js_nanbox_get_pointer(l) as *mut crate::closure::ClosureHeader,
        0,
        rot.get_nanbox_f64(),
    );
    crate::node_stream::js_node_stream_method_on(handle(rot.get_nanbox_f64()), name("data"), l);
    let text: String = (0..64)
        .map(|i| format!("The quick brown fox {i:02} jumps over the lazy dog. "))
        .collect();
    for _ in 0..4 {
        crate::node_stream::js_node_stream_method_write(
            handle(rot.get_nanbox_f64()),
            sv(&text),
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(TAG_UNDEFINED),
        );
    }
    pump();
    let reached = Z9_REACHED.with(|m| m.get());
    eprintln!(
        "z9: chunk in flight reached by a collection under {reached} steps; collections {}",
        crate::gc::collections_run() - copies_before
    );
    assert!(
        reached > 0,
        "the witness is armed: a collection reached the chunk in flight mid-write"
    );
    let expected = rot13_bytes(text.repeat(4).as_bytes(), 1);
    let out = DATA.with(|d| d.borrow().clone());
    assert!(
        out == expected,
        "output correct after collections in mid-write"
    );
}

/// Z10: a worker that wrote to a deferred stream and exits with the step
/// still queued: its heap tears down, the payload drops exactly once (its
/// cell is finalized), and no step job (no JS) runs after the teardown.
#[test]
fn z10_worker_exit_with_a_step_queued_runs_no_step() {
    let Some(_isolated) = crate::test_support::isolated_process_guard() else {
        return;
    };
    let _reset = FamilyReset::new();
    let cells_before = finalized();
    let (jobs, steps) = std::thread::spawn(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let rot = scope.root_nanbox_f64(new_rot13(Rot13Opts::default()));
        crate::node_stream::js_node_stream_method_write(
            handle(rot.get_nanbox_f64()),
            buffer(&[b'x'; 1024]),
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(TAG_UNDEFINED),
        );
        if crate::node_stream::native_hooks::stream_sabotage("drain_after_teardown") {
            let cell = crate::native_payload::stream_hooks_of(rot.get_nanbox_f64())
                .unwrap()
                .1;
            unsafe { crate::native_handle::finalize_native_handle_at_teardown(cell) };
            crate::timer::js_event_loop_check_phase();
        }
        // Thread end: the queued immediate dies with the heap.
        crate::native_handle::release_thread_handles();
        (
            STEP_JOBS_SEEN.load(Ordering::SeqCst),
            STEPS.load(Ordering::SeqCst),
        )
    })
    .join()
    .unwrap();
    assert_eq!(jobs, 0, "no step job ran");
    assert_eq!(steps, 0, "no step ran");
    assert_eq!(
        finalized(),
        cells_before + 1,
        "the payload's cell finalized once, at teardown"
    );
}
