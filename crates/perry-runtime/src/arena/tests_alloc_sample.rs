//! DIAGFIX1: the alloc-site sampler takes inline (codegen bump) births.
use super::*;
use crate::gc::{GC_FLAG_ARENA, GC_HEADER_SIZE, GC_TYPE_STRING, GcHeader};

const INTERVAL: usize = 4096;
const BIRTHS: usize = 200_000;
const TOTAL: usize = (GC_HEADER_SIZE + 40 + 7) & !7;

/// One birth the way generated code places it: bump the class state of the
/// size when the cell stays within the open run, else
/// `js_inline_arena_slow_alloc`.
unsafe fn inline_birth(state: *mut InlineArenaState) {
    let at = (*state).offset;
    let raw = if !(*state).data.is_null() && at + TOTAL <= (*state).size {
        (*state).offset = at + TOTAL;
        (*state).data.add(at)
    } else {
        js_inline_arena_slow_alloc(state, TOTAL, 8)
    };
    // GC_STORE_AUDIT(POINTER_FREE): type, flags and size contain no heap references.
    raw.cast::<GcHeader>().write(GcHeader {
        obj_type: GC_TYPE_STRING,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: TOTAL as u32,
    });
    std::ptr::write_bytes(raw.add(GC_HEADER_SIZE), 0, TOTAL - GC_HEADER_SIZE);
}

/// `BIRTHS` inline births under the sampler (`sabotage`: 0 none, 1 no limit
/// lowering, 2 the slow entry does not charge the crossing birth): (samples,
/// inline trips, sampled bytes).
fn inline_samples(sabotage: u8) -> (u64, u64, u64) {
    let out = std::sync::Arc::new(std::sync::Mutex::new((0, 0, 0)));
    let o = out.clone();
    tests::run_with_fresh_arenas(move || unsafe {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let class = crate::pheap::class_of(TOTAL);
        assert_eq!(crate::pheap::cell_bytes(class), TOTAL, "the bump is a cell");
        let state = crate::pheap::class_state(class).cast::<InlineArenaState>();
        // A run opened before the sampler was on keeps its births to itself.
        crate::pheap::retire_all();
        alloc_sample::set_test_interval(INTERVAL, sabotage);
        for _ in 0..BIRTHS {
            inline_birth(state);
        }
        *o.lock().unwrap() = alloc_sample::test_counts();
        alloc_sample::set_test_interval(0, 0);
    });
    let r = *out.lock().unwrap();
    r
}

#[test]
fn sampler_takes_inline_births_at_the_sample_point() {
    let expected = (BIRTHS * TOTAL / INTERVAL) as u64;
    let (samples, trips, bytes) = inline_samples(0);
    eprintln!("inline: samples={samples} trips={trips} bytes={bytes} expected={expected}");
    assert!(
        samples * 10 >= expected * 9 && samples * 10 <= expected * 11,
        "every {INTERVAL} bytes of inline births is one sample: {samples} vs {expected}"
    );
    assert_eq!(trips, samples, "every sample is an inline trip");
}

#[test]
fn sampler_negative_control_without_limit_lowering() {
    let expected = (BIRTHS * TOTAL / INTERVAL) as u64;
    let (samples, _, _) = inline_samples(1);
    eprintln!("no lowering: samples={samples} expected={expected}");
    assert!(
        samples * 50 < expected,
        "SABOTAGE CHECK: without the lowered limit only block refills sample: {samples}"
    );
}

#[test]
fn sampler_negative_control_without_crossing_charge() {
    let expected = (BIRTHS * TOTAL / INTERVAL) as u64;
    let (samples, _, _) = inline_samples(2);
    eprintln!("no crossing charge: samples={samples} expected={expected}");
    assert!(
        samples * 50 < expected,
        "SABOTAGE CHECK: the uncharged crossing birth stalls the countdown: {samples}"
    );
}

/// The sampler's cap and R-ASSIST-QUANTUM's compose: a sample trip is not a
/// quantum trip and does not move the quantum's point; a quantum trip starts
/// a new point. Sampler off: today's relative quantum (twin).
#[test]
fn sampler_cap_composes_with_the_assist_quantum() {
    tests::run_with_fresh_arenas(|| {
        let (data, q, end) = (0x10_0000usize, 1000, 1 << 20);
        alloc_sample::set_test_interval(INTERVAL, 0);
        assert_eq!(alloc_sample::quantum_point(data, 100, q), 1100);
        // A sample trip at 600: the refresh keeps the quantum's point.
        let lim = alloc_sample::quantum_trip_limit(data, 600);
        assert_eq!(lim, 1100);
        assert!(
            !allocators::quantum_tripped(600, TOTAL, lim, end),
            "sample trip"
        );
        assert_eq!(alloc_sample::quantum_point(data, 640, q), 1100);
        // The quantum's own trip.
        let lim = alloc_sample::quantum_trip_limit(data, 1100);
        assert!(
            allocators::quantum_tripped(1090, TOTAL, lim, end),
            "quantum trip"
        );
        alloc_sample::quantum_trip_taken();
        assert_eq!(alloc_sample::quantum_point(data, 1140, q), 2140);
        // Another block: a new point.
        assert_eq!(alloc_sample::quantum_point(data + end, 0, q), 1000);
        // No quantum in force: nothing kept, no trip.
        alloc_sample::no_quantum();
        assert_eq!(alloc_sample::quantum_trip_limit(data, 600), usize::MAX);
        // Twin: sampler off, the limit itself and a point relative to the refresh.
        alloc_sample::set_test_interval(0, 0);
        assert_eq!(alloc_sample::quantum_point(data, 100, q), 1100);
        assert_eq!(alloc_sample::quantum_point(data, 640, q), 1640);
        assert_eq!(alloc_sample::quantum_trip_limit(data, 600), 600);
    });
}
