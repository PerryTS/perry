//! #7187: the Rust-side write-barrier entry points hand
//! `write_barrier_slot_inner` a parent address they already hold, without
//! re-encoding it as a bare `u64` for `decode_heap_addr` to re-derive (that arm
//! pays a full `classify_heap_generation` immediately before
//! `barrier_parent_needs_remembering` classifies the same address again).
//!
//! These tests pin the two things the decoded route depends on: that it leaves the
//! collector exactly the remembered set the NaN-boxed route does, and that the
//! filtering the round-trip would provide is explicit — `malloc_gc_parent_addr`
//! DEREFERENCES its argument.

use super::super::barrier::malloc_gc_parent_addr;
use super::super::*;
use super::support::*;

fn remembered_maintenance_entry_count() -> usize {
    let external_dirty =
        EXTERNAL_DIRTY_SLOT_PAGES.with(|s| s.borrow().values().map(Vec::len).sum::<usize>());
    let fallback = REMEMBERED_SET.with(|s| s.borrow().len());
    external_dirty + fallback
}

/// The remembered-set state a barrier call produced, as the collector will
/// later read it. Compared between the decoded and NaN-boxed entry points —
/// counter names may differ (that IS the observable delta, pinned separately
/// below), but what reaches the collector must not.
fn remembered_state_fingerprint() -> (usize, usize, usize) {
    (
        remembered_set_size(),
        remembered_coverage_page_count(),
        remembered_maintenance_entry_count(),
    )
}

/// The decoded entry point (raw parent address) lists the old parent.
#[test]
fn runtime_write_barrier_slot_remembers_old_to_young_edge() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    let child_bits = ptr_bits(young);
    unsafe {
        *fields = child_bits;
    }
    assert_parent_not_remembered(old_obj as usize, "raw write");
    runtime_write_barrier_slot(old_obj as usize, fields as usize, child_bits);
    assert_remembered_parent_keeps(old_obj as usize, young, "runtime_write_barrier_slot");
}

/// A resolved array store into an old array does the store and lists the array.
#[test]
fn resolved_array_store_remembers_an_old_to_young_edge() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = unsafe { alloc_nursery_test_object(0).0 as usize };
    let (arr, elements) = unsafe { alloc_old_test_array(1) };
    assert_parent_not_remembered(arr as usize, "before the store");
    unsafe {
        crate::array::store_array_slot_resolved(arr, 0, f64::from_bits(ptr_bits(child)), 0);
    }
    assert_eq!(unsafe { *elements }, ptr_bits(child));
    assert_remembered_parent_keeps(arr as usize, child, "store_array_slot_resolved");
}

/// The validated-parent entry lists the old parent, once.
#[test]
fn validated_parent_entry_matches_js_write_barrier_slot() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    let child_bits = ptr_bits(young);
    unsafe {
        *fields = child_bits;
    }
    assert_parent_not_remembered(old_obj as usize, "raw write");
    let before = crate::pheap::remset_len();
    crate::gc::barrier_store::js_write_barrier_slot_validated_parent(
        old_obj as u64,
        fields as u64,
        child_bits,
    );
    js_write_barrier_slot(ptr_bits(old_obj as usize), fields as u64, child_bits);
    assert_eq!(
        crate::pheap::remset_len(),
        before + 1,
        "both entries name the same parent: one record"
    );
    assert_remembered_parent_keeps(
        old_obj as usize,
        young,
        "js_write_barrier_slot_validated_parent",
    );
}

