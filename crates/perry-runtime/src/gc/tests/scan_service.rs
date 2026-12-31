//! Scan targets hold no compiled poll: the runtime serves what is owed to the
//! precise safepoint at points it reaches itself (the end of an evaluated
//! allocation slow path, an external birth). Each fixture has a control with
//! the service removed (`test_sabotage_scan_service`).

use super::super::*;
use super::support::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

unsafe extern "C" fn count_drop(resource: *mut c_void, _hint: *mut c_void) {
    (*(resource as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// An owned native handle that a collection found dead: its drop is queued and
/// the precise safepoint owes it.
fn owe_one_release(drops: &'static AtomicUsize) {
    let name = b"ScanService";
    let value = crate::native_handle::js_native_handle_new_owned(
        drops as *const AtomicUsize as i64,
        crate::native_handle::js_native_handle_type_id(name.as_ptr(), name.len()),
        0,
        0,
        count_drop as *mut c_void,
        name.as_ptr(),
        name.len() as i64,
    );
    let handle = crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::native_handle::NativeHandleHeader>()
        as *mut crate::native_handle::NativeHandleHeader;
    assert!(!handle.is_null());
    unsafe { crate::native_handle::finalize_native_handle_for_gc(handle) };
}

unsafe extern "C" fn count_leaf_drop(resource: *mut c_void, _hint: *mut c_void) {
    (*(resource as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// A payload vtable that states the leaf kind (the fixture's drop only counts).
static LEAF_VTABLE: crate::native_payload::PayloadVTable = crate::native_payload::PayloadVTable {
    drop: count_leaf_drop,
    stream: None,
    release: crate::native_payload::ReleaseKind::Leaf,
};

/// A dead payload cell of the leaf kind: its drop is queued.
fn owe_one_leaf_release(drops: &'static AtomicUsize) {
    let handle = unsafe {
        crate::native_handle::native_handle_new_rust_payload(
            drops as *const AtomicUsize as *mut c_void,
            0x5ca1_ab1e,
            &LEAF_VTABLE,
            "ScanServiceLeaf",
            false,
        )
    };
    assert!(!handle.is_null());
    unsafe { crate::native_handle::finalize_native_handle_for_gc(handle) };
}

/// A leaf release (a payload type that states `ReleaseKind::Leaf`) runs at the
/// allocation slow path a runtime function entered.
#[test]
fn leaf_release_runs_at_the_allocation_slow_path_on_scan_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    owe_one_leaf_release(&DROPS);
    assert_eq!(crate::native_handle::deferred_release_count(), 1);
    assert!(test_safepoint_owed());
    // Control: with the service removed the slow path leaves the release owed.
    test_sabotage_scan_service(true);
    test_allocation_slow_path();
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(crate::native_handle::deferred_release_count(), 1);
    assert!(test_safepoint_owed());
    test_sabotage_scan_service(false);
    test_allocation_slow_path();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "the allocation slow path did not run the owed leaf release"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
    assert!(!test_safepoint_owed(), "the served request stayed armed");
}

/// A foreign release (the C finalizer of an owned handle) does not run at an
/// allocation slow path a runtime function entered: it stays owed, and the
/// slow path compiled code enters runs it.
#[test]
fn foreign_release_waits_for_the_compiled_slow_path_on_scan_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    owe_one_release(&DROPS);
    assert_eq!(crate::native_handle::deferred_release_count(), 1);
    test_allocation_slow_path();
    test_allocation_slow_path();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        0,
        "a foreign release ran at a slow path a runtime function entered"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 1);
    assert!(
        test_safepoint_owed(),
        "the foreign release is no longer owed"
    );
    // Control: with the service removed the compiled entry leaves it owed too.
    test_sabotage_scan_service(true);
    test_compiled_allocation_slow_path();
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    test_sabotage_scan_service(false);
    test_compiled_allocation_slow_path();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "the compiled slow path did not run the owed foreign release"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
    assert!(!test_safepoint_owed(), "the served request stayed armed");
}

/// The symbol compiled code calls on an inline miss is that entry.
#[test]
fn the_inline_slow_alloc_symbol_runs_owed_foreign_releases_on_scan_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    owe_one_release(&DROPS);
    let total = 32usize;
    unsafe {
        let state = crate::arena::js_inline_arena_state();
        let raw = crate::arena::js_inline_arena_slow_alloc(state, total, 8);
        assert!(!raw.is_null());
        // The caller's part of the birth: an idle header over zeroed bytes.
        std::ptr::write_bytes(raw, 0, total);
        let header = raw as *mut GcHeader;
        (*header).obj_type = GC_TYPE_STRING;
        (*header).gc_flags = GC_FLAG_ARENA;
        (*header).size = gc_header_size_word(total);
    }
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "js_inline_arena_slow_alloc did not run the owed foreign release"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
}

/// R-RELEASE-ENTRY: the symbol compiled code calls before a native call runs
/// the foreign releases owed before it. Control: the runtime-side way into the
/// same operation (a native handle born from a runtime frame, the allocation
/// slow path a runtime function enters) leaves them owed.
#[test]
fn the_native_entry_symbol_runs_owed_foreign_releases_on_scan_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    owe_one_release(&DROPS);
    // A second handle is born and dies with the first release owed: the
    // birth is entered from this (runtime) frame.
    owe_one_release(&DROPS);
    test_allocation_slow_path();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        0,
        "a foreign release ran at a birth a runtime function entered"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 2);
    // Control: with the service removed the entry leaves them owed too.
    test_sabotage_scan_service(true);
    js_gc_native_entry();
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    test_sabotage_scan_service(false);
    js_gc_native_entry();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        2,
        "js_gc_native_entry did not run the owed foreign releases"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
}

