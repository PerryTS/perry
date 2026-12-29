//! A program loop that creates one kind of cell and nothing else still
//! collects. Each fixture has a control with its rule removed.

use super::super::*;
use super::support::*;
use crate::arena::sabotage;

/// Collections run by `births` with a full owed from the start.
fn collections_with_a_full_owed(births: impl FnOnce()) -> u64 {
    let _pacing = policy::force_legacy_gc_pacing();
    policy::test_owe_full_to_safepoint();
    let before = progress::gc_total_collection_count();
    births();
    let ran = progress::gc_total_collection_count() - before;
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
    policy::set_safepoint_pending(false);
    ran
}

/// `new Uint8Array(4096)`: a byte cell is old from birth and its allocator
/// never collects, so the completed birth is the loop's allocation point.
#[test]
fn a_loop_of_byte_arrays_reaches_an_allocation_point() {
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let births = || {
        for _ in 0..64 {
            std::hint::black_box(crate::buffer::buffer_alloc(4096));
        }
    };
    test_sabotage_scan_service(true);
    assert_eq!(collections_with_a_full_owed(births), 0);
    test_sabotage_scan_service(false);
    assert!(
        collections_with_a_full_owed(births) > 0,
        "64 byte arrays passed no allocation point"
    );
}

/// The same for small byte arrays, which take a new run only now and then.
#[test]
fn a_loop_of_small_byte_arrays_reaches_an_allocation_point() {
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let births = || {
        for _ in 0..4096 {
            std::hint::black_box(crate::buffer::buffer_alloc(16));
        }
    };
    test_sabotage_scan_service(true);
    assert_eq!(collections_with_a_full_owed(births), 0);
    test_sabotage_scan_service(false);
    assert!(collections_with_a_full_owed(births) > 0);
}

/// `new WeakMap()` is born through the allocation that cannot collect. It must
/// decline new memory while a collection may be owed.
#[test]
fn a_loop_of_no_collect_births_reaches_its_collecting_path() {
    let _guard = GcTestIsolationGuard::new();
    crate::pheap::scan::test_force_scan();
    let births = || {
        for _ in 0..4096 {
            std::hint::black_box(crate::weakref::js_weakmap_new());
        }
    };
    // The first one builds the realm, whose births do collect.
    std::hint::black_box(crate::weakref::js_weakmap_new());
    {
        let _off = sabotage::Guard::arm(sabotage::NO_COLLECT_DECLINES);
        assert_eq!(collections_with_a_full_owed(births), 0);
    }
    assert!(
        collections_with_a_full_owed(births) > 0,
        "4096 births opened new runs without asking the trigger"
    );
}
