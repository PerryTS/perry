//! Full marking rebuilds remembered entries through the same descriptor visit.
//!
//! Unbarriered old→young and old→malloc edges have no dirty-snapshot repair to
//! rescue them: only the fold can recover their coverage. Dropping one entry
//! while still marking its child must fail the same coverage assertion.

use super::super::*;
use super::support::*;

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

/// A rooted old parent with one field. The root cell is leaked so its address
/// stays valid for the thread's lifetime.
fn rooted_old_parent() -> (usize, *mut u64) {
    let (parent, fields) = unsafe { alloc_old_test_object(1) };
    let root: &'static mut u64 = Box::leak(Box::new(ptr_bits(parent as usize)));
    js_gc_register_global_root(root as *mut u64 as i64);
    (parent as usize, fields)
}

/// Store `child_bits` into the parent's field WITHOUT a write barrier.
fn raw_store(parent: usize, fields: *mut u64, child_bits: u64) {
    unsafe {
        *fields = child_bits;
        layout_note_slot(parent, 0, child_bits);
    }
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
    let mut state = GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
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
        let _off =
            sabotaged.then(|| crate::arena::sabotage::Guard::arm(crate::arena::sabotage::BARRIER));
        raw_store(parent, fields, ptr_bits(child));
        js_write_barrier_slot(ptr_bits(parent), fields as u64, ptr_bits(child));
    }
    step_to(&mut state, GcCyclePhase::Complete);
    eprintln!(
        "premise-note: child after the full: {:?}, parent remembered: {}",
        cell_generation(child),
        parent_remembered(parent)
    );
    // The sabotaged twin loses the edge; the minor's own verifier would stop
    // it first, so the check here is the child's fate.
    let _verify_off = sabotaged.then(super::super::verify::PostCollectionVerifyOff::new);
    {
        let _no_stack = ConservativeScanDisabledGuard::new();
        let _ = collect_minor_trace(GcTriggerKind::Direct);
    }
    let slot_child = (unsafe { *fields } & POINTER_MASK) as usize;
    slot_child == child
        && crate::gc::collection_reached(child)
        && unsafe { *((child + 16) as *const u64) } == MARKER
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
fn a_later_store_into_a_traced_old_parent_keeps_dirty_snapshot_coverage() {
    run_isolated(|| {
        let (parent, fields) = rooted_old_parent();
        let (old_child, _) = unsafe { alloc_old_test_object(0) };
        raw_store(parent, fields, ptr_bits(old_child as usize));
        let mut state =
            GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        step_to(&mut state, GcCyclePhase::BlockPersistence);
        assert!(
            unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(parent as *const u8)) },
            "premise: the parent is already traced"
        );

        let child = young_leaf();
        raw_store(parent, fields, string_bits(child));
        js_write_barrier_slot(ptr_bits(parent), fields as u64, string_bits(child));
        step_to(&mut state, GcCyclePhase::Complete);
        assert_eq!(
            cell_generation(child),
            Some(crate::pheap::Gen::Old),
            "the full keeps the late child and makes it old, so no listing is owed"
        );
        assert_eq!(unsafe { *fields }, string_bits(child));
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
        let valid = ValidPointerSet::new();
        let mut worklist = TraceList::new();
        worklist.push(header);
        let mut sticky = StickyRememberedSet::default();
        while !worklist.is_empty() {
            drain_trace_worklist_step_remembering::<{ cfg!(test) }>(
                &mut worklist,
                &valid,
                false,
                1,
                Some(&mut sticky),
            );
        }
        assert!(sticky.old_slots == 0);
        assert!(sticky.external_pages.is_empty());
        assert_eq!(
            unsafe { crate::gc::mark_state::flags(header_from_user_ptr(child as *const u8)) }
                & GC_FLAG_MARKED,
            0
        );
        clear_marks();
        clear_mark_seeds();
    });
}
