use super::super::*;
use super::support::*;

#[test]
fn test_large_buffer_and_typed_array_enter_valid_pointer_set() {
    let _isolation = copying_nursery_isolation_lock();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();

    let buffer = crate::buffer::buffer_alloc(LARGE_OBJECT_THRESHOLD_BYTES as u32) as usize;
    let typed_array = crate::typedarray::typed_array_alloc(
        crate::typedarray::KIND_UINT8,
        LARGE_OBJECT_THRESHOLD_BYTES as u32,
    ) as usize;
    assert!(crate::arena::pointer_in_old_gen(buffer));
    assert!(crate::arena::pointer_in_old_gen(typed_array));

    let valid_ptrs = build_valid_pointer_set();
    assert!(
        valid_ptrs.contains(&buffer),
        "large old Buffer must be in the valid pointer set"
    );
    assert!(
        valid_ptrs.contains(&typed_array),
        "large old TypedArray must be in the valid pointer set"
    );

    let buffer_data = buffer + crate::codegen_abi::BYTES_STORE;
    let typed_array_data = typed_array + crate::codegen_abi::BYTES_STORE;
    let mut probes = [buffer_data, typed_array_data];
    probes.sort_unstable();
    let mut enclosing = [0usize; 2];
    super::super::mark::enclosing_arena_objects(&probes, &mut enclosing);
    for (probe, start) in probes.iter().zip(enclosing) {
        let expected = if *probe == buffer_data {
            buffer
        } else {
            typed_array
        };
        assert_eq!(start, expected, "interior word {probe:#x}");
    }

    clear_marks();
    remembered_set_clear();
}

#[test]
fn test_remembered_scan_visits_the_recorded_old_slot() {
    let _isolation = copying_nursery_isolation_lock();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();

    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = unsafe { alloc_old_test_object(1) };
    unsafe {
        *fields = POINTER_TAG | young as u64;
    }
    js_write_barrier_slot(
        POINTER_TAG | old_obj as u64,
        fields as u64,
        POINTER_TAG | young as u64,
    );
    crate::arena::old_pages_begin_gc_cycle();

    let valid_ptrs = build_valid_pointer_set();
    let stats = mark_remembered_set_roots(&valid_ptrs);

    assert!(
        stats.dirty_slots_scanned >= 1,
        "remembered scan should visit at least the written old slot"
    );

    clear_marks();
    remembered_set_clear();
}

#[test]
fn test_old_page_defrag_trace_json_distinguishes_moved_from_reclaimable() {
    let mut trace = GcCycleTrace::new(
        GcCollectionKind::Minor,
        GcTriggerSnapshot {
            kind: GcTriggerKind::Direct,
            steps_before: Some(GcStepSnapshot::current()),
        },
    )
    .expect("test requested GC trace capture");
    trace.evacuation_policy.snapshot.old_page_candidate_pages = 2;
    trace.evacuation_policy.snapshot.old_page_selected_pages = 1;
    trace
        .evacuation_policy
        .snapshot
        .old_page_selected_live_bytes = 64;
    trace.evacuation_policy.snapshot.old_page_reclaimable_bytes = 192;
    trace.evacuation.old_page_moved_objects = 1;
    trace.evacuation.old_page_moved_bytes = 64;
    trace.evacuation.released_original_objects = 1;
    trace.evacuation.released_original_bytes = 64;
    trace.old_pages.pooled_bytes = 48;
    trace.sweep.dead_bytes = 192;
    trace.sweep.freed_bytes = 192;
    trace.sweep.reusable_bytes = 128;
    trace.sweep.returned_bytes = 32;
    trace.sweep.removed_blocks = 2;
    trace.sweep.removed_bytes = 96;
    trace.sweep.pooled_blocks = 1;
    trace.sweep.pooled_bytes = 64;
    trace.sweep.pool_drained_blocks = 1;
    trace.sweep.pool_drained_bytes = 16;
    trace.sweep.deallocated_blocks = 1;
    trace.sweep.deallocated_bytes = 32;

    let event = trace.into_json(GcStepSnapshot::current());

    assert_eq!(
        event["evacuation_policy"]["old_page_reclaimable_bytes"].as_u64(),
        Some(192)
    );
    assert_eq!(
        event["evacuation_policy"]["old_page_selected_live_bytes"].as_u64(),
        Some(64)
    );
    assert_eq!(
        event["evacuation"]["old_page_moved_bytes"].as_u64(),
        Some(64)
    );
    assert_eq!(
        event["evacuation"]["released_original_bytes"].as_u64(),
        Some(64)
    );
    assert_eq!(
        event["evacuation"]["released_original_reusable_bytes"].as_u64(),
        Some(0)
    );
    assert_eq!(
        event["evacuation"]["released_original_returned_bytes"].as_u64(),
        Some(0)
    );
    assert_eq!(event["old_pages"]["pooled_bytes"].as_u64(), Some(48));
    assert_eq!(event["sweep"]["dead_bytes"].as_u64(), Some(192));
    assert_eq!(event["sweep"]["freed_bytes"].as_u64(), Some(192));
    assert_eq!(event["sweep"]["reusable_bytes"].as_u64(), Some(128));
    assert_eq!(event["sweep"]["returned_bytes"].as_u64(), Some(32));
    assert_eq!(event["sweep"]["removed_blocks"].as_u64(), Some(2));
    assert_eq!(event["sweep"]["removed_bytes"].as_u64(), Some(96));
    assert_eq!(event["sweep"]["pooled_blocks"].as_u64(), Some(1));
    assert_eq!(event["sweep"]["pooled_bytes"].as_u64(), Some(64));
    assert_eq!(event["sweep"]["pool_drained_blocks"].as_u64(), Some(1));
    assert_eq!(event["sweep"]["pool_drained_bytes"].as_u64(), Some(16));
    assert_eq!(event["sweep"]["deallocated_blocks"].as_u64(), Some(1));
    assert_eq!(event["sweep"]["deallocated_bytes"].as_u64(), Some(32));
}

