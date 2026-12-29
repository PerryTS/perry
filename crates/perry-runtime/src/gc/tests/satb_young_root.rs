//! GCCONC slice 3, phase 4: R-YOUNG-ROOT. The snapshot pause covers the young
//! space's contents, so a store into a young parent logs nothing while a cycle
//! marks (the inline gate skips it); an old parent still logs the young words it
//! drops; a native id dropped from a slot is logged rather than offered at store.

use super::super::barrier::YOUNG_ROOT_REGION_SABOTAGED;
use super::super::barrier::satb::{satb_drain, satb_logged_for_tests};
use super::super::*;
use super::support::*;

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

/// Old `x` is reachable at the snapshot only through the young object `y`,
/// which hangs off the end of an old chain (so the mark reaches it late).
/// After the snapshot `x` moves into a newborn and `y`'s slot is overwritten
/// with no barrier call at all (the inline gate skips young parents). Returns
/// whether `x` is marked when the sweep starts.
fn young_parent_cut_during_mark(sabotaged: bool) -> bool {
    std::thread::spawn(move || unsafe {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (x, _) = alloc_old_test_object(0);
        let (y, y_fields) = alloc_nursery_test_object(1);
        y_fields.write(ptr_bits(x as usize));
        let mut next = ptr_bits(y as usize);
        let mut y_parent = 0;
        for _ in 0..64 {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
            if y_parent == 0 {
                y_parent = c as usize;
            }
        }
        let y_root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(y_root as i64);

        YOUNG_ROOT_REGION_SABOTAGED.with(|s| s.set(sabotaged));
        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        for _ in 0..1000 {
            if state.phase() != GcCyclePhase::BuildValidPointerSet {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        YOUNG_ROOT_REGION_SABOTAGED.with(|s| s.set(false));
        assert!(satb_marking(), "premise: the snapshot is taken");
        // The young space is outside the budgeted full (R-YOUNG-OUT): `y`
        // reads live from the snapshot on, so "the mark has not reached `y`"
        // is read on its old parent, the chain end.
        assert!(
            !is_marked(y_parent),
            "premise: the mark has not reached `y`'s parent"
        );
        assert_eq!(
            is_marked(x as usize),
            !sabotaged,
            "the region shades `y`'s referent"
        );

        // x moves into a newborn; y's slot is cut with no barrier.
        let (_n, n_fields) = alloc_nursery_test_object(1);
        n_fields.write(ptr_bits(x as usize));
        y_fields.write(NUMBER);
        assert!(
            satb_logged_for_tests().is_empty(),
            "a young parent's raw store logs nothing"
        );

        for _ in 0..100_000 {
            if state.phase() == GcCyclePhase::Sweep {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Sweep);
        let kept = is_marked(x as usize);
        // No dangling edge for the sweep in the sabotaged twin.
        n_fields.write(NUMBER);
        let _ = state.run_to_completion();
        drop(Box::from_raw(y_root));
        kept
    })
    .join()
    .expect("young-root fixture thread must not panic")
}

#[test]
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nolog_is_caught and sabotage_noyoungsnap_is_caught"]
fn a_young_parent_store_during_a_cycle_loses_no_snapshot_object() {
    assert!(
        young_parent_cut_during_mark(false),
        "the young root region must keep `x`"
    );
}

#[test]
fn sabotaged_young_root_region_loses_the_object_the_young_parent_dropped() {
    assert!(
        !young_parent_cut_during_mark(true),
        "without the region scan nothing keeps `x`: the fixture must bite"
    );
}

/// Item (i): an old parent still logs the young words it drops while a cycle
/// marks, and the drain shades them. A minor requested inside an open cycle
/// finishes the cycle first (`gc_collect_minor_with_diagnostics`), whose end
/// empties the log, so no logged young word outlives a copy.
#[test]
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nolog_is_caught and sabotage_noyoungsnap_is_caught"]
fn an_old_parent_logs_the_young_words_it_drops_and_the_drain_shades_them() {
    std::thread::spawn(|| unsafe {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (p, p_fields) = alloc_old_test_object(2);
        let (c, _) = alloc_nursery_test_object(0);
        let (d, _) = alloc_old_test_object(0);
        p_fields.write(ptr_bits(c as usize));
        p_fields.add(1).write(ptr_bits(d as usize));
        let mut next = ptr_bits(p as usize);
        for _ in 0..64 {
            let (o, o_fields) = alloc_old_test_object(1);
            o_fields.write(next);
            next = ptr_bits(o as usize);
        }
        let p_root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(p_root as i64);

        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        for _ in 0..1000 {
            if state.phase() != GcCyclePhase::BuildValidPointerSet {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert!(satb_marking());
        // The young space is outside the budgeted full (R-YOUNG-OUT): the young
        // `c` reads live from the snapshot on. Its old sibling `d` is the white
        // word the drain must shade.
        assert!(
            is_marked(c as usize),
            "premise: the young `c` is outside the cycle"
        );
        assert!(
            !is_marked(d as usize),
            "premise: the mark has not reached `d`"
        );
        js_write_barrier_slot(ptr_bits(p as usize), p_fields as u64, NUMBER);
        p_fields.write(NUMBER);
        js_write_barrier_slot(ptr_bits(p as usize), p_fields.add(1) as u64, NUMBER);
        p_fields.add(1).write(NUMBER);
        assert_eq!(
            satb_logged_for_tests(),
            vec![ptr_bits(c as usize), ptr_bits(d as usize)],
            "an old parent logs every word it drops, young ones included"
        );
        assert_eq!(satb_drain(), 2);
        assert!(
            is_marked(d as usize),
            "the drain shades the logged old word"
        );
        assert!(is_marked(c as usize), "the logged young word stays live");
        let _ = state.run_to_completion();
        drop(Box::from_raw(p_root));
    })
    .join()
    .expect("young-log fixture thread must not panic")
}

/// Item (vii): a native id dropped from a slot is logged, so its provider
/// sees it at the drain; the store of an id offers nothing.
#[test]
fn a_dropped_native_id_is_logged() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let (parent, fields) = alloc_old_test_object(1);
        let id = crate::value::HANDLE_TAG | 0x1234;
        fields.write(id);
        let valid_ptrs = ValidPointerSet::new();
        {
            let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
            runtime_store_jsvalue_slot(parent as usize, fields as usize, 0, NUMBER);
            assert_eq!(satb_logged_for_tests(), vec![id]);
            assert_eq!(fields.read(), NUMBER);
        }
        assert!(satb_logged_for_tests().is_empty());
    }
}

/// A tenured object still in a young block (promoted in place by a minor that
/// moved nothing) is outside the budgeted full like the rest of the young
/// space, so the full never traces it: the region shade must cover its slots,
/// or its old referent is swept while it holds it (#17478).
#[test]
fn a_tenured_object_in_a_young_block_keeps_its_old_referent() {
    std::thread::spawn(|| unsafe {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        let (x, _) = alloc_old_test_object(0);
        let (y, y_fields) = alloc_nursery_test_object(1);
        y_fields.write(ptr_bits(x as usize));
        (*header_from_user_ptr(y as *const u8)).gc_flags |= GC_FLAG_TENURED;
        let y_root = Box::into_raw(Box::new(ptr_bits(y as usize)));
        js_gc_register_global_root(y_root as i64);

        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        for _ in 0..100_000 {
            if state.phase() == GcCyclePhase::Sweep {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Sweep);
        assert!(
            is_marked(x as usize),
            "the shade keeps the tenured young `y`'s referent"
        );
        let _ = state.run_to_completion();
        drop(Box::from_raw(y_root));
    })
    .join()
    .expect("tenured-young fixture thread must not panic")
}
