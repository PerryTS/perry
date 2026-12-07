//! Full marking rebuilds remembered entries through the same descriptor visit.
//!
//! Unbarriered old→young and old→malloc edges have no dirty-snapshot repair to
//! rescue them: only the fold can recover their coverage. Dropping one entry
//! while still marking its child must fail the same coverage assertion.

use super::super::*;
use super::support::*;
use crate::gc::mark::remembered_mark_sabotage;

fn run_isolated(test: fn()) {
    std::thread::spawn(move || {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _barriers = GeneratedWriteBarrierTestGuard::active();
        reset_global_roots();
        reset_remembered_set();
        let _roots = ShadowAndGlobalRootResetGuard;
        test();
    })
    .join()
    .expect("full-mark-remembered test thread must not panic");
}

fn synchronous_full() -> GcCycleTrace {
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::OldGenBytes,
        steps_before: Some(GcStepSnapshot::current()),
    })
    .trace
    .expect("full GC trace requested")
}

/// A rooted old parent with one field. The root cell is leaked so its address
/// stays valid for the thread's lifetime.
fn rooted_old_parent() -> (usize, *mut u64) {
    let (parent, fields) = unsafe { alloc_old_test_object(1) };
    let root: &'static mut u64 = Box::leak(Box::new(ptr_bits(parent as usize)));
    js_gc_register_global_root(root as *mut u64 as i64);
    (parent as usize, fields)
}

/// The old→young edge verifier checks a parent only while it is marked or
/// pinned (or already remembered); after a completed full no mark is left, so
/// check the known-live parent explicitly.
fn verify_live_parent(parent: usize) -> OldYoungEdgeVerifyStats {
    let header = unsafe { header_from_user_ptr(parent as *const u8) };
    unsafe {
        crate::gc::mark_state::set_marked(header);
    }
    let stats = verify_old_to_young_edges_collect();
    unsafe {
        crate::gc::mark_state::clear_marked(header);
    }
    stats
}

/// Store `child_bits` into the parent's field WITHOUT a write barrier.
fn raw_store(parent: usize, fields: *mut u64, child_bits: u64) {
    unsafe {
        *fields = child_bits;
        layout_note_slot(parent, 0, child_bits);
    }
}

#[test]
fn a_full_with_no_live_young_object_leaves_no_remembered_entries() {
    run_isolated(|| {
        let (parent, fields) = rooted_old_parent();
        let (old_child, _) = unsafe { alloc_old_test_object(0) };
        raw_store(parent, fields, ptr_bits(old_child as usize));
        // Young garbage: the young generation is in use but nothing in it lives.
        for _ in 0..512 {
            let _ = unsafe { alloc_nursery_test_object(2) };
        }

        let trace = synchronous_full();

        assert_eq!(trace.old_to_young_rebuild_objects_scanned, 0);
        assert_eq!(
            remembered_set_size(),
            0,
            "the fold leaves an empty set when every child is old"
        );
        let verify = verify_live_parent(parent);
        assert_eq!(verify.missing_edges, 0, "{verify:?}");

        // The mutator's next old→young store is still remembered and survives
        // a copying minor.
        let child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
        assert!(crate::arena::pointer_in_nursery(child));
        raw_store(parent, fields, ptr_bits(child));
        js_write_barrier_slot(ptr_bits(parent), fields as u64, ptr_bits(child));
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        let slot_child = (unsafe { *fields } & POINTER_MASK) as usize;
        assert_eq!(
            unsafe { (*header_from_user_ptr(slot_child as *const u8)).obj_type },
            GC_TYPE_OBJECT,
            "the barrier-recorded young child must survive the minor"
        );
    });
}

/// The young child is reachable only through an old parent, stored without a
/// barrier: the mark fold is the only thing that can remember it.
fn plant_unbarriered_young_edge() -> (usize, *mut u64, usize) {
    let (parent, fields) = rooted_old_parent();
    let child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    assert!(crate::arena::pointer_in_nursery(child));
    raw_store(parent, fields, ptr_bits(child));
    assert_eq!(
        remembered_set_size(),
        0,
        "premise: no barrier recorded the edge"
    );
    (parent, fields, child)
}