#[test]
fn runtime_write_barrier_slot_matches_nanboxed_entry_point() {
    let _guard = GcTestIsolationGuard::new();
    activate_malloc_registry_for_tests();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let old_child = crate::arena::arena_alloc_gc_old(40, 8, GC_TYPE_OBJECT) as usize;
    let malloc_child = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(malloc_child);
    }

    // Every parent generation the barrier distinguishes, paired with every
    // child kind. `malloc_parent` is the case a `decode_heap_addr` filter would reject
    // outright (classify == Unknown → address 0 → `NonPointerParentSkips`); the decoded
    // route reaches `barrier_parent_needs_remembering` and exits at `ParentNotOldSkips`
    // instead. Same remembered-set effect.
    let malloc_parent = gc_malloc(
        std::mem::size_of::<crate::object::ObjectHeader>() + 8,
        GC_TYPE_OBJECT,
    );
    let children: [(&str, u64); 4] = [
        ("young", ptr_bits(young)),
        ("old", ptr_bits(old_child)),
        ("malloc", ptr_bits(malloc_child as usize)),
        ("primitive", 1.5f64.to_bits()),
    ];

    for (child_label, child_bits) in children {
        for parent_label in ["old", "nursery", "malloc"] {
            let (parent_addr, slot_addr) = unsafe {
                match parent_label {
                    "old" => {
                        let (obj, fields) = alloc_old_test_object(1);
                        (obj as usize, fields as usize)
                    }
                    "nursery" => {
                        let (obj, fields) = alloc_nursery_test_object(1);
                        (obj as usize, fields as usize)
                    }
                    _ => {
                        let fields =
                            malloc_parent.add(std::mem::size_of::<crate::object::ObjectHeader>());
                        (malloc_parent as usize, fields as usize)
                    }
                }
            };
            unsafe {
                std::ptr::write(slot_addr as *mut u64, child_bits);
            }

            reset_remembered_set();
            js_write_barrier_slot(ptr_bits(parent_addr), slot_addr as u64, child_bits);
            let nanboxed = remembered_state_fingerprint();

            reset_remembered_set();
            runtime_write_barrier_slot(parent_addr, slot_addr, child_bits);
            let decoded = remembered_state_fingerprint();

            reset_remembered_set();
            unsafe { runtime_write_barrier_resolved_slot(parent_addr, slot_addr, child_bits) };
            assert_eq!(
                remembered_state_fingerprint(),
                decoded,
                "parent={parent_label} child={child_label}: the inline header gate must \
                 preserve the ordinary barrier's remembered set"
            );

            assert_eq!(
                decoded, nanboxed,
                "parent={parent_label} child={child_label}: the decoded entry point must \
                 leave the collector exactly the remembered set the NaN-boxed one does"
            );
        }
    }

    reset_remembered_set();
    clear_marks();
}

/// A malloc object that is no old cell is a parent that owes a record too.
#[test]
fn runtime_write_barrier_slot_malloc_parent_remembers_its_young_edge() {
    let _guard = GcTestIsolationGuard::new();
    activate_malloc_registry_for_tests();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let malloc_parent = gc_malloc(
        std::mem::size_of::<crate::object::ObjectHeader>() + 8,
        GC_TYPE_OBJECT,
    );
    let slot = unsafe {
        malloc_parent.add(std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64
    };
    let child_bits = ptr_bits(young);
    unsafe {
        std::ptr::write(slot, child_bits);
    }
    let before = crate::pheap::remset_len();
    assert_parent_not_remembered(malloc_parent as usize, "raw write");
    runtime_write_barrier_slot(malloc_parent as usize, slot as usize, child_bits);
    assert!(
        parent_remembered(malloc_parent as usize),
        "a malloc parent must record its young edge"
    );
    assert_eq!(crate::pheap::remset_len(), before + 1);
    unsafe {
        std::ptr::write(slot, 0);
    }
    let _ = gc_collect_minor();
}

#[cfg(target_pointer_width = "64")]
#[test]
fn runtime_barrier_entry_points_reject_implausible_parents_without_dereferencing() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    let tracing = gc_trace_enabled();
    let _ = take_write_barrier_trace_counters();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let child_bits = ptr_bits(young);
    let mut slot = child_bits;
    let slot_addr = &mut slot as *mut u64 as usize;

    // `barrier_parent_needs_remembering` → `malloc_gc_parent_addr`
    // DEREFERENCES `parent - GC_HEADER_SIZE`. Every one of these owner shapes
    // reaches the runtime barrier entry points in the wild and none may be
    // dereferenced:
    //   - the `closure/dynamic_props` side-table owner key (real: its own unit
    //     test parks props under `0xC10C_AB1E_0000_1803`),
    //   - native handle-band ids (`#4740`, `#6271`),
    //   - a heap-shaped but unaligned word.
    let implausible: [(&str, usize); 6] = [
        ("closure prop owner key", 0xC10C_AB1E_0000_1803),
        ("common handle band", 0x1234),
        ("fetch handle band", 0x4_0010),
        ("proxy id band", 0xF_0008),
        (
            "above platform heap range",
            crate::value::addr_class::HEAP_ADDR_END as usize + 0x1000_0000_0000,
        ),
        ("unaligned heap-shaped word", 0x0000_7f31_0000_1003),
    ];

    for (label, parent) in implausible {
        runtime_write_barrier_slot(parent, slot_addr, child_bits);
        runtime_write_barrier_external_slot(parent, slot_addr, child_bits);
        runtime_write_barrier_gc_slot(parent, slot_addr, child_bits);
        assert_eq!(
            remembered_state_fingerprint(),
            (0, 0, 0),
            "{label}: an implausible parent must record no edge"
        );
    }

    let counters = take_write_barrier_trace_counters();
    if tracing {
        assert_eq!(counters.calls, 18);
        assert_eq!(
            counters.non_pointer_parent_skips, 18,
            "every implausible parent must be rejected before any header read"
        );
        assert_eq!(counters.old_to_young_slow_hits, 0);
    }

    // The predicate itself, pinned: `malloc_gc_parent_addr` must answer false
    // without dereferencing. If the guard is removed this line segfaults
    // rather than failing, which is the point of asserting it here as well as
    // through the entry points above.
    for (label, parent) in implausible {
        assert!(
            !malloc_gc_parent_addr(parent),
            "{label}: must not be classified as a malloc-GC parent"
        );
    }

    reset_remembered_set();
}