/// The entry runs nothing inside a no-collect region (compiled code a runtime
/// function called back from one), and nothing on a precise target.
#[test]
fn the_native_entry_symbol_respects_no_collect_regions_and_precise_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    owe_one_release(&DROPS);
    js_gc_native_entry();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        0,
        "the entry ran a release on a precise target"
    );
    crate::pheap::scan::test_force_scan();
    {
        let _region = GcSuppressScope::new();
        js_gc_native_entry();
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            0,
            "the entry ran a foreign release inside a no-collect region"
        );
    }
    js_gc_native_entry();
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
}

extern "C" fn native_body(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    a: f64,
) -> f64 {
    // Whether the releases owed at the call had run when the body started.
    a * 10.0 + crate::native_handle::deferred_release_count() as f64
}

/// R-RELEASE-ENTRY: a runtime frame that calls a native function value (a
/// built-in's callback, a promise reaction) runs the owed foreign releases
/// before the body. Controls: the service removed, a no-collect region, a
/// precise target.
#[test]
fn a_call_of_a_native_function_value_runs_owed_foreign_releases_first() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    let closure = crate::closure::js_closure_alloc(crate::fn_info!(native_body, 1), 0);
    let call =
        || crate::closure::js_closure_call1(closure, crate::closure::plain_call_receiver(), 4.0);
    owe_one_release(&DROPS);
    assert_eq!(call(), 41.0, "a precise target ran a release at a call");
    crate::pheap::scan::test_force_scan();
    test_sabotage_scan_service(true);
    assert_eq!(call(), 41.0);
    test_sabotage_scan_service(false);
    {
        let _region = GcSuppressScope::new();
        assert_eq!(call(), 41.0, "a release ran inside a no-collect region");
    }
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(call(), 40.0, "the body ran before the owed release");
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
}

/// The same for a runtime builtin with fixed parameters, whose body the
/// per-arity entry enters without its ladder (`enters_builtin_body`).
#[test]
fn a_call_of_a_builtin_function_value_runs_owed_foreign_releases_first() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let info = crate::fn_info!(native_body, 1; with_flags(crate::closure::FN_BUILTIN));
    let closure = crate::closure::js_closure_alloc(info, 0);
    let call =
        || crate::closure::js_closure_call1(closure, crate::closure::plain_call_receiver(), 4.0);
    owe_one_release(&DROPS);
    test_sabotage_scan_service(true);
    assert_eq!(call(), 41.0);
    test_sabotage_scan_service(false);
    assert_eq!(call(), 40.0, "the builtin ran before the owed release");
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
}