#[test]
fn a_full_mark_remembers_an_unbarriered_young_edge() {
    run_isolated(|| {
        let (parent, fields, child) = plant_unbarriered_young_edge();

        let trace = synchronous_full();

        assert_eq!(trace.old_to_young_rebuild_objects_scanned, 0);
        let verify = verify_live_parent(parent);
        assert!(verify.checked_old_to_young_edges > 0, "premise: {verify:?}");
        assert_eq!(
            verify.missing_edges, 0,
            "the mark pass must remember the edge"
        );
        assert_eq!(unsafe { *fields } & POINTER_MASK, child as u64);
    });
}

#[test]
fn dropping_one_folded_entry_fails_young_edge_coverage() {
    run_isolated(|| {
        let (parent, _, _) = plant_unbarriered_young_edge();
        {
            let _sabotage = remembered_mark_sabotage::Guard::arm();
            let _ = synchronous_full();
        }
        let verify = verify_live_parent(parent);
        assert!(verify.checked_old_to_young_edges > 0, "premise: {verify:?}");
        let red =
            crate::test_support::child_unwind(|| assert_eq!(verify.missing_edges, 0, "{verify:?}"));
        assert!(
            red.is_err(),
            "dropping one folded entry must turn coverage red"
        );
    });
}

/// A malloc-registry child of an old parent, stored without a barrier and
/// with an empty young generation: the fold must keep malloc edges too.
fn plant_unbarriered_malloc_edge() -> usize {
    activate_malloc_registry_for_tests();
    let (parent, fields) = rooted_old_parent();
    let symbol = alloc_tracked_test_symbol() as usize;
    assert!(malloc_user_ptr_tracked(symbol as *mut u8));
    raw_store(parent, fields, ptr_bits(symbol));
    assert_eq!(
        remembered_set_size(),
        0,
        "premise: no barrier recorded the edge"
    );
    parent
}

#[test]
fn a_full_mark_remembers_an_unbarriered_malloc_edge() {
    run_isolated(|| {
        let parent = plant_unbarriered_malloc_edge();

        let _ = synchronous_full();

        let verify = verify_live_parent(parent);
        assert!(verify.checked_old_to_young_edges > 0, "premise: {verify:?}");
        assert_eq!(
            verify.missing_edges, 0,
            "the mark pass must remember the malloc edge"
        );
    });
}

#[test]
fn dropping_one_folded_entry_fails_malloc_edge_coverage() {
    run_isolated(|| {
        let parent = plant_unbarriered_malloc_edge();
        {
            let _sabotage = remembered_mark_sabotage::Guard::arm();
            let _ = synchronous_full();
        }
        let verify = verify_live_parent(parent);
        assert!(verify.checked_old_to_young_edges > 0, "premise: {verify:?}");
        let red =
            crate::test_support::child_unwind(|| assert_eq!(verify.missing_edges, 0, "{verify:?}"));
        assert!(
            red.is_err(),
            "dropping one folded entry must turn coverage red"
        );
    });
}

