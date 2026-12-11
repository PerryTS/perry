//! R-MINOR-IN-CYCLE: the collector's own allocations never pay the open full.

use super::*;

#[derive(Debug)]
struct RefillInMinor {
    /// The minor's promotions filled the old block and took another one.
    refilled: bool,
    /// The open full after the minor, against before it.
    full_untouched: bool,
    container_kept: bool,
    children_kept: bool,
}

/// A budgeted full is open at its last phase. A rooted young-large container
/// holds young objects that all promote; the old allocation block has less room
/// than they need, so the minor's own promotion refills it. That refill is a
/// block-refill allocation point inside the collector: it must not pay the open
/// full, whose end drops the young blocks' marks (R-YOUNG-CLEAN-END) the minor
/// is still collecting by.
fn promotion_refill_inside_open_full(sabotaged: bool) -> RefillInMinor {
    const CHILDREN: u32 = 200;
    const CHILD_FIELDS: u32 = 500;
    const ROOM: usize = 64 * 1024;
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();

        let old_block = || {
            crate::arena::OLD_ARENA.with(|arena| {
                let arena = &*arena.get();
                let block = &arena.blocks[arena.current];
                (
                    block.data as usize,
                    block.bump_end.saturating_sub(block.offset),
                )
            })
        };
        // The block the promotions start in, so the fill below stays inside it.
        let _ = alloc_old_test_object(1);

        open_budgeted_full_past_snapshot();
        // Born before the last phase: each birth point may pay the open full.
        let c = young_large_array();
        let root = Box::into_raw(Box::new(ptr_bits(c as usize)));
        js_gc_register_global_root(root as i64);
        for i in 0..CHILDREN {
            let (child, fields) = alloc_nursery_test_object(CHILD_FIELDS);
            for f in 0..CHILD_FIELDS as usize {
                fields.add(f).write(NUMBER);
            }
            (*header_from_user_ptr(child as *const u8)).gc_flags |= GC_FLAG_TENURED;
            crate::array::js_array_set_f64_extend(c, i, f64::from_bits(ptr_bits(child as usize)));
        }
        for _ in 0..1_000_000 {
            if budgeted_phase() == GcCyclePhase::Reclaim.ffi_code() {
                break;
            }
            budgeted_step();
        }
        assert!(gc_budgeted_cycle_active(), "premise: the full is open");
        assert_eq!(budgeted_phase(), GcCyclePhase::Reclaim.ffi_code());

        let (block_before, _) = old_block();
        while old_block().1 > ROOM {
            let _ = alloc_old_test_object(CHILD_FIELDS);
        }
        assert_eq!(
            old_block().0,
            block_before,
            "premise: the fill stayed in one block"
        );
        assert_eq!(
            budgeted_phase(),
            GcCyclePhase::Reclaim.ffi_code(),
            "premise: the fill did not end the full"
        );
        let pacer_before = policy::test_open_full_pacer().map(|(done, _)| done);

        let before = minors_in_cycle();
        policy::ASSIST_IN_COLLECTOR_SABOTAGED.with(|s| s.set(sabotaged));
        let _ = gc_collect_minor();
        policy::ASSIST_IN_COLLECTOR_SABOTAGED.with(|s| s.set(false));
        assert_eq!(
            minors_in_cycle(),
            before + 1,
            "premise: it ran in the cycle"
        );

        let refilled = old_block().0 != block_before;
        let full_untouched = gc_budgeted_cycle_active()
            && policy::test_open_full_pacer().map(|(done, _)| done) == pacer_before;
        let container_kept = crate::arena::classify_heap_generation(c as usize)
            == crate::arena::HeapGeneration::Old
            && heap_objects().contains(&(c as usize));
        let children_kept = container_kept
            && (0..CHILDREN).all(|i| {
                let bits = crate::array::js_array_get_f64(c, i).to_bits();
                object_holds_number((bits & crate::value::POINTER_MASK) as usize)
            });
        root.write(NUMBER);
        RefillInMinor {
            refilled,
            full_untouched,
            container_kept,
            children_kept,
        }
    })
    .join()
    .expect("promotion-refill fixture thread must not panic")
}

#[test]
fn a_promotion_refill_inside_the_minor_does_not_step_the_open_full() {
    let r = promotion_refill_inside_open_full(false);
    assert!(
        r.refilled,
        "premise: the minor's promotion refilled the old block: {r:?}"
    );
    assert!(
        r.full_untouched,
        "the collector's own allocation pays no full: {r:?}"
    );
    assert!(r.container_kept && r.children_kept, "{r:?}");
}

/// The refill steps the full to its end: the live container's mark is gone
/// and the minor frees it.
#[test]
fn sabotaged_promotion_refill_ends_the_full_and_the_minor_frees_the_live_container() {
    let r = promotion_refill_inside_open_full(true);
    assert!(
        r.refilled,
        "premise: the minor's promotion refilled the old block: {r:?}"
    );
    assert!(!r.full_untouched, "{r:?}");
    assert!(!r.container_kept, "{r:?}");
}
