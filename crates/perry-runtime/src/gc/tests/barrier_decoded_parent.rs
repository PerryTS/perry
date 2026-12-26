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

#[test]
fn runtime_write_barrier_slot_remembers_old_to_young_edge() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    let child_bits = ptr_bits(young);
    unsafe {
        *fields = child_bits;
    }
    let dirty_page = crate::arena::generation_page_for_addr(fields as usize);
    assert!(!old_page_has_recorded_slot(dirty_page));

    // The `note_array_slot` / `runtime_store_jsvalue_slot` entry point — the
    // one every born-old array element store goes through.
    runtime_write_barrier_slot(old_obj as usize, fields as usize, child_bits);

    assert_eq!(
        remembered_coverage_page_count(),
        1,
        "old→young store through the decoded entry point must dirty the slot page"
    );
    assert!(
        old_page_has_recorded_slot(dirty_page),
        "old-page metadata should mirror the remembered dirty page"
    );

    reset_remembered_set();
}

#[test]
fn resolved_array_store_remembers_an_old_to_young_edge() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    let child = unsafe { alloc_nursery_test_object(0).0 as usize };
    let (arr, elements) = unsafe { alloc_old_test_array(1) };
    let page = crate::arena::generation_page_for_addr(elements as usize);
    assert!(!old_page_has_recorded_slot(page));
    unsafe {
        crate::array::store_array_slot_resolved(arr, 0, f64::from_bits(ptr_bits(child)), 0);
    }
    assert_eq!(unsafe { *elements }, ptr_bits(child));
    assert!(
        old_page_has_recorded_slot(page),
        "resolved stores must retain old edges"
    );
    reset_remembered_set();
}

/// A second inline-slot store onto a page the dirty-page cache already names
/// is answered by the cache alone: still exactly one remembered page, and
/// the parent/child classifications are not consulted (the cache invariant
/// makes the page's record sufficient).
#[test]
fn inline_slot_store_onto_the_cached_dirty_page_is_a_cache_hit() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(2) };
    let child_bits = ptr_bits(young);
    unsafe {
        *fields = child_bits;
        *fields.add(1) = child_bits;
    }
    let page = crate::arena::generation_page_for_addr(fields as usize);
    assert!(!old_page_has_recorded_slot(page));

    runtime_write_barrier_slot(old_obj as usize, fields as usize, child_bits);
    assert_eq!(remembered_coverage_page_count(), 1);
    assert!(old_page_has_recorded_slot(page));

    // Same page, next slot: the cache hit must leave the record untouched and
    // must not require the child to be young — a value the classifier would
    // reject still returns through the cache, because the page is covered.
    let old_child = crate::arena::arena_alloc_gc_old(40, 8, GC_TYPE_OBJECT) as usize;
    runtime_write_barrier_slot(old_obj as usize, fields as usize + 8, ptr_bits(old_child));
    assert_eq!(
        remembered_coverage_page_count(),
        1,
        "a store onto the cached dirty page adds no record"
    );
    assert!(old_page_has_recorded_slot(page));

    reset_remembered_set();
}

/// The same cache hit through the validated-parent entry codegen calls: the
/// hoisted `inline_slot_store_on_cached_dirty_page` test answers before the
/// outlined barrier body is entered — still one remembered page, and a child
/// the classifier would reject still returns through the cache.
#[test]
fn validated_parent_entry_answers_a_cached_dirty_page_store_before_the_body() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(2) };
    let child_bits = ptr_bits(young);
    unsafe {
        *fields = child_bits;
        *fields.add(1) = child_bits;
    }
    let page = crate::arena::generation_page_for_addr(fields as usize);
    assert!(!old_page_has_recorded_slot(page));

    crate::gc::barrier_store::js_write_barrier_slot_validated_parent(
        old_obj as u64,
        fields as u64,
        child_bits,
    );
    assert_eq!(remembered_coverage_page_count(), 1);
    assert!(old_page_has_recorded_slot(page));

    let old_child = crate::arena::arena_alloc_gc_old(40, 8, GC_TYPE_OBJECT) as usize;
    crate::gc::barrier_store::js_write_barrier_slot_validated_parent(
        old_obj as u64,
        (fields as usize + 8) as u64,
        ptr_bits(old_child),
    );
    assert_eq!(
        remembered_coverage_page_count(),
        1,
        "a store onto the cached dirty page through the validated-parent entry adds no record"
    );
    assert!(old_page_has_recorded_slot(page));

    reset_remembered_set();
}