/// The same through `f.apply(this, list)`, which enters the body directly.
#[test]
fn an_apply_of_a_builtin_function_value_runs_owed_foreign_releases_first() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let info = crate::fn_info!(native_body, 1; with_flags(crate::closure::FN_BUILTIN));
    let closure = crate::closure::js_closure_alloc(info, 0);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let target = f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits());
    let apply = || unsafe { crate::closure::try_native_apply(target, undefined, undefined) };
    owe_one_release(&DROPS);
    test_sabotage_scan_service(true);
    assert!(
        apply().is_some(),
        "premise: the direct entry serves the call"
    );
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    test_sabotage_scan_service(false);
    assert!(apply().is_some());
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
}

unsafe extern "C" fn collect_and_churn(resource: *mut c_void, _hint: *mut c_void) {
    (*(resource as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    crate::gc::js_gc_collect();
    for i in 0..2000 {
        crate::string::js_string_from_bytes([b'z', i as u8].as_ptr(), 2);
    }
}

/// A release may allocate and collect. What the caller evaluated for the call
/// it is about to make (here one string only the caller's frame holds) is
/// found by the stack scan and survives it.
#[test]
fn an_argument_evaluated_before_the_entry_survives_a_release_that_collects() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let name = b"ScanServiceCollects";
    let value = crate::native_handle::js_native_handle_new_owned(
        &DROPS as *const AtomicUsize as i64,
        crate::native_handle::js_native_handle_type_id(name.as_ptr(), name.len()),
        0,
        0,
        collect_and_churn as *mut c_void,
        name.as_ptr(),
        name.len() as i64,
    );
    let handle = crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::native_handle::NativeHandleHeader>()
        as *mut crate::native_handle::NativeHandleHeader;
    unsafe { crate::native_handle::finalize_native_handle_for_gc(handle) };
    let text = b"an evaluated argument, long enough for a heap string";
    let argument = std::hint::black_box(crate::string::js_string_from_bytes(
        text.as_ptr(),
        text.len() as u32,
    ));
    js_gc_native_entry();
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    let argument = std::hint::black_box(argument);
    let bytes = unsafe {
        std::slice::from_raw_parts(
            crate::string::string_data(argument),
            (*argument).byte_len as usize,
        )
    };
    assert_eq!(bytes, text);
}

thread_local! {
    /// State a runtime frame holds across an allocation and a release reaches.
    static HELD: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}
static HELD_CONFLICTS: AtomicUsize = AtomicUsize::new(0);

/// A foreign finalizer that touches [`HELD`]; a borrow it finds open is the
/// defect (a real finalizer would panic or corrupt there).
unsafe extern "C" fn touch_held(resource: *mut c_void, _hint: *mut c_void) {
    (*(resource as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    HELD.with(|held| match held.try_borrow_mut() {
        Ok(mut held) => held.push(1),
        Err(_) => {
            HELD_CONFLICTS.fetch_add(1, Ordering::SeqCst);
        }
    });
}

fn owe_one_release_that_touches_held(runs: &'static AtomicUsize) {
    let name = b"ScanServiceHeld";
    let value = crate::native_handle::js_native_handle_new_owned(
        runs as *const AtomicUsize as i64,
        crate::native_handle::js_native_handle_type_id(name.as_ptr(), name.len()),
        0,
        0,
        touch_held as *mut c_void,
        name.as_ptr(),
        name.len() as i64,
    );
    let handle = crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::native_handle::NativeHandleHeader>()
        as *mut crate::native_handle::NativeHandleHeader;
    unsafe { crate::native_handle::finalize_native_handle_for_gc(handle) };
}

/// R-RELEASE-FREE: a foreign finalizer that would touch state held by an
/// allocating runtime frame is not run at that allocation, and is run at the
/// next point with no runtime frame above. Control: with every slow path
/// running foreign releases (the rule removed) the finalizer meets the borrow.
#[test]
fn a_release_never_runs_under_a_runtime_frame_that_holds_state() {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    static CONTROL_RUNS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    HELD_CONFLICTS.store(0, Ordering::SeqCst);
    // A runtime frame: it holds a borrow of its state across an allocation.
    let allocate_while_holding = || {
        HELD.with(|held| {
            let _held = held.borrow_mut();
            test_allocation_slow_path();
        })
    };

    // Control.
    owe_one_release_that_touches_held(&CONTROL_RUNS);
    test_sabotage_release_kind(true);
    allocate_while_holding();
    test_sabotage_release_kind(false);
    assert_eq!(CONTROL_RUNS.load(Ordering::SeqCst), 1);
    assert_eq!(
        HELD_CONFLICTS.load(Ordering::SeqCst),
        1,
        "control: the finalizer did not meet the held borrow"
    );
    HELD_CONFLICTS.store(0, Ordering::SeqCst);

    owe_one_release_that_touches_held(&RUNS);
    allocate_while_holding();
    assert_eq!(
        RUNS.load(Ordering::SeqCst),
        0,
        "a foreign release ran under a runtime frame that holds state"
    );
    assert_eq!(HELD_CONFLICTS.load(Ordering::SeqCst), 0);
    assert_eq!(crate::native_handle::deferred_release_count(), 1);
    assert!(test_safepoint_owed());
    // The next frame-free point: compiled code's own slow path.
    test_compiled_allocation_slow_path();
    assert_eq!(RUNS.load(Ordering::SeqCst), 1);
    assert_eq!(HELD_CONFLICTS.load(Ordering::SeqCst), 0);
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
    assert!(HELD.with(|held| !held.borrow().is_empty()));
}

/// The microtask boundary's safepoint is the other frame-free point.
#[test]
fn foreign_release_runs_at_the_precise_safepoint_on_scan_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    owe_one_release(&DROPS);
    test_allocation_slow_path();
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    assert!(gc_safepoint_moving_minor(), "the safepoint was blocked");
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
}

/// Precise targets are unchanged: the allocation slow path runs no release,
/// the precise safepoint does.
#[test]
fn owed_release_waits_for_the_precise_safepoint_on_precise_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    assert!(!crate::pheap::scan::scanning());
    owe_one_release(&DROPS);
    test_allocation_slow_path();
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(crate::native_handle::deferred_release_count(), 1);
    assert!(test_safepoint_owed());
    assert!(gc_safepoint_moving_minor(), "the safepoint was blocked");
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
}

/// A release is not run inside a no-collect region or under a root lock; it
/// stays owed and the next slow path of its kind serves it.
#[test]
fn owed_release_stays_owed_inside_a_no_collect_region_on_scan_targets() {
    static LEAF_DROPS: AtomicUsize = AtomicUsize::new(0);
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    // The foreign one first: the birth of the second cell is an allocation
    // point, which would serve a leaf release queued before it.
    owe_one_release(&DROPS);
    owe_one_leaf_release(&LEAF_DROPS);
    assert_eq!(crate::native_handle::deferred_release_count(), 2);
    {
        let _region = GcSuppressScope::new();
        test_compiled_allocation_slow_path();
        assert_eq!(
            LEAF_DROPS.load(Ordering::SeqCst) + DROPS.load(Ordering::SeqCst),
            0,
            "a release ran in a no-collect region"
        );
        assert!(test_safepoint_owed());
    }
    test_allocation_slow_path();
    assert_eq!(LEAF_DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    test_compiled_allocation_slow_path();
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
}

/// The handle registry's owed trace (`perry_ffi_gc_request_handle_collection`)
/// is a full at the next external birth.
#[test]
fn owed_handle_trace_runs_at_an_external_birth_on_scan_targets() {
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    full_trace::perry_ffi_gc_request_handle_collection(1, 2);
    assert!(test_safepoint_owed());
    let before = progress::gc_total_collection_count();
    // Control: with the service removed the birth point does nothing.
    test_sabotage_scan_service(true);
    external_birth_point();
    assert_eq!(progress::gc_total_collection_count(), before);
    assert!(test_safepoint_owed());
    test_sabotage_scan_service(false);
    external_birth_point();
    assert!(
        progress::gc_total_collection_count() > before,
        "the external birth did not run the owed trace"
    );
    assert!(!test_safepoint_owed());
    // Nothing owed: the birth point is inert.
    let after = progress::gc_total_collection_count();
    external_birth_point();
    assert_eq!(progress::gc_total_collection_count(), after);
}

/// The same trace at a handle registration ([`handle_birth_point`]), which
/// serves nothing but an owed handle trace.
#[test]
fn owed_handle_trace_runs_at_a_handle_registration_on_scan_targets() {
    let _guard = GcTestIsolationGuard::new();
    let _schedule = schedule::ScheduleGuard::off();
    // A handle birth serves nothing on a thread whose collector is not set up,
    // and this test allocates nothing.
    crate::gc::gc_init();
    crate::pheap::scan::test_force_scan();
    let before = progress::gc_total_collection_count();
    arm_precise_safepoint();
    handle_birth_point();
    assert_eq!(progress::gc_total_collection_count(), before);
    full_trace::perry_ffi_gc_request_handle_collection(1, 2);
    test_sabotage_scan_service(true);
    handle_birth_point();
    assert_eq!(progress::gc_total_collection_count(), before);
    test_sabotage_scan_service(false);
    handle_birth_point();
    let after = progress::gc_total_collection_count();
    assert!(
        after > before,
        "the registration did not run the owed trace"
    );
    handle_birth_point();
    assert_eq!(progress::gc_total_collection_count(), after);
}

/// Rate 1 forces a collection at every allocation slow path and every handle
/// registration, with nothing due; rate 0 forces none.
// The seeded schedule is an instrument; a release test binary has none.
#[cfg(perry_gc_instruments)]
#[test]
fn a_rate_one_schedule_collects_at_every_allocation_slow_path_on_scan_targets() {
    let _guard = GcTestIsolationGuard::new();
    // As in the test above: a handle birth serves nothing before this.
    crate::gc::gc_init();
    crate::pheap::scan::test_force_scan();
    let collections_of = |rate: f64| {
        let _schedule = schedule::ScheduleGuard::set(7, schedule::rate_threshold(rate));
        let before = progress::gc_total_collection_count();
        for _ in 0..3 {
            gc_check_trigger();
        }
        handle_birth_point();
        progress::gc_total_collection_count() - before
    };
    assert_eq!(collections_of(0.0), 0);
    assert_eq!(collections_of(1.0), 4);
}

/// R-COMPILED-POINT: where the scan cannot read the runtime's frames (wasm) an
/// allocation never collects, however much is owed; a refill of compiled code
/// starts what is due. The control: the same allocations collect where the
/// scan reads every frame.
#[test]
fn a_scan_without_runtime_frames_collects_in_compiled_code_only() {
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let text = b"a cell only a runtime local holds, forty bytes";
    let make = || crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32) as usize;
    let allocated = |cell: usize| crate::pheap::is_cell_start(cell - GC_HEADER_SIZE);
    let collections = progress::gc_total_collection_count;
    let allocate = || {
        let before = collections();
        for _ in 0..8 {
            test_owe_full_to_safepoint();
            test_allocation_slow_path();
        }
        collections() - before
    };
    assert!(allocate() > 0);

    let _wasm = crate::gc::roots::ConservativeScanEffectiveTestGuard::set(false);
    assert!(crate::pheap::scan::compiled_points_only());
    let before =
        crate::pheap::scan::set_sabotage(crate::pheap::scan::NOSTACK | crate::pheap::scan::NOREGS);
    let cell = make();
    assert_eq!(allocate(), 0);
    assert!(!gc_try_emergency_reclaim());
    assert!(allocated(cell));
    assert!(test_safepoint_owed());
    test_compiled_allocation_slow_path();
    assert!(!allocated(cell));
    assert!(!test_safepoint_owed());
    crate::pheap::scan::set_sabotage(before);
}

extern "C" fn native_callee(
    _callee: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    value
}

/// R-COMPILED-POINT for a callee that holds no poll: a call of a native
/// function value runs what is owed before it enters the body, so a runtime
/// loop over a built-in callback collects. Red without
/// `safepoint::collect_before_value_call`: the cell is still there. (That the
/// callee and the operands are kept is checked in the linked module,
/// `pheap::wasm_checks`: here the scan would find them in the frames.)
#[test]
fn a_call_of_a_native_function_value_collects_where_only_compiled_code_does() {
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let callee = crate::closure::js_closure_alloc(crate::fn_info!(native_callee, 1), 0);
    let call = || {
        crate::closure::js_closure_call1(callee, crate::closure::JsThis::UNDEFINED, 7.0);
    };
    let _wasm = crate::gc::roots::ConservativeScanEffectiveTestGuard::set(false);
    assert!(crate::pheap::scan::compiled_points_only());
    let collections = progress::gc_total_collection_count;
    let before = collections();
    call();
    assert_eq!(collections(), before, "nothing was owed");
    test_owe_full_to_safepoint();
    test_allocation_slow_path();
    assert_eq!(collections(), before);
    call();
    assert!(collections() > before);
    assert!(!test_safepoint_owed());
}
