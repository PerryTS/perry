//! An incremental full's mark must keep the keys array of a shape that a
//! receiver is stamped with mid-cycle.
//!
//! The shape table holds a keys array only weakly unless an old or cache
//! carrier names it, and a young receiver emits the edge to it only when the
//! receiver is traced. A receiver the mark has already traced is not traced
//! again, so a stamp that lands after it names a keys array that nothing in
//! this cycle shades. The stamp funnel logs the keys slot through the SATB
//! pre-store while marking; without that, the sweep frees the keys array while
//! the receiver still carries its ShapeId.

use super::super::*;
use super::support::*;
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

/// A two-key keys array nothing but the caller's local names.
unsafe fn alloc_unreferenced_keys_array() -> *mut crate::array::ArrayHeader {
    let arr = crate::array::js_array_alloc(2);
    let elements =
        crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *mut u64;
    for (i, name) in [b"satb_stamp_a".as_slice(), b"satb_stamp_b".as_slice()]
        .into_iter()
        .enumerate()
    {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        elements
            .add(i)
            .write(crate::value::js_nanbox_string(key as i64).to_bits());
    }
    (*arr).length = 2;
    arr
}

#[test]
fn a_shape_stamped_onto_a_traced_receiver_keeps_its_keys_array_through_the_sweep() {
    std::thread::spawn(|| unsafe {
        // Copying nursery: the keys array is promoted with minors before the
        // receiver is born.
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        shapes::test_clear_shape_table();

        // The keys array exists before the snapshot and is named by nothing
        // the mark can reach: no root, no carrier, no cache. It is old: the
        // young space is outside the budgeted full (R-YOUNG-OUT), so a young
        // keys array reads live to the whole cycle and is never the sweep's
        // subject. It is promoted first, so the receiver below stays young.
        let keys_root = Box::into_raw(Box::new(ptr_bits(alloc_unreferenced_keys_array() as usize)));
        js_gc_register_global_root(keys_root as i64);
        promote_young_space_for_tests();
        let keys = (*keys_root & POINTER_MASK) as *mut crate::array::ArrayHeader;
        // Only the stamp may name the keys array: empty the promotion root.
        *keys_root = NUMBER;
        assert!(
            !crate::arena::pointer_in_nursery(keys as usize),
            "premise: the keys array is old"
        );

        // A young receiver that is the first root, so the mark traces it
        // first, and a long old chain behind it that keeps the cycle marking
        // while the stamp lands.
        let (receiver, _) = alloc_nursery_test_object(2);
        let receiver_root = Box::into_raw(Box::new(ptr_bits(receiver as usize)));
        js_gc_register_global_root(receiver_root as i64);
        let mut next = NUMBER;
        let mut tail = 0usize;
        for i in 0..256 {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
            if i == 0 {
                tail = c as usize;
            }
        }
        let chain_root = Box::into_raw(Box::new(next));
        js_gc_register_global_root(chain_root as i64);

        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        for _ in 0..100_000 {
            if satb_marking() && is_marked(receiver as usize) {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        // Marked is not traced: let the receiver's own scan run before the
        // stamp, with the chain behind it still unmarked.
        for _ in 0..8 {
            state.step(GcWorkBudget::bounded(1));
        }
        assert!(
            satb_marking() && is_marked(receiver as usize) && !is_marked(tail),
            "premise: the receiver is traced while the cycle is still marking"
        );
        assert!(
            !is_marked(keys as usize),
            "premise: nothing the mark can reach names the keys array"
        );

        // The stamp lands after the receiver was traced.
        shapes::stamp_object_shape(receiver, keys, 2, 2);
        let id = shapes::object_shape_stamp(receiver);
        let stamped = shapes::object_shape_descriptor(receiver)
            .expect("the stamp published a descriptor for the receiver");
        assert_eq!(stamped.keys, keys as u64);

        let _ = state.run_to_completion();

        assert!(
            !shapes::shape_is_retired(id),
            "the receiver's ShapeId lost its descriptor while the receiver carries it"
        );
        let after = shapes::object_shape_descriptor(receiver)
            .expect("the receiver's ShapeId still names a descriptor after the cycle");
        assert_eq!(
            after.keys, keys as u64,
            "the receiver's keys array moved or was replaced"
        );
        assert!(
            heap_objects().contains(&(keys as usize)),
            "the receiver's keys array was swept while the receiver still names it"
        );

        drop(Box::from_raw(receiver_root));
        drop(Box::from_raw(chain_root));
        drop(Box::from_raw(keys_root));
        shapes::test_clear_shape_table();
    })
    .join()
    .expect("stamped-shape fixture thread must not panic")
}