/// The validated-parent entry codegen takes behind its `GC_FLAG_TENURED` gate
/// must remember exactly what the tag-dispatching entry remembers.
#[test]
fn validated_parent_entry_matches_js_write_barrier_slot() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    let child_bits = ptr_bits(young);
    unsafe {
        *fields = child_bits;
    }
    let dirty_page = crate::arena::generation_page_for_addr(fields as usize);
    assert!(!old_page_has_recorded_slot(dirty_page));

    crate::gc::barrier_store::js_write_barrier_slot_validated_parent(
        old_obj as u64,
        fields as u64,
        child_bits,
    );

    assert_eq!(
        remembered_coverage_page_count(),
        1,
        "old→young store through the validated-parent entry must dirty the slot page"
    );
    assert!(old_page_has_recorded_slot(dirty_page));

    // A young parent is not remembered by either entry.
    reset_remembered_set();
    let young_parent = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    crate::gc::barrier_store::js_write_barrier_slot_validated_parent(
        young_parent as u64,
        (young_parent + 8) as u64,
        child_bits,
    );
    assert_eq!(
        remembered_coverage_page_count(),
        0,
        "a young parent is fully traced by every minor and needs no record"
    );
    reset_remembered_set();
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
                        let fields = (malloc_parent as *mut u8)
                            .add(std::mem::size_of::<crate::object::ObjectHeader>());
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

#[test]
fn runtime_write_barrier_slot_malloc_parent_remembers_its_young_edge() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    activate_malloc_registry_for_tests();
    let tracing = gc_trace_enabled();
    let _ = take_write_barrier_trace_counters();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let malloc_parent = gc_malloc(
        std::mem::size_of::<crate::object::ObjectHeader>() + 8,
        GC_TYPE_OBJECT,
    );
    let slot = unsafe {
        (malloc_parent as *mut u8).add(std::mem::size_of::<crate::object::ObjectHeader>())
            as *mut u64
    };
    let child_bits = ptr_bits(young);
    unsafe {
        std::ptr::write(slot, child_bits);
    }

    runtime_write_barrier_slot(malloc_parent as usize, slot as usize, child_bits);

    // Malloc parents must keep their young words valid even through the
    // non-external entry point. Their entries use the (page, owner) external
    // form, because no old-arena page walk can find a malloc allocation.
    assert_eq!(
        remembered_state_fingerprint(),
        (1, 1, 1),
        "non-external malloc-GC parent must record its young edge"
    );

    let counters = take_write_barrier_trace_counters();
    if tracing {
        assert_eq!(counters.calls, 1);
        assert_eq!(
            counters.non_pointer_parent_skips, 0,
            "the parent address is real — it must no longer be rejected as a non-pointer"
        );
        assert_eq!(
            counters.parent_not_old_skips, 0,
            "a malloc parent must not be skipped for being outside the old arena"
        );
    }

    reset_remembered_set();
    clear_marks();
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
        ("above platform heap range", 0x9000_0000_0000),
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