/// The production cursor and the former whole-heap cursor must retain the
/// same edges. The large young population makes avoiding its walk observable;
/// both an old arena owner and a malloc owner must contribute real entries.
fn old_only_rebuild_matches_whole_heap(require_marked: bool) {
    let (parent, fields) = rooted_old_parent();
    let child = young_leaf();
    raw_store(parent, fields, string_bits(child));
    activate_malloc_registry_for_tests();
    let shape = unsafe { (*(parent as *const crate::object::ObjectHeader)).shape_word() };
    let header_size = std::mem::size_of::<crate::object::ObjectHeader>();
    let malloc_parent = gc_malloc(header_size + 16, GC_TYPE_OBJECT);
    unsafe {
        let object = malloc_parent.cast::<crate::object::ObjectHeader>();
        (*object).class_id = 0;
        crate::object::shapes::store_kind::premark_plain_ordinary(object);
        (*object).parent_class_id = shape;
        (*object).meta = std::ptr::null_mut();
        let slots = malloc_parent.add(header_size).cast::<u64>();
        *slots = string_bits(child);
        *slots.add(1) = crate::value::TAG_UNDEFINED;
        layout_note_slot(malloc_parent as usize, 0, string_bits(child));
        if require_marked {
            crate::gc::mark_state::set_marked(header_from_user_ptr(parent as *const u8) as *mut GcHeader);
            crate::gc::mark_state::set_marked(header_from_user_ptr(malloc_parent) as *mut GcHeader);
        }
    }
    assert!(malloc_user_ptr_tracked(malloc_parent));
    for _ in 0..40_000 {
        std::hint::black_box(young_leaf());
    }
    let mut fast = OldToYoungRememberedRebuildState::new(require_marked);
    while !fast.step(1) {}
    let fast_scanned = fast.objects_scanned();
    let mut fast = fast.finish();
    let mut reference = OldToYoungRememberedRebuildState::whole_heap_for_test(require_marked);
    while !reference.step(1) {}
    let reference_scanned = reference.objects_scanned();
    let mut reference = reference.finish();
    assert!(
        reference_scanned >= fast_scanned + 40_000,
        "the old-only walk must really omit young objects: {fast_scanned} vs {reference_scanned}"
    );
    assert!(
        fast.old_slots != 0,
        "the old arena edge must be exercised"
    );
    assert!(
        !fast.external_pages.is_empty(),
        "the malloc-owned edge must be exercised"
    );
    fast.external_pages.sort_unstable();
    fast.external_pages.dedup();
    reference.external_pages.sort_unstable();
    reference.external_pages.dedup();
    assert_eq!(fast.old_slots, reference.old_slots);
    assert_eq!(fast.external_pages, reference.external_pages);
}

#[test]
fn old_only_remembered_rebuild_preserves_marked_arena_and_malloc_edges() {
    run_isolated(|| old_only_rebuild_matches_whole_heap(true));
}

#[test]
fn old_only_remembered_rebuild_preserves_unfiltered_arena_and_malloc_edges() {
    run_isolated(|| old_only_rebuild_matches_whole_heap(false));
}

/// The first remembered-set read can occur AFTER the copying minor retags
/// Eden old but BEFORE it transfers those blocks into OLD_ARENA. A cursor
/// that only snapshots OLD_ARENA would silently lose this old-to-malloc edge.
#[test]
fn remembered_rebuild_keeps_parents_during_in_place_promotion() {
    run_isolated(|| {
        let (parent, fields) = unsafe { alloc_nursery_test_object(1) };
        let child = gc_malloc(16, GC_TYPE_STRING);
        assert!(malloc_user_ptr_tracked(child));
        raw_store(parent as usize, fields, string_bits(child as usize));
        let promotion = crate::arena::retag_young_for_in_place_promotion(false);
        assert!(matches!(
            crate::arena::classify_heap_space(parent as usize),
            crate::arena::HeapSpace::PromotedYoung
        ));
        let fast = OldToYoungRememberedRebuildState::new(false).finish_unbounded();
        let reference =
            OldToYoungRememberedRebuildState::whole_heap_for_test(false).finish_unbounded();
        assert!(
            reference.old_slots != 0,
            "the promotion-window edge must be live"
        );
        assert_eq!(fast.old_slots, reference.old_slots);
        assert_eq!(fast.external_pages, reference.external_pages);
        let finished = crate::arena::finish_in_place_promotion(
            promotion,
            crate::arena::PromotionLiveness::AssumeAllLive,
        );
        assert!(finished.objects > 0);
    });
}

fn step_to(state: &mut GcCycleState, target: GcCyclePhase) {
    for _ in 0..100_000 {
        if state.phase() == target {
            return;
        }
        state.step(GcWorkBudget::bounded(1));
    }
    panic!("full mark did not reach {target:?}");
}

