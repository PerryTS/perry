use super::super::*;
use super::support::*;
use std::cell::Cell;
use std::ffi::c_void;

thread_local! {
    static EDGE: Cell<u64> = const { Cell::new(0) };
    static OBSERVED: Cell<bool> = const { Cell::new(false) };
}

fn handle_bits(id: usize) -> u64 {
    crate::value::JSValue::handle(id).bits()
}

extern "C" fn phase(_: u32) {}
extern "C" fn everything_live(_: u64) -> bool {
    true
}
extern "C" fn observe(bits: u64, mark: extern "C" fn(u64, *mut c_void), ctx: *mut c_void) -> bool {
    if bits != handle_bits(crate::value::addr_class::FETCH_HANDLE_BAND_START) {
        return false;
    }
    if !OBSERVED.with(|seen| seen.replace(true)) {
        mark(EDGE.with(Cell::get), ctx);
    }
    true
}

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

extern "C" fn counting_observe(
    bits: u64,
    mark: extern "C" fn(u64, *mut c_void),
    ctx: *mut c_void,
) -> bool {
    CALLS.with(|calls| calls.set(calls.get() + 1));
    observe(bits, mark, ctx)
}

/// #11165's case, SATB-shaped (GCCONC slice 3): a handle a slot held at the
/// snapshot reaches the provider when that slot is overwritten mid-mark. The
/// pre-store barrier logs the handle word and the drain offers it; storing the
/// handle somewhere else offers nothing (one path).
#[test]
fn a_handle_dropped_during_incremental_marking_reaches_the_provider() {
    let _guard = GcTestIsolationGuard::new();
    clear_marks();
    clear_mark_seeds();
    let (parent, fields) = unsafe { alloc_old_test_object(2) };
    let edge = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let handle = handle_bits(crate::value::addr_class::FETCH_HANDLE_BAND_START);
    unsafe { fields.write(handle) };
    let valid = build_valid_pointer_set();
    EDGE.with(|slot| slot.set(ptr_bits(edge as usize)));
    OBSERVED.with(|seen| seen.set(false));
    perry_ffi_gc_register_fetch_trace(phase, observe, everything_live);
    begin_full_trace();
    let active = IncrementalMarkBarrierTestGuard::new(&valid);
    unsafe {
        js_write_barrier_slot(ptr_bits(parent as usize), fields.add(1) as u64, handle);
        fields.add(1).write(handle);
    }
    assert!(!OBSERVED.with(Cell::get), "storing a handle offers nothing");
    unsafe {
        js_write_barrier_slot(
            ptr_bits(parent as usize),
            fields as u64,
            0x4045_0000_0000_0000,
        );
        fields.write(0x4045_0000_0000_0000);
    }
    assert!(
        !OBSERVED.with(Cell::get),
        "the dropped handle waits in the log"
    );
    super::super::barrier::satb::satb_drain();
    assert!(
        OBSERVED.with(Cell::get),
        "the drain must offer the dropped handle to the provider"
    );
    assert_marked_user_ptr(
        edge as usize,
        "the dropped handle's heap edge must be shaded",
    );
    drop(active);
    abort_full_trace();
}

/// Ordinary heap words are filtered by arithmetic before the provider's
/// thread-local lookup and indirect call.
#[test]
fn only_fetch_band_words_reach_the_provider() {
    let _guard = GcTestIsolationGuard::new();
    let valid = build_valid_pointer_set();
    perry_ffi_gc_register_fetch_trace(phase, counting_observe, everything_live);
    begin_full_trace();
    CALLS.with(|calls| calls.set(0));
    let heap = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    for bits in [
        ptr_bits(heap as usize),
        heap as u64,
        42.5f64.to_bits(),
        crate::value::TAG_UNDEFINED,
    ] {
        assert!(!observe_handle(bits, &valid));
    }
    assert_eq!(
        CALLS.with(Cell::get),
        0,
        "non-handle words reached the provider"
    );
    let band = crate::value::addr_class::FETCH_HANDLE_BAND_START + 1;
    observe_handle(ptr_bits(band), &valid);
    observe_handle(band as u64, &valid);
    assert_eq!(
        CALLS.with(Cell::get),
        2,
        "boxed and raw handle ids must reach it"
    );
    abort_full_trace();
    assert!(!handle_trace_active());
}