/// `js_write_barrier_birth_slots` replays each stored slot's barrier: a young
/// child in a value slot of an old parent is remembered, at any index (a wide
/// birth's tail past slot 32 included), and a raw numeric lane is skipped
/// even when its double's bits look like a heap address.
#[test]
fn birth_slots_barrier_remembers_value_slots_and_skips_raw_lanes() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let child_bits = ptr_bits(young);

    // Slot 0 is a raw lane holding the child's bits: no barrier.
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    unsafe { *fields = child_bits };
    js_write_barrier_birth_slots(old_obj as u64, fields as u64, 1, 1);
    assert_eq!(
        remembered_coverage_page_count(),
        0,
        "a raw lane owes no barrier"
    );

    // The same slot as a value: remembered.
    js_write_barrier_birth_slots(old_obj as u64, fields as u64, 1, 0);
    let page = crate::arena::generation_page_for_addr(fields as usize);
    assert!(
        old_page_has_recorded_slot(page),
        "a value slot's young child is remembered"
    );
    reset_remembered_set();

    // A wide birth: the young child sits past slot 32, every head slot raw.
    let (old_obj, fields) = unsafe { alloc_old_test_object(40) };
    unsafe {
        for i in 0..40 {
            *fields.add(i) = 0;
        }
        *fields.add(37) = child_bits;
    }
    js_write_barrier_birth_slots(old_obj as u64, fields as u64, 40, u32::MAX);
    let page = crate::arena::generation_page_for_addr(fields as usize + 37 * 8);
    assert!(
        old_page_has_recorded_slot(page),
        "a tail slot's young child is remembered"
    );
    reset_remembered_set();
}

/// THR9: the store site's out-of-line obligations: an old parent's young
/// edge is remembered exactly as the validated-parent entry remembers it, a
/// young arena parent outside an incremental cycle takes no record, and a heap
/// string aliased into the slot is demoted to shared whatever the parent's generation.
#[test]
fn slot_store_obligations_remember_old_parents() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    let child_bits = ptr_bits(young);
    unsafe {
        *fields = child_bits;
    }
    let dirty_page = crate::arena::generation_page_for_addr(fields as usize);
    assert!(!old_page_has_recorded_slot(dirty_page));
    unsafe {
        crate::gc::barrier_store::js_slot_store_obligations(
            old_obj as u64,
            fields as u64,
            child_bits,
        );
    }
    assert_eq!(
        remembered_coverage_page_count(),
        1,
        "old->young store through the obligations entry must dirty the slot page"
    );
    assert!(old_page_has_recorded_slot(dirty_page));

    reset_remembered_set();
    let young_parent = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let s = crate::string::js_string_from_bytes(b"obligations".as_ptr(), 11);
    unsafe {
        (*s).refcount = 1;
        crate::gc::barrier_store::js_slot_store_obligations(
            young_parent as u64,
            (young_parent + 8) as u64,
            child_bits,
        );
        assert_eq!((*s).refcount, 1, "a non-string value leaves strings alone");
    }
    assert_eq!(
        remembered_coverage_page_count(),
        0,
        "a young arena parent is fully traced by every minor and needs no record"
    );
    unsafe {
        crate::gc::barrier_store::js_slot_store_obligations(
            young_parent as u64,
            (young_parent + 8) as u64,
            string_bits(s as usize),
        );
    }
    reset_remembered_set();
}

#[test]
fn bulk_concat_into_an_old_array_remembers_its_young_elements() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    clear_marks();
    let (old_arr, _) = unsafe { alloc_old_test_array(4) };
    unsafe { (*old_arr).length = 0 };
    let mut src = crate::array::js_array_alloc(4);
    for _ in 0..4 {
        let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
        src = crate::array::js_array_push_f64(src, f64::from_bits(ptr_bits(young)));
    }
    let out = crate::array::js_array_concat(old_arr, src);
    assert_eq!(out, old_arr, "test premise: the old destination had room");
    let header = unsafe { header_from_user_ptr(out as *const u8) };
    unsafe { crate::gc::mark_state::set_marked(header) };
    let stats = verify_old_to_young_edges_covered();
    assert!(stats.checked_old_to_young_edges >= 4);
    assert_eq!(stats.missing_edges, 0);
    unsafe { crate::gc::mark_state::clear_marked(header) };
    clear_marks();
    remembered_set_clear();
}