/// #6181 (2026-07-09 GC audit): a minor collection must NOT run the
/// whole-heap old→young remembered-set rebuild. A minor's old→young RS is
/// maintained by the write barriers plus this cycle's `evacuation_sticky`
/// and reclaim's `restore_surviving_dirty_coverage`, so the from-scratch
/// O(all-objects) walk is skipped. Full cycles fold the rebuild into marking
/// too; their separate rebuild object-visit counter stays zero.
#[test]
fn test_minor_skips_whole_heap_old_to_young_rebuild() {
    let _isolation = copying_nursery_isolation_lock();
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();
    crate::arena::old_pages_begin_gc_cycle();

    // A substantial old-gen live set (pinned so it survives and is not
    // finalized). If a minor walked the old gen for the RS rebuild, the
    // object-visit counter would scale with this set.
    const OLD_OBJECTS: usize = 64;
    let mut old_headers = Vec::with_capacity(OLD_OBJECTS);
    for _ in 0..OLD_OBJECTS {
        let (obj, _fields) = unsafe { alloc_old_test_object(2) };
        let header = unsafe { header_from_user_ptr(obj as *const u8) };
        unsafe {
            crate::gc::pin_object(header);
        }
        old_headers.push(header);
    }
    // A little nursery churn so the minor has real young work.
    for _ in 0..8 {
        let _ = unsafe { alloc_nursery_test_object(1) };
    }

    let minor_trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_eq!(
        minor_trace.old_to_young_rebuild_objects_scanned, 0,
        "a minor must not run the whole-heap old→young RS rebuild"
    );
    let minor_event = minor_trace.into_json(GcStepSnapshot::current());
    assert_eq!(
        minor_event["remembered_set"]["rebuild_objects_scanned"].as_u64(),
        Some(0),
        "minor RS rebuild object-visit count must be 0 in the trace JSON"
    );

    // A full traces every pinned old parent, but now folds remembered entries
    // into that mark visit instead of running a second whole-heap walk.
    let (young, _young_fields) = unsafe { alloc_nursery_test_object(1) };
    let young_header = unsafe { header_from_user_ptr(young as *const u8) };
    unsafe {
        crate::gc::pin_object(young_header);
    }
    let full_outcome = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    let full_trace = full_outcome.trace.expect("full GC trace requested");
    assert_eq!(full_trace.old_to_young_rebuild_objects_scanned, 0);
    unsafe {
        crate::gc::unpin_object(young_header);
    }

    for header in old_headers {
        unsafe {
            crate::gc::unpin_object(header);
        }
    }
    clear_marks();
    remembered_set_clear();
}