#[test]
fn an_old_edge_is_already_buffered_when_full_mark_propagation_finishes() {
    run_isolated(|| {
        let (_parent, fields, _child) = plant_unbarriered_young_edge();
        let mut state =
            GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
        step_to(&mut state, GcCyclePhase::BlockPersistence);
        let sticky = state.full_mark_remembered_for_tests().unwrap();
        assert!(
            crate::arena::remembered_slot_is_set(fields as usize),
            "the mark pass must buffer the old edge before finalization starts"
        );
        step_to(&mut state, GcCyclePhase::Complete);
    });
}

/// GCCONC slice 3: an old parent born while the cycle marks is live by its
/// birth bit and never traced, so the full's mark fold never visits it. Its
/// young edge is owed by the store barrier, as for every old parent (all
/// stores are barriered; a birth's initializing stores by the birth replay),
/// and the full keeps a live object's bits: only a dead object's bits are
/// cleared, and the birth bit makes this one live. A minor after the full
/// must find the edge and keep the child. Returns whether the child moved
/// with its marker (survived the copying minor).
fn cycle_born_old_parent_keeps_its_young_child(sabotaged: bool) -> bool {
    const MARKER: u64 = 0x4045_0000_0000_0000; // 42.0
    let mut state =
        GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
    state.set_progress_kind(GcProgressKind::NormalIncremental);
    state.step(GcWorkBudget::bounded(1));
    // The snapshot (pointer set + root scan) is the first step's one pause.
    assert_eq!(state.phase(), GcCyclePhase::MarkPropagation);

    let (parent, fields) = rooted_old_parent();
    assert!(
        unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(parent as *const u8)) },
        "premise: an old birth during the cycle is live by its birth bit"
    );
    let child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    assert!(crate::arena::pointer_in_nursery(child));
    unsafe { *((child + 16) as *mut u64) = MARKER };
    {
        let _off = sabotaged.then(|| {
            crate::arena::sabotage::Guard::arm(crate::arena::sabotage::BARRIER)
        });
        raw_store(parent, fields, ptr_bits(child));
        js_write_barrier_slot(ptr_bits(parent), fields as u64, ptr_bits(child));
    }
    step_to(&mut state, GcCyclePhase::Complete);
    // The sabotaged twin loses the edge; the minor's own verifier would stop
    // it first, so the check here is the child's fate.
    let _verify_off = sabotaged.then(super::super::verify::PostCollectionVerifyOff::new);
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    let slot_child = (unsafe { *fields } & POINTER_MASK) as usize;
    slot_child != child
        && unsafe { *((slot_child + 16) as *const u64) } == MARKER
}

#[test]
fn a_cycle_born_old_parent_keeps_its_young_child_through_the_next_minor() {
    run_isolated(|| {
        assert!(
            cycle_born_old_parent_keeps_its_young_child(false),
            "the young child of an old parent born during the cycle was dropped by the minor after the full"
        );
    });
}

#[test]
fn sabotaged_barrier_record_loses_the_cycle_born_parent_young_child() {
    run_isolated(|| {
        assert!(
            !cycle_born_old_parent_keeps_its_young_child(true),
            "sabotage: with the barrier's remembered record off the minor must lose the child"
        );
    });
}

#[test]
fn a_later_store_into_a_traced_old_parent_keeps_dirty_snapshot_coverage() {
    run_isolated(|| {
        let (parent, fields) = rooted_old_parent();
        let (old_child, _) = unsafe { alloc_old_test_object(0) };
        raw_store(parent, fields, ptr_bits(old_child as usize));
        let mut state =
            GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        step_to(&mut state, GcCyclePhase::BlockPersistence);
        let page = crate::arena::generation_page_for_addr(fields as usize);
        assert!(
            !crate::arena::remembered_slot_is_set(fields as usize),
            "premise: the mark visit recorded no young edge on this page"
        );
        let child = young_leaf();
        raw_store(parent, fields, string_bits(child));
        js_write_barrier_slot(ptr_bits(parent), fields as u64, string_bits(child));
        step_to(&mut state, GcCyclePhase::Complete);
        let verify = verify_live_parent(parent);
        assert!(verify.checked_old_to_young_edges > 0, "premise: {verify:?}");
        assert_eq!(
            verify.missing_edges, 0,
            "late store lost coverage: {verify:?}"
        );
        assert_eq!(unsafe { *fields }, string_bits(child));
    });
}