/// The birth-slots barrier lists the parent for a young child in a value slot
/// (also past the 32 slots the mask describes) and not for a raw lane.
#[test]
fn birth_slots_barrier_remembers_value_slots_and_skips_raw_lanes() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let child_bits = ptr_bits(young);
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    unsafe { *fields = child_bits };
    js_write_barrier_birth_slots(old_obj as u64, fields as u64, 1, 1);
    assert_parent_not_remembered(old_obj as usize, "a raw lane owes no barrier");
    js_write_barrier_birth_slots(old_obj as u64, fields as u64, 1, 0);
    assert_remembered_parent_keeps(old_obj as usize, young, "value slot");

    let tail = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(40) };
    unsafe {
        for i in 0..40 {
            *fields.add(i) = 0;
        }
        *fields.add(37) = ptr_bits(tail);
    }
    js_write_barrier_birth_slots(old_obj as u64, fields as u64, 40, u32::MAX);
    assert_remembered_parent_keeps(old_obj as usize, tail, "tail slot past the mask");
}

/// The obligations entry lists the old parent.
#[test]
fn slot_store_obligations_remember_old_parents() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    let child_bits = ptr_bits(young);
    unsafe {
        *fields = child_bits;
    }
    assert_parent_not_remembered(old_obj as usize, "raw write");
    unsafe {
        crate::gc::barrier_store::js_slot_store_obligations(
            old_obj as u64,
            fields as u64,
            child_bits,
        );
    }
    assert_remembered_parent_keeps(old_obj as usize, young, "js_slot_store_obligations");
}

/// A bulk concat into an old array with room lists the array for its young elements.
#[test]
fn bulk_concat_into_an_old_array_remembers_its_young_elements() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let (old_arr, _) = unsafe { alloc_old_test_array(4) };
    unsafe { crate::array::array_truncate_length(old_arr, 0) };
    let mut src = crate::array::js_array_alloc(4);
    let mut children = Vec::new();
    for _ in 0..4 {
        let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
        children.push(young);
        src = crate::array::js_array_push_f64(src, f64::from_bits(ptr_bits(young)));
    }
    let out = crate::array::js_array_concat(old_arr, src);
    assert_eq!(out, old_arr, "test premise: the old destination had room");
    assert_eq!(unsafe { (*old_arr).length }, 4);
    assert_remembered_parent_keeps(old_arr as usize, children, "js_array_concat");
}