/// #6181: an old→young edge recorded before a minor must survive the minor
/// (young child kept via the remembered set) across repeated minors, even
/// though the minor no longer rebuilds the RS from a whole-heap walk. The
/// edge is carried entirely by the write barrier → reclaim's
/// `restore_surviving_dirty_coverage`. This is the under-remembering
/// (use-after-free) guard for Fix 2: if any minor dropped the edge, the
/// child would be swept and the RS root mark below would not reach it.
///
/// The loop tracks the child through the parent's SLOT, never through the
/// pre-collection Rust local. With the conservative native-stack scan off —
/// precise roots only, which is what production runs — the copying minor is
/// eligible and RELOCATES the child on every cycle, rewriting the parent's
/// slot. A test that re-read the raw local would be reading a stale address,
/// which is the exact defect class this suite exists to catch.
#[test]
fn test_minor_preserves_old_to_young_edge_across_minors() {
    let _isolation = copying_nursery_isolation_lock();
    let _tenuring =
        crate::gc::tenuring::set_survivals_for_test(crate::gc::tenuring::GC_TENURING_SURVIVALS_MAX);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _barrier_guard = GeneratedWriteBarrierTestGuard::active();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();
    crate::arena::old_pages_begin_gc_cycle();

    // Pinned old parent (stable address, always kept) holding a young child
    // reachable ONLY through the parent's field.
    let (parent, fields) = unsafe { alloc_old_test_object(1) };
    let parent_user = parent as usize;
    let parent_header = unsafe { header_from_user_ptr(parent as *const u8) };
    unsafe {
        crate::gc::pin_object(parent_header);
    }
    // Unrelated large old-gen set with no young children (makes the old gen
    // big enough that a whole-heap rebuild would be visibly costly).
    let mut other_old = Vec::new();
    for _ in 0..48 {
        let (obj, _f) = unsafe { alloc_old_test_object(1) };
        let h = unsafe { header_from_user_ptr(obj as *const u8) };
        unsafe {
            crate::gc::pin_object(h);
        }
        other_old.push(h);
    }

    // Re-derived from the parent's slot after every minor (see the loop), so
    // both are `mut`: a relocating minor moves the child.
    let mut child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    // #7277: no initializer — the loop below re-derives this from the parent's
    // slot after every minor (a relocating minor moves the child), so the
    // initial value was never read.
    let mut child_header;
    assert!(crate::arena::pointer_in_nursery(child));
    unsafe {
        *fields = ptr_bits(child);
        layout_note_slot(parent_user, 0, ptr_bits(child));
    }
    js_write_barrier_slot(ptr_bits(parent_user), fields as u64, ptr_bits(child));
    assert!(
        crate::pheap::remset_len() > 0,
        "barrier must record the old→young edge"
    );

    // Cycles that actually exercised the old→young RS edge. Asserted non-zero
    // below so the loop cannot go vacuous if the child is tenured early.
    let mut rs_covered_cycles = 0;

    for cycle in 0..4 {
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_eq!(
            trace.old_to_young_rebuild_objects_scanned, 0,
            "cycle {cycle}: minor must skip the whole-heap RS rebuild"
        );

        // Follow the edge through the parent's SLOT — the authoritative root —
        // rather than through the pre-collection local. A relocating minor
        // moves the child and rewrites this slot; that rewrite is the property
        // under test, not a nuisance.
        let slot = unsafe { *fields };
        let slot_child = (slot & POINTER_MASK) as usize;
        assert_eq!(
            slot,
            ptr_bits(slot_child),
            "cycle {cycle}: the parent's slot must still hold a tagged pointer"
        );
        if trace.copying_nursery.copied_objects == 0 && trace.copying_nursery.promoted_objects == 0
        {
            assert_eq!(
                slot_child, child,
                "cycle {cycle}: a minor that moved nothing must leave the parent's slot intact"
            );
        }
        child = slot_child;
        child_header = unsafe { header_from_user_ptr(child as *const u8) };

        if !crate::arena::pointer_in_nursery(child) {
            // The child aged out: a relocating minor TENURED it into the old
            // gen. The edge is now old→old, so the remembered set correctly
            // retires it and RS coverage no longer applies. The
            // under-remembering property still has to hold, and here it means
            // the child is live old-gen memory rather than swept.
            assert!(
                crate::arena::pointer_in_old_gen(child),
                "cycle {cycle}: a child that left the nursery must be in the old gen, \
                 not swept out from under the parent's slot"
            );
            break;
        }

        // The child (reachable only via the old parent) must still be covered
        // by the remembered set: RS root marking reaches and marks it.
        assert!(
            crate::pheap::remset_len() > 0,
            "cycle {cycle}: old→young edge must survive the minor"
        );
        clear_marks();
        let valid_ptrs = build_valid_pointer_set();
        let stats = mark_remembered_set_roots(&valid_ptrs);
        assert!(
            stats.newly_marked > 0,
            "cycle {cycle}: RS root marking must reach the child"
        );
        unsafe {
            assert_ne!(
                u8::from(crate::gc::mark_state::is_marked(child_header)),
                0,
                "cycle {cycle}: young child must be markable via the surviving RS edge"
            );
            // Clear the child's mark so the next minor re-derives its coverage
            // from the remembered set alone (not a stale mark).
            crate::gc::mark_state::clear_marked(child_header);
        }
        rs_covered_cycles += 1;
    }

    assert!(
        rs_covered_cycles >= 2,
        "the loop must actually exercise the old→young edge across repeated \
         minors; only {rs_covered_cycles} cycle(s) did"
    );

    unsafe {
        crate::gc::unpin_object(parent_header);
        for h in other_old {
            crate::gc::unpin_object(h);
        }
    }
    clear_marks();
    remembered_set_clear();
}

