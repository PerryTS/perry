//! A collection never runs a native drop (GCC1, concurrent old-gen design
//! slice 1). The collection that finds an owned native handle dead queues its
//! release on the owning thread's FIFO; the next precise safepoint runs it,
//! outside every collection, and its external bytes count until then.

use super::super::*;
use super::support::*;
use crate::native_payload::{self, NativePayloadFamily};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

per_test_global! {
    static RAN: AtomicUsize = AtomicUsize::new(0);
}
per_test_global! {
    static RAN_INSIDE_COLLECTION: AtomicUsize = AtomicUsize::new(0);
}
per_test_global! {
    static NESTED_COLLECTIONS: AtomicUsize = AtomicUsize::new(0);
}

std::thread_local! {
    static ORDER: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

fn note_run(resource: *mut c_void) {
    if allocation_pacing::collector_step_active() {
        RAN_INSIDE_COLLECTION.fetch_add(1, Ordering::SeqCst);
    }
    RAN.fetch_add(1, Ordering::SeqCst);
    ORDER.with(|order| order.borrow_mut().push(resource as usize));
}

unsafe extern "C" fn record_finalizer(resource: *mut c_void, _hint: *mut c_void) {
    note_run(resource);
}

/// Allocates and runs a whole collection from inside the finalizer.
unsafe extern "C" fn collecting_finalizer(resource: *mut c_void, _hint: *mut c_void) {
    note_run(resource);
    let scratch = gc_malloc(64, GC_TYPE_STRING);
    assert!(!scratch.is_null());
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    NESTED_COLLECTIONS.fetch_add(1, Ordering::SeqCst);
}

fn owned_handle(resource: usize, finalizer: unsafe extern "C" fn(*mut c_void, *mut c_void)) -> f64 {
    let name = b"OwedRelease";
    crate::native_handle::js_native_handle_new_owned(
        resource as i64,
        crate::native_handle::js_native_handle_type_id(name.as_ptr(), name.len()),
        0,
        0,
        finalizer as *mut c_void,
        name.as_ptr(),
        name.len() as i64,
    )
}

/// What a collection does with a handle it finds dead.
fn owe_release(value: f64) {
    let handle = crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::native_handle::NativeHandleHeader>()
        as *mut crate::native_handle::NativeHandleHeader;
    unsafe { crate::native_handle::finalize_native_handle_for_gc(handle) };
}

fn full_collection() {
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
}

fn reset() {
    RAN.store(0, Ordering::SeqCst);
    RAN_INSIDE_COLLECTION.store(0, Ordering::SeqCst);
    NESTED_COLLECTIONS.store(0, Ordering::SeqCst);
    ORDER.with(|order| order.borrow_mut().clear());
}

/// Run precise safepoints (the drain point) until the queue is empty.
fn drain_at_safepoints() -> usize {
    let mut safepoints = 0;
    while crate::native_handle::deferred_releases_pending() {
        assert!(gc_safepoint_moving_minor(), "the safepoint was blocked");
        safepoints += 1;
        assert!(safepoints < 1000, "the queue never drained");
    }
    safepoints
}

/// (a) The collection that finds the handles dead runs none of their
/// finalizers; the precise safepoint after it runs every one, and none of
/// them sees the collector step active.
#[test]
fn native_finalizer_never_runs_inside_a_collection() {
    let _guard = GcTestIsolationGuard::new();
    reset();
    for i in 1..=8 {
        owned_handle(i, record_finalizer);
    }
    let _no_conservative = ConservativeScanDisabledGuard::new();
    full_collection();
    assert_eq!(
        RAN.load(Ordering::SeqCst),
        0,
        "a collection ran a native finalizer"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 8);
    drain_at_safepoints();
    assert_eq!(RAN.load(Ordering::SeqCst), 8);
    assert_eq!(RAN_INSIDE_COLLECTION.load(Ordering::SeqCst), 0);
    full_collection();
    drain_at_safepoints();
    assert_eq!(RAN.load(Ordering::SeqCst), 8, "and none twice");
}

/// (b) Pending releases run oldest first, across collections, in batches: the
/// first safepoint runs one batch and re-arms the poll for the rest.
#[test]
fn pending_releases_drain_in_fifo_order_in_batches() {
    let _guard = GcTestIsolationGuard::new();
    reset();
    let _no_conservative = ConservativeScanDisabledGuard::new();
    // Two collections: everything the first queued precedes the second's.
    for i in 1..=40 {
        owned_handle(i, record_finalizer);
    }
    full_collection();
    let first: Vec<usize> = ORDER.with(|order| order.borrow().clone());
    assert!(first.is_empty(), "the collection ran finalizers: {first:?}");
    for i in 41..=100 {
        owned_handle(i, record_finalizer);
    }
    full_collection();
    assert_eq!(crate::native_handle::deferred_release_count(), 100);
    assert!(gc_safepoint_moving_minor());
    assert_eq!(RAN.load(Ordering::SeqCst), 64, "one batch per safepoint");
    assert!(
        policy::GC_SAFEPOINT_PENDING.with(std::cell::Cell::get),
        "the remainder re-arms the poll"
    );
    drain_at_safepoints();
    let order: Vec<usize> = ORDER.with(|order| order.borrow().clone());
    assert_eq!(order.len(), 100);
    let (older, newer) = order.split_at(40);
    let mut older_sorted = older.to_vec();
    older_sorted.sort_unstable();
    assert_eq!(
        older_sorted,
        (1..=40).collect::<Vec<_>>(),
        "first collection's releases first"
    );
    assert!(newer.iter().all(|&r| r > 40));
    assert_eq!(RAN_INSIDE_COLLECTION.load(Ordering::SeqCst), 0);
}

static THREAD_EXIT_RAN: AtomicUsize = AtomicUsize::new(0);
static THREAD_EXIT_RAN_BEFORE_EXIT: AtomicUsize = AtomicUsize::new(usize::MAX);

unsafe extern "C" fn thread_exit_finalizer(_resource: *mut c_void, _hint: *mut c_void) {
    THREAD_EXIT_RAN.fetch_add(1, Ordering::SeqCst);
}

/// (c) A thread's end point runs the releases still queued and those of its
/// live cells.
#[test]
fn thread_exit_drains_pending_releases() {
    THREAD_EXIT_RAN.store(0, Ordering::SeqCst);
    std::thread::spawn(|| {
        let _guard = GcTestIsolationGuard::new();
        for i in 1..=5 {
            owned_handle(i, thread_exit_finalizer);
        }
        let _no_conservative = ConservativeScanDisabledGuard::new();
        full_collection();
        THREAD_EXIT_RAN_BEFORE_EXIT.store(THREAD_EXIT_RAN.load(Ordering::SeqCst), Ordering::SeqCst);
        assert_eq!(crate::native_handle::deferred_release_count(), 5);
        for i in 6..=8 {
            owned_handle(i, thread_exit_finalizer);
        }
        crate::native_handle::release_thread_handles();
    })
    .join()
    .unwrap();
    assert_eq!(
        THREAD_EXIT_RAN_BEFORE_EXIT.load(Ordering::SeqCst),
        0,
        "ran inside the collection"
    );
    assert_eq!(
        THREAD_EXIT_RAN.load(Ordering::SeqCst),
        8,
        "the end point ran the queue and the live cells, each once"
    );
}

struct LateState(std::cell::Cell<usize>);
impl Drop for LateState {
    fn drop(&mut self) {
        self.0.set(0);
    }
}
std::thread_local! {
    static LATE_STATE: LateState = const { LateState(std::cell::Cell::new(1)) };
}
static LATE_STATE_SEEN: AtomicUsize = AtomicUsize::new(0);
static LATE_STATE_GONE: AtomicUsize = AtomicUsize::new(0);

/// Uses a thread-local with a destructor, as an engine's `block_on` does.
unsafe extern "C" fn late_state_finalizer(_resource: *mut c_void, _hint: *mut c_void) {
    match LATE_STATE.try_with(|state| state.0.get()) {
        Ok(_) => LATE_STATE_SEEN.fetch_add(1, Ordering::SeqCst),
        Err(_) => LATE_STATE_GONE.fetch_add(1, Ordering::SeqCst),
    };
}

/// (c2) A foreign release never runs in a thread-local destructor, where the
/// thread-locals it uses may be gone: at the end point it finds them, and a
/// thread that has no end point runs none.
#[test]
fn foreign_releases_never_run_in_a_thread_local_destructor() {
    for end_point in [true, false] {
        LATE_STATE_SEEN.store(0, Ordering::SeqCst);
        LATE_STATE_GONE.store(0, Ordering::SeqCst);
        std::thread::spawn(move || {
            let _guard = GcTestIsolationGuard::new();
            for i in 1..=2 {
                owned_handle(i, late_state_finalizer);
            }
            let no_conservative = ConservativeScanDisabledGuard::new();
            full_collection();
            drop(no_conservative);
            owned_handle(3, late_state_finalizer);
            assert_eq!(crate::native_handle::deferred_release_count(), 2);
            // Registered after the queue and the cell registry, so destroyed
            // before them.
            LATE_STATE.with(|state| state.0.set(2));
            if end_point {
                crate::native_handle::release_thread_handles();
            }
        })
        .join()
        .unwrap();
        assert_eq!(LATE_STATE_GONE.load(Ordering::SeqCst), 0);
        assert_eq!(
            LATE_STATE_SEEN.load(Ordering::SeqCst),
            if end_point { 3 } else { 0 }
        );
    }
}

per_test_global! {
    static PAYLOAD_DROPS: AtomicUsize = AtomicUsize::new(0);
}

struct Probe;
/// A fixture whose drop reports to shared counters.
impl crate::native_payload::Payload for Probe {
    const RELEASE: crate::native_payload::ReleaseKind = crate::native_payload::ReleaseKind::Foreign;
}

impl Drop for Probe {
    fn drop(&mut self) {
        PAYLOAD_DROPS.fetch_add(1, Ordering::SeqCst);
    }
}

fn install(_proto: &mut native_payload::PayloadPrototype) {}

static FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: crate::native_class_ids::CRYPTO_HASH,
    name: "OwedProbe",
    constructor_export: None,
    constructor_length: 0,
    links_owner: false,
    install_prototype: install,
};