#[test]
fn folded_full_mark_matches_the_reference_for_arena_and_malloc_parents() {
    run_isolated(|| {
        activate_malloc_registry_for_tests();
        let (parent, fields) = rooted_old_parent();
        let child = young_leaf();
        raw_store(parent, fields, string_bits(child));
        let shape = unsafe { (*(parent as *const crate::object::ObjectHeader)).shape_word() };
        let size = std::mem::size_of::<crate::object::ObjectHeader>();
        let malloc_parent = gc_malloc(size + 16, GC_TYPE_OBJECT);
        unsafe {
            let object = malloc_parent.cast::<crate::object::ObjectHeader>();
            (*object).class_id = 0;
            crate::object::shapes::store_kind::premark_plain_ordinary(object);
            (*object).parent_class_id = shape;
            (*object).meta = std::ptr::null_mut();
            let slots = malloc_parent.add(size).cast::<u64>();
            *slots = string_bits(child);
            *slots.add(1) = crate::value::TAG_UNDEFINED;
            layout_note_slot(malloc_parent as usize, 0, string_bits(child));
            crate::gc::mark_state::set_marked(header_from_user_ptr(parent as *const u8) as *mut GcHeader);
            crate::gc::mark_state::set_marked(header_from_user_ptr(malloc_parent) as *mut GcHeader);
        }
        let valid = build_valid_pointer_set();
        let mut worklist = vec![
            unsafe { header_from_user_ptr(parent as *const u8) },
            unsafe { header_from_user_ptr(malloc_parent) },
        ];
        let mut cursor = 0;
        let mut folded = StickyRememberedSet::default();
        while !drain_trace_worklist_step_remembering::<{ cfg!(test) }>(
            &mut worklist,
            &mut cursor,
            &valid,
            false,
            1,
            Some(&mut folded),
        ) {}
        let mut reference = OldToYoungRememberedRebuildState::new(true).finish_unbounded();
        folded.external_pages.sort_unstable();
        folded.external_pages.dedup();
        reference.external_pages.sort_unstable();
        reference.external_pages.dedup();
        assert!(
            folded.old_slots != 0,
            "old arena edge must be exercised"
        );
        assert!(
            !folded.external_pages.is_empty(),
            "malloc owner must be exercised"
        );
        assert_eq!(folded.old_slots, reference.old_slots);
        assert_eq!(folded.external_pages, reference.external_pages);
        clear_marks();
        clear_mark_seeds();
    });
}

#[test]
fn the_fold_neither_marks_nor_remembers_an_old_weak_holders_target() {
    run_isolated(|| {
        let (parent, fields) = rooted_old_parent();
        let child = unsafe { alloc_nursery_test_object(0).0 as usize };
        raw_store(parent, fields, ptr_bits(child));
        let header = unsafe { header_from_user_ptr(parent as *const u8) };
        unsafe {
            (*(parent as *mut crate::object::ObjectHeader)).class_id =
                crate::weakref::CLASS_ID_WEAKREF;
            crate::gc::mark_state::set_marked(header);
            assert!(crate::weakref::is_weak_holder_header(header));
            assert!(crate::weakref::is_weak_target_trace_slot(header, fields));
        }
        let valid = build_valid_pointer_set();
        let mut worklist = vec![header];
        let mut cursor = 0;
        let mut sticky = StickyRememberedSet::default();
        while !drain_trace_worklist_step_remembering::<{ cfg!(test) }>(
            &mut worklist,
            &mut cursor,
            &valid,
            false,
            1,
            Some(&mut sticky),
        ) {}
        assert!(sticky.old_slots == 0);
        assert!(sticky.external_pages.is_empty());
        assert_eq!(
            unsafe { crate::gc::mark_state::flags(header_from_user_ptr(child as *const u8)) } & GC_FLAG_MARKED,
            0
        );
        clear_marks();
        clear_mark_seeds();
    });
}