// #11453: the shared native-handle pool's weak-owner provider.
thread_local! {
    static POOL_CALLS: Cell<usize> = const { Cell::new(0) };
    static POOL_ARM: Cell<bool> = const { Cell::new(true) };
    static POOL_PHASES: Cell<u32> = const { Cell::new(0) };
}

extern "C" fn pool_phase(phase: u32) -> bool {
    POOL_PHASES.with(|seen| seen.set(seen.get() | (1 << phase)));
    phase != 0 || POOL_ARM.with(Cell::get)
}
extern "C" fn pool_observe(
    bits: u64,
    _mark: extern "C" fn(u64, *mut c_void),
    _ctx: *mut c_void,
) -> bool {
    POOL_CALLS.with(|calls| calls.set(calls.get() + 1));
    bits & crate::value::POINTER_MASK == 7 || bits == 7
}

#[test]
fn only_pool_band_words_reach_the_pool_provider() {
    let _guard = GcTestIsolationGuard::new();
    let valid = build_valid_pointer_set();
    POOL_ARM.with(|arm| arm.set(true));
    perry_ffi_gc_register_pool_handle_trace(pool_phase, pool_observe);
    begin_full_trace();
    assert!(
        handle_trace_active(),
        "an armed pool provider activates observation"
    );
    POOL_CALLS.with(|calls| calls.set(0));
    let heap = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    for bits in [
        ptr_bits(heap as usize),
        heap as u64,
        42.5f64.to_bits(),
        crate::value::TAG_UNDEFINED,
        ptr_bits(crate::value::addr_class::COMMON_HANDLE_BAND_END),
        ptr_bits(0),
    ] {
        observe_handle(bits, &valid);
    }
    assert_eq!(
        POOL_CALLS.with(Cell::get),
        0,
        "non-pool words reached the provider"
    );
    assert!(
        observe_handle(ptr_bits(7), &valid),
        "a boxed parked id is claimed"
    );
    assert!(observe_handle(7, &valid), "a raw parked id is claimed");
    assert!(!observe_handle(ptr_bits(8), &valid));
    assert_eq!(POOL_CALLS.with(Cell::get), 3);
    abort_full_trace();
    assert!(
        POOL_PHASES.with(Cell::get) & 0b101 == 0b101,
        "begin and abort were reported"
    );
    perry_ffi_gc_register_pool_handle_trace(pool_phase_unregistered, pool_observe);
}

extern "C" fn pool_phase_unregistered(_: u32) -> bool {
    false
}

#[test]
fn a_pool_provider_with_nothing_parked_costs_no_observation() {
    let _guard = GcTestIsolationGuard::new();
    let valid = build_valid_pointer_set();
    POOL_ARM.with(|arm| arm.set(false));
    perry_ffi_gc_register_pool_handle_trace(pool_phase, pool_observe);
    begin_full_trace();
    POOL_CALLS.with(|calls| calls.set(0));
    observe_handle(ptr_bits(7), &valid);
    assert_eq!(
        POOL_CALLS.with(Cell::get),
        0,
        "an unarmed provider must not be called"
    );
    POOL_PHASES.with(|seen| seen.set(0));
    abort_full_trace();
    assert_eq!(
        POOL_PHASES.with(Cell::get) & 0b100,
        0,
        "an unarmed provider is not told about the abort"
    );
    POOL_ARM.with(|arm| arm.set(true));
    perry_ffi_gc_register_pool_handle_trace(pool_phase_unregistered, pool_observe);
}