struct PrototypeReset;
impl Drop for PrototypeReset {
    fn drop(&mut self) {
        native_payload::reset_payload_prototypes_for_tests();
    }
}

/// (d) The collection that finds the payloads dead releases their external
/// bytes (its verdict: the post-collection pacing baselines read them as gone),
/// while the drops themselves wait for the safepoint.
#[test]
fn collection_releases_bytes_and_queues_the_drops() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    let _reset = PrototypeReset;
    gc_register_mutable_root_scanner(native_payload::scan_payload_prototype_roots_mut);
    PAYLOAD_DROPS.store(0, Ordering::SeqCst);
    let live_before = policy::external_side_live_bytes();
    for _ in 0..16 {
        let _ = native_payload::alloc(&FAMILY, Probe, 1000, &[]);
    }
    assert_eq!(policy::external_side_live_bytes(), live_before + 16_000);
    let _no_conservative = ConservativeScanDisabledGuard::new();
    full_collection();
    assert_eq!(
        PAYLOAD_DROPS.load(Ordering::SeqCst),
        0,
        "a collection ran a drop"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 16);
    assert_eq!(
        policy::external_side_live_bytes(),
        live_before,
        "the collection released the dead payloads' bytes"
    );
    drain_at_safepoints();
    assert_eq!(PAYLOAD_DROPS.load(Ordering::SeqCst), 16);
    assert_eq!(
        policy::external_side_live_bytes(),
        live_before,
        "and the drops none twice"
    );
}

