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

#[test]
fn owed_release_runs_at_the_allocation_slow_path_on_scan_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    owe_one_release(&DROPS);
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
        "the allocation slow path did not run the owed release"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
    assert!(!test_safepoint_owed(), "the served request stayed armed");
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
/// stays owed and the next slow path serves it.
#[test]
fn owed_release_stays_owed_inside_a_no_collect_region_on_scan_targets() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    owe_one_release(&DROPS);
    {
        let _region = GcSuppressScope::new();
        test_allocation_slow_path();
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            0,
            "a release ran in a no-collect region"
        );
        assert!(test_safepoint_owed());
    }
    test_allocation_slow_path();
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
}

/// The handle registry's owed trace (`perry_ffi_gc_request_handle_collection`)
/// is a full at the next external birth.
#[test]
fn owed_handle_trace_runs_at_an_external_birth_on_scan_targets() {
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    full_trace::perry_ffi_gc_request_handle_collection();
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
