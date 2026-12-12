//! An incremental full's mark must keep the keys array of the shape that the
//! store probe's key-add step (`object/key_add_edge.rs`) stamps onto a
//! receiver mid-cycle.
//!
//! Same hazard as `stamped_shape_keys_satb.rs`, on the step's own stamp: the
//! shape table holds the target's keys array only weakly once no old or cache
//! carrier names it (a predecessor's edge outlives the transition-cache entry
//! that published it, and holds no heap pointer), and a receiver the mark has
//! already traced is not traced again. Without the SATB log at the step's
//! stamp, the sweep frees the keys array while the receiver still carries
//! the target.

use super::super::barrier::satb::SATB_LOG_SABOTAGED;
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

/// `(key word, stored hash, atom)` of the property atom spelled `s`.
unsafe fn atom(s: &str) -> (u64, u64, *const crate::StringHeader) {
    let a = crate::string::property_atom_from_bytes(s.as_bytes());
    (
        crate::value::STRING_TAG | a as u64,
        crate::string::property_atom_hash(a),
        a,
    )
}

/// `Object.create(Object.prototype)` given `base`: the ordinary layout every
/// such receiver shares.
unsafe fn plain(base: (u64, u64, *const crate::StringHeader)) -> *mut crate::object::ObjectHeader {
    let proto = crate::array::object_prototype_addr() as u64;
    let o = crate::value::js_nanbox_get_pointer(crate::object::js_object_create(f64::from_bits(
        crate::value::POINTER_TAG | proto,
    ))) as *mut crate::object::ObjectHeader;
    crate::object::js_object_set_field_by_name(o, base.2, 0.0);
    o
}

/// The emitted named store's probe: 1 stored, 0 the complete `[[Set]]`'s.
unsafe fn probe_store(
    obj: *mut crate::object::ObjectHeader,
    key: (u64, u64, *const crate::StringHeader),
    v: f64,
) -> i32 {
    crate::object::layout_probe::perry_probe_set(
        shapes::ordinary_dir_addr(),
        crate::js_nanbox_pointer(obj as i64).to_bits(),
        key.0,
        key.1,
        v,
    )
}

/// Whether T's keys array survives the cycle, with the step's stamp landing
/// after the receiver was traced (`sabotaged`: the SATB log drops every word
/// while the probe runs).
fn key_add_step_during_mark(sabotaged: bool) -> bool {
    std::thread::spawn(move || unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        shapes::test_clear_shape_table();
        crate::object::test_clear_transition_cache_root();
        let _ = crate::object::js_get_global_this();
        crate::object::ensure_object_intrinsics();

        let base = atom("kae_satb_base");
        let k = atom("kae_satb_k");

        // Another receiver on S grows S's backing first (one backing per
        // growth chain), so `a`'s add below forks: T's keys array is a new
        // backing that S's own carriers never name.
        let c = plain(base);
        crate::object::js_object_set_field_by_name(c, atom("kae_satb_x").2, 1.0);

        // `a` takes `k` by the complete `[[Set]]`: the call-free mint
        // publishes the owned target T and S's edge S --k--> T.
        let a = plain(base);
        let a_root = Box::into_raw(Box::new(ptr_bits(a as usize)));
        js_gc_register_global_root(a_root as i64);
        crate::object::js_object_set_field_by_name(a, k.2, 1.0);

        // T's keys array is old (a budgeted full leaves the young space to
        // the minor, R-YOUNG-OUT), so the sweep judges it.
        promote_young_space_for_tests();
        let a = (*a_root & POINTER_MASK) as *mut crate::object::ObjectHeader;
        let t = shapes::object_shape_stamp(a);
        let t_keys = shapes::object_shape_descriptor(a)
            .expect("a carries T")
            .keys as usize;
        assert!(
            t_keys != 0 && !crate::arena::pointer_in_nursery(t_keys),
            "premise: T's keys array is old"
        );

        // T loses every carrier the table roots its keys by: `a` dies, the
        // transition-cache entry is evicted, and the post-trace recomputes
        // drop the cache and old-carrier bits. S's edge stays (it is S's
        // structure and holds no heap pointer), and T stays present.
        *a_root = NUMBER;
        crate::object::test_clear_transition_cache_root();
        crate::object::array_tail_transition::recompute_cache_carriers_after_full_trace();
        shapes::rotate_old_carrier_epoch_after_full_trace();
        shapes::rotate_old_carrier_epoch_after_full_trace();
        assert!(!shapes::shape_is_retired(t), "premise: T is present");

        // A young receiver on S that the mark traces first, and a long old
        // chain that keeps the cycle marking while the step lands.
        let receiver = plain(base);
        assert_ne!(
            shapes::object_shape_descriptor(receiver)
                .expect("the receiver carries S")
                .keys as usize,
            t_keys,
            "premise: T forked off S's backing, so S's carriers do not name it"
        );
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
        for _ in 0..8 {
            state.step(GcWorkBudget::bounded(1));
        }
        assert!(
            satb_marking() && is_marked(receiver as usize) && !is_marked(tail),
            "premise: the receiver is traced while the cycle is still marking"
        );
        assert!(
            !is_marked(t_keys),
            "premise: nothing the mark can reach names T's keys array"
        );

        // The emitted store's probe takes S's edge: the step stamps T.
        SATB_LOG_SABOTAGED.with(|s| s.set(sabotaged));
        let stored = probe_store(receiver, k, 2.0);
        SATB_LOG_SABOTAGED.with(|s| s.set(false));
        assert_eq!(stored, 1, "the probe stores");
        assert_eq!(
            shapes::object_shape_stamp(receiver),
            t,
            "the step stamped S's edge target"
        );

        let _ = state.run_to_completion();

        let kept = heap_objects().contains(&t_keys);
        if !kept {
            drop(Box::from_raw(a_root));
            drop(Box::from_raw(receiver_root));
            drop(Box::from_raw(chain_root));
            crate::object::test_clear_transition_cache_root();
            shapes::test_clear_shape_table();
            return false;
        }
        assert!(
            !shapes::shape_is_retired(t),
            "the receiver's ShapeId lost its descriptor while the receiver carries it"
        );
        let after = shapes::object_shape_descriptor(receiver)
            .expect("the receiver's ShapeId still names a descriptor after the cycle");
        assert_eq!(
            after.keys as usize, t_keys,
            "T's keys array moved or was replaced"
        );
        assert_eq!(
            crate::object::js_object_get_field_by_name_f64(receiver, k.2),
            2.0
        );

        drop(Box::from_raw(a_root));
        drop(Box::from_raw(receiver_root));
        drop(Box::from_raw(chain_root));
        crate::object::test_clear_transition_cache_root();
        shapes::test_clear_shape_table();
        true
    })
    .join()
    .expect("key-add-step fixture thread must not panic")
}

#[test]
fn a_key_add_step_onto_a_traced_receiver_keeps_the_target_keys_array_through_the_sweep() {
    assert!(
        key_add_step_during_mark(false),
        "T's keys array was swept while the receiver still carries T"
    );
}

#[test]
fn with_the_log_sabotaged_the_key_add_step_loses_the_target_keys_array() {
    assert!(
        !key_add_step_during_mark(true),
        "with the step's log dropped nothing else keeps T's keys array"
    );
}