/// (e) A finalizer that allocates and runs a whole collection is safe: it runs
/// at the safepoint, outside the collection that found it dead, and the
/// releases its own collection queues join the same FIFO.
#[test]
fn finalizer_that_allocates_and_collects_is_safe() {
    let _guard = GcTestIsolationGuard::new();
    reset();
    for i in 1..=3 {
        owned_handle(i, collecting_finalizer);
    }
    let _no_conservative = ConservativeScanDisabledGuard::new();
    full_collection();
    assert_eq!(RAN.load(Ordering::SeqCst), 0);
    // A handle dropped now is found dead by the first finalizer's nested
    // collection and queued behind the two releases still pending.
    owned_handle(4, record_finalizer);
    drain_at_safepoints();
    assert_eq!(RAN.load(Ordering::SeqCst), 4);
    assert_eq!(NESTED_COLLECTIONS.load(Ordering::SeqCst), 3);
    assert_eq!(RAN_INSIDE_COLLECTION.load(Ordering::SeqCst), 0);
    let order: Vec<usize> = ORDER.with(|order| order.borrow().clone());
    assert_eq!(
        *order.last().unwrap(),
        4,
        "queued by a nested collection, run last"
    );
}

/// Throws the number of its resource.
unsafe extern "C-unwind" fn throwing_finalizer(resource: *mut c_void, _hint: *mut c_void) {
    note_run(resource);
    crate::exception::test_throw(resource as usize as f64);
}

