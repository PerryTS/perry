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

/// A loop whose births all go into free holes of used pages: each hole of the
/// open page is taken without asking, each new page asks the trigger.
#[test]
fn a_loop_of_births_into_holes_reaches_the_trigger() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::pheap::scan::test_force_scan();
    let birth = || crate::arena::arena_alloc_gc(24, 8, GC_TYPE_STRING) as usize;
    unsafe {
        let (holder, elements) = alloc_old_test_array(4096);
        let mut root = ptr_bits(holder as usize);
        js_gc_register_global_root(&mut root as *mut u64 as i64);
        for i in 0..8192 {
            let cell = birth();
            if i % 2 == 0 {
                *elements.add(i / 2) = string_bits(cell);
            }
        }
        crate::pheap::remember_all(header_from_user_ptr(holder as *const u8) as *mut u8);
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
            kind: GcTriggerKind::Direct,
            steps_before: Some(GcStepSnapshot::current()),
        });
        crate::pheap::set_gaps_first(Some(true));
        // The cells of a hole page are two slots apart.
        let (a, b, c) = (birth(), birth(), birth());
        assert!(
            b - a == c - b && b - a == 2 * crate::pheap::cell_bytes(crate::pheap::class_of(32))
        );
        let births = || {
            for _ in 0..2048 {
                std::hint::black_box(birth());
            }
        };
        {
            let _off = sabotage::Guard::arm(sabotage::PAGE_TRIGGER);
            assert_eq!(collections_with_a_full_owed(births), 0);
        }
        assert!(
            collections_with_a_full_owed(births) > 0,
            "2048 births into holes asked no trigger"
        );
        crate::pheap::set_gaps_first(None);
    }
}