/// GCCONC slice 3: a parked id a heap slot held at the snapshot, dropped from
/// that slot while the cycle marks (moved to an already-scanned object, say),
/// is logged by the pre-store barrier and offered to the provider when the
/// log drains, or the id would be released while the heap holds it. The store
/// that publishes the id elsewhere makes no offer of its own.
fn pool_id_dropped_during_marking(sabotaged: bool) -> usize {
    use super::super::barrier::satb::{SATB_LOG_SABOTAGED, satb_drain};
    let _guard = GcTestIsolationGuard::new();
    clear_marks();
    clear_mark_seeds();
    let (parent, fields) = unsafe { alloc_old_test_object(1) };
    unsafe { fields.write(ptr_bits(7)) };
    let valid = build_valid_pointer_set();
    POOL_ARM.with(|arm| arm.set(true));
    perry_ffi_gc_register_pool_handle_trace(pool_phase, pool_observe);
    begin_full_trace();
    let active = IncrementalMarkBarrierTestGuard::new(&valid);
    POOL_CALLS.with(|calls| calls.set(0));
    SATB_LOG_SABOTAGED.with(|s| s.set(sabotaged));
    let other = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    // Publishing the id in another object: no offer at the store.
    crate::gc::js_write_barrier(ptr_bits(other as usize), ptr_bits(7));
    let at_store = POOL_CALLS.with(Cell::get);
    // Dropping it from the slot the snapshot saw: logged, offered at the drain.
    crate::gc::js_write_barrier_slot(
        ptr_bits(parent as usize),
        fields as u64,
        0x4045_0000_0000_0000,
    );
    unsafe { fields.write(0x4045_0000_0000_0000) };
    satb_drain();
    SATB_LOG_SABOTAGED.with(|s| s.set(false));
    let calls = POOL_CALLS.with(Cell::get);
    drop(active);
    abort_full_trace();
    perry_ffi_gc_register_pool_handle_trace(pool_phase_unregistered, pool_observe);
    assert_eq!(at_store, 0, "a store publishing a pool id makes no offer");
    calls
}

#[test]
fn a_pool_id_dropped_during_incremental_marking_reaches_the_provider() {
    assert!(
        pool_id_dropped_during_marking(false) >= 1,
        "the drained log must offer the dropped pool id to the provider"
    );
}

#[test]
fn sabotaged_log_never_offers_the_dropped_pool_id() {
    assert_eq!(pool_id_dropped_during_marking(true), 0);
}

#[test]
fn provider_edges_obey_the_precise_jsvalue_contract() {
    // Release decoding of a provider edge holding a live address as a number;
    // verification reports such a producer (precise_root_ownership tests).
    let _release = PreciseRootVerificationOff::new();
    let _guard = GcTestIsolationGuard::new();
    clear_marks();
    clear_mark_seeds();
    let target = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let valid = build_valid_pointer_set();
    perry_ffi_gc_register_fetch_trace(phase, observe, everything_live);
    let handle = handle_bits(crate::value::addr_class::FETCH_HANDLE_BAND_START);
    for (edge, should_mark) in [(target as u64, false), (ptr_bits(target as usize), true)] {
        EDGE.with(|slot| slot.set(edge));
        OBSERVED.with(|seen| seen.set(false));
        begin_full_trace();
        mark_precise_root(
            PreciseRoot::JSValue(crate::value::addr_class::FETCH_HANDLE_BAND_START as u64),
            &valid,
        );
        assert!(
            !OBSERVED.with(Cell::get),
            "numeric bits must not observe a handle"
        );
        mark_precise_root(PreciseRoot::JSValue(handle), &valid);
        assert!(OBSERVED.with(Cell::get), "the provider control must run");
        assert_eq!(
            unsafe {
                crate::gc::mark_state::flags(header_from_user_ptr(target)) & GC_FLAG_MARKED != 0
            },
            should_mark,
            "provider JSValue edges must decode their tag, not classify numeric bits"
        );
        abort_full_trace();
    }
    clear_marks();
    clear_mark_seeds();
}

/// A registry asks once and waits for the trace to begin, so a full that was
/// already running when it asked must leave the request standing.
#[test]
fn a_request_during_a_full_outlives_it() {
    let _guard = GcTestIsolationGuard::new();
    let pending = || policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.get());
    begin_full_trace();
    perry_ffi_gc_request_handle_collection();
    finish_full_trace();
    finish_full_old_reclaim_baseline(0, 0);
    assert!(pending(), "the running full answers no request");
    begin_full_trace();
    finish_full_trace();
    finish_full_old_reclaim_baseline(0, 0);
    assert!(!pending(), "the next one does");
}
