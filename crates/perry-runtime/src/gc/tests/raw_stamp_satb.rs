//! A raw birth stamp of a bare ShapeId after a sliced full's final remark must
//! keep the keys array of the shape it stamps (`shapes::log_stamped_shape_keys`,
//! called by the stamp funnel and by every raw stamp that does not prove its
//! record keyless or static).
//!
//! The site is the one-field JSON birth (`try_object_from_prevalidated_one_field`):
//! it stamps the id its caller hands it with no record lookup. Here the id is
//! held as a bare word after its parse cache entry is gone, so the shape table
//! holds the keys array only weakly. A birth in the post-remark window is black
//! and never traced: without the stamp's log the sweep frees the keys array
//! while the newborn names it. The twin drops the log around the birth and
//! shows it lost. The verdict is the mark at sweep entry.

use super::super::barrier::satb::SATB_LOG_SABOTAGED;
use super::super::*;
use super::support::*;
use crate::codegen_abi::LayoutWord;
use crate::object::shapes;

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

fn keys_of(id: LayoutWord) -> usize {
    shapes::shape_descriptor_for_word(id)
        .expect("the held shape is present")
        .keys as usize
}

/// The one-key shape the direct parser cached for `{"swr3_key":1}`.
fn parsed_one_key_shape() -> LayoutWord {
    let input = br#"{"swr3_key":1}"#;
    for _ in 0..2 {
        let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
        let _ = unsafe { crate::json::js_json_parse(text) };
    }
    crate::json::PARSE_SHAPE_CACHE.with(|cache| {
        cache
            .borrow()
            .iter()
            .find(|entry| entry.keys.len() == 1)
            .map(|entry| entry.shape_id)
            .expect("premise: the parse cached a one-key shape")
    })
}

/// Whether the held shape's keys array survives the cycle, with the raw
/// birth landing in the post-remark window (`sabotaged`: the SATB log drops
/// every word during the birth).
fn raw_birth_after_remark(sabotaged: bool) -> bool {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        shapes::test_clear_shape_table();
        crate::object::test_clear_transition_cache_root();
        crate::json::test_clear_parse_roots();
        let _ = crate::object::js_get_global_this();
        crate::object::ensure_object_intrinsics();

        let held = parsed_one_key_shape();
        // The keys array old: the sweep judges it.
        promote_young_space_for_tests();
        let keys = keys_of(held);
        assert!(
            keys != 0 && !crate::arena::pointer_in_nursery(keys),
            "premise: the held keys array is old"
        );

        // The parsed objects are dead and the cache entry is gone; the
        // post-trace recomputes drop the old-carrier and cache bits. Only the
        // bare word still names the record.
        crate::json::test_clear_parse_roots();
        crate::object::test_clear_transition_cache_root();
        crate::object::array_tail_transition::recompute_cache_carriers_after_full_trace();
        shapes::rotate_old_carrier_epoch_after_full_trace();
        shapes::rotate_old_carrier_epoch_after_full_trace();
        assert!(
            !shapes::shape_is_retired(held),
            "premise: the held shape is present"
        );

        // Weak work keeps the post-remark window open; a long old chain
        // keeps the cycle busy until the remark.
        crate::weakref::test_support::clear_weak_holders();
        let mut weak_roots = Vec::new();
        for _ in 0..8 {
            let (target, _) = alloc_old_test_object(0);
            let weak = crate::weakref::test_support::weakref_without_realm(f64::from_bits(
                ptr_bits(target as usize),
            ));
            let r = Box::into_raw(Box::new(ptr_bits(weak as usize)));
            js_gc_register_global_root(r as i64);
            weak_roots.push(r);
        }
        let mut next = NUMBER;
        for _ in 0..256 {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let chain_root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(chain_root as i64);
        // A root the remark scans, written only after the birth.
        let born_root = Box::into_raw(Box::new(NUMBER));
        js_gc_register_global_root(born_root as i64);

        // The post-remark window: every root was re-scanned and drained, the
        // cycle still births black.
        let mut state_cycle = GcCycleState::new_full(trace_snapshot());
        state_cycle.set_progress_kind(GcProgressKind::NormalIncremental);
        let mut steps = 0usize;
        while state_cycle.atomic_finalize_subphase_for_tests() != Some("weak_processing")
            || crate::weakref::test_support::full_weak_processing_work_units() < 1
        {
            state_cycle.step(GcWorkBudget::bounded(1));
            steps += 1;
            assert!(
                steps < 200_000,
                "premise: weak processing was never reached"
            );
        }
        assert_ne!(
            gc_birth_extra_flags() & GC_FLAG_MARKED,
            0,
            "premise: the cycle births black"
        );
        assert!(
            !is_marked(keys),
            "premise: nothing the mark reached names the held keys array"
        );

        // The raw birth on the held word.
        SATB_LOG_SABOTAGED.with(|s| s.set(sabotaged));
        // Inside a cycle the birth may decline new memory; this one must not.
        let _served =
            crate::arena::sabotage::Guard::arm(crate::arena::sabotage::NO_COLLECT_DECLINES);
        let born = crate::object::try_object_from_prevalidated_one_field(
            held,
            crate::value::JSValue::from_bits(NUMBER),
        )
        .expect("premise: the open nursery block serves the birth");
        SATB_LOG_SABOTAGED.with(|s| s.set(false));
        *born_root = ptr_bits(born as usize);
        assert_eq!(
            shapes::object_shape_stamp(born),
            held,
            "premise: the birth stamped the held shape"
        );

        // The verdict is the mark the sweep reads: enter the sweep (its first
        // slice drains the gap's seeds and runs the weak prunes).
        let mut steps = 0usize;
        while state_cycle.phase() != GcCyclePhase::Sweep {
            state_cycle.step(GcWorkBudget::bounded(1));
            steps += 1;
            assert!(
                steps < 200_000,
                "premise: the cycle never reached its sweep"
            );
        }
        state_cycle.step(GcWorkBudget::bounded(1));
        let kept = is_marked(keys);
        let _ = state_cycle.run_to_completion();
        if kept {
            assert!(
                !shapes::shape_is_retired(held),
                "the held ShapeId lost its descriptor while a newborn carries it"
            );
            let born = (*born_root & POINTER_MASK) as *mut crate::object::ObjectHeader;
            assert_eq!(keys_of(held), keys, "the keys array moved");
            assert_eq!(
                shapes::object_shape_stamp(born),
                held,
                "the newborn keeps its shape"
            );
        }
        drop(Box::from_raw(born_root));
        drop(Box::from_raw(chain_root));
        for r in weak_roots {
            drop(Box::from_raw(r));
        }
        crate::weakref::test_support::clear_weak_holders();
        crate::json::test_clear_parse_roots();
        crate::object::test_clear_transition_cache_root();
        shapes::test_clear_shape_table();
        kept
    })
    .join()
    .expect("raw-stamp fixture thread must not panic")
}

#[test]
fn a_raw_json_birth_on_a_held_shape_after_the_remark_keeps_its_keys_array_through_the_sweep() {
    assert!(
        raw_birth_after_remark(false),
        "the held keys array was swept while a newborn carries its shape"
    );
}

#[test]
fn with_the_log_sabotaged_the_raw_json_birth_loses_the_held_keys_array() {
    assert!(
        !raw_birth_after_remark(true),
        "with the birth's log dropped nothing else keeps the held keys array"
    );
}