/// #6892 — a MINOR sweep must not finalize an unmarked OLD-generation object.
///
/// Minor traces never mark the old generation (old-gen parents are black
/// leaves, reached only through dirty remembered-set pages), so "unmarked" in
/// a minor means "unvisited", not "dead". Treating such an object as garbage
/// ran `finalize_dead_arena_payload` on a live object, whose
/// `layout_clear_for_ptr` wiped its GC slot-layout mask. The next
/// `layout_note_slot` then rebuilt the mask from a single slot, so the
/// following trace stopped visiting the object's other pointer slots and swept
/// children that were still referenced.
#[test]
fn test_minor_sweep_keeps_unmarked_old_array_kind() {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
    let _isolation = copying_nursery_isolation_lock();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();
    crate::arena::old_pages_begin_gc_cycle();

    // A live old-gen array must retain its mixed kind across a minor
    // sweep that leaves old objects unmarked.
    let (old_array, slots) = unsafe { alloc_old_test_array(8) };
    let old_obj = old_array as usize;
    let child = crate::arena::arena_alloc_gc_old(16, 8, GC_TYPE_STRING) as usize;
    unsafe {
        *slots = string_bits(child);
    }
    layout_note_slot(old_obj, 0, string_bits(child));
    assert_eq!(
        test_heap_child_slot_count(old_obj as *mut u8),
        8,
        "precondition: the mixed old object scans its live prefix"
    );

    // A minor sweep. `old_obj` is deliberately left UNMARKED — that is exactly
    // the state a minor trace leaves every old-gen object in.
    let mut sweep = IncrementalSweepState::new(true, false, None, false, true);
    let _ = sweep.finish_unbounded();

    assert_eq!(
        test_heap_child_slot_count(old_obj as *mut u8),
        8,
        "#6892: minor sweep must preserve the kind of a live old-gen object"
    );

    clear_marks();
    remembered_set_clear();
}

/// Converse of `test_minor_sweep_keeps_unmarked_old_array_kind`: a FULL
/// trace does visit every live parent, so unmarked really does mean dead there
/// and old-gen reclamation must still happen. Guards the #6892 fix against
/// being widened into "never reclaim the old generation".
#[test]
fn test_full_sweep_still_finalizes_unmarked_old_object() {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
    let _isolation = copying_nursery_isolation_lock();
    reset_remembered_set();
    clear_marks();
    clear_mark_seeds();
    crate::arena::old_pages_begin_gc_cycle();

    let (old_array, slots) = unsafe { alloc_old_test_array(8) };
    let old_obj = old_array as usize;
    let child = crate::arena::arena_alloc_gc_old(16, 8, GC_TYPE_STRING) as usize;
    unsafe {
        *slots = string_bits(child);
    }
    layout_note_slot(old_obj, 0, string_bits(child));
    assert_eq!(test_heap_child_slot_count(old_obj as *mut u8), 8);

    // Full trace (`minor_sweep = false`): unmarked is provably dead.
    let mut sweep = IncrementalSweepState::new(false, true, None, false, false);
    let _ = sweep.finish_unbounded();

    assert_eq!(
        unsafe { (*header_from_user_ptr(old_obj as *const u8)).obj_type },
        0,
        "a full sweep must still finalize genuinely dead old-gen objects"
    );

    clear_marks();
    remembered_set_clear();
}

// ---------------------------------------------------------------------------
// #7437: old-generation hole free list.
// ---------------------------------------------------------------------------