fn owe_throwing_release(resource: usize) {
    let handle = owned_handle(resource, unsafe {
        std::mem::transmute::<
            unsafe extern "C-unwind" fn(*mut c_void, *mut c_void),
            unsafe extern "C" fn(*mut c_void, *mut c_void),
        >(throwing_finalizer)
    });
    owe_release(handle);
}

std::thread_local! {
    static UNCAUGHT: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn note_uncaught(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    UNCAUGHT.with(|errors| errors.borrow_mut().push(error));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// (f) A foreign release that throws: the point that ran it goes on with the
/// next one and serves the releases that become owed later, and every error
/// reaches `uncaughtException` at the next microtask boundary.
#[test]
fn a_throwing_release_is_an_uncaught_exception() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    crate::pheap::scan::test_force_scan();
    reset();
    crate::os::test_clear_process_event_listeners();
    let listener =
        crate::closure::js_closure_alloc(crate::fn_info!(note_uncaught, 1; with_declared(1)), 0);
    let listener = crate::value::JSValue::pointer(listener.cast()).bits();
    let event = crate::string::js_string_from_bytes(b"uncaughtException".as_ptr(), 17);
    let event = crate::value::JSValue::string_ptr(event).bits();
    let _ = crate::os::js_process_on(event as i64, listener as i64);

    let mut ran = 0;
    for round in 0..2 {
        owe_throwing_release(10 * round + 1);
        owe_release(owned_handle(10 * round + 2, record_finalizer));
        owe_throwing_release(10 * round + 3);
        assert_eq!(RAN.load(Ordering::SeqCst), ran);
        policy::test_compiled_allocation_slow_path();
        ran += 3;
        assert_eq!(RAN.load(Ordering::SeqCst), ran, "round {round}");
    }
    assert!(UNCAUGHT.with(|errors| errors.borrow().is_empty()));
    crate::promise::js_promise_run_microtasks();
    assert_eq!(
        UNCAUGHT.with(|errors| errors.borrow().clone()),
        [1.0, 3.0, 11.0, 13.0]
    );

    // The boundary's own releases, with no turn after it.
    owe_throwing_release(21);
    crate::promise::js_promise_run_microtasks();
    assert_eq!(
        UNCAUGHT.with(|errors| errors.borrow().last().copied()),
        Some(21.0)
    );
    crate::os::test_clear_process_event_listeners();
}
