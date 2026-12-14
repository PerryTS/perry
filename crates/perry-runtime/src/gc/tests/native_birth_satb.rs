//! A native payload site's birth memo replay (`native_payload_birth.rs`,
//! `born_final`) after a sliced full's final remark must keep the keys arrays
//! of the two shapes it stamps.
//!
//! Same hazard as `key_add_edge_satb.rs`, on a birth: the memo holds the
//! instance's and the JS state's ShapeIds as bare words (no carrier), so once
//! every earlier instance is gone the shape table holds both keys arrays only
//! weakly. A birth before the remark is reached from its root by the remark
//! and traced; one in the post-remark window is black and never traced, so
//! the newborns never emit their keys edges. Without the SATB log at the
//! birth's stamp the sweep frees both keys arrays while the newborns carry
//! them. The twin drops the log around the birth and shows them lost. The
//! verdict is the mark at sweep entry (marks are cleared when the cycle ends).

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

struct PrototypeReset;
impl Drop for PrototypeReset {
    fn drop(&mut self) {
        crate::native_payload::reset_payload_prototypes_for_tests();
    }
}

fn no_methods(_: &mut crate::native_payload::PayloadPrototype) {}

static FAMILY: crate::native_payload::NativePayloadFamily =
    crate::native_payload::NativePayloadFamily {
        class_id: crate::native_class_ids::SQLITE_LIMITS,
        links_owner: false,
        name: "ShapeWordBirth",
        constructor_export: None,
        constructor_length: 0,
        install_prototype: no_methods,
    };

crate::birth_memo!(static SITE_BIRTH);

const STATE_KEY: &[u8] = b"swb_db";

/// One birth at the test site, shaped as the sqlite callers' (no own data
/// keys, the database object in the JS state: an object value, so every
/// recorded slot is an `Any` lane and the memo replays); its instance.
fn birth(db: u64) -> *mut crate::object::ObjectHeader {
    let value = crate::native_payload::alloc_with_state(
        &FAMILY,
        7u64,
        0,
        &[],
        &[(STATE_KEY, f64::from_bits(db))],
        &[],
        &SITE_BIRTH,
    );
    (value.to_bits() & POINTER_MASK) as *mut crate::object::ObjectHeader
}

/// The memo's (instance, state) ShapeIds.
fn recorded() -> (LayoutWord, LayoutWord) {
    let m = SITE_BIRTH.with(std::cell::Cell::get);
    (LayoutWord((m >> 32) as u32), LayoutWord(m as u32))
}

fn keys_of(id: LayoutWord) -> usize {
    shapes::shape_descriptor_for_word(id)
        .expect("the recorded shape is present")
        .keys as usize
}

/// Whether both recorded keys arrays survive the cycle, with the replayed
/// birth landing in the post-remark window (`sabotaged`: the SATB log drops
/// every word during the birth).
fn replayed_birth_after_remark(sabotaged: bool) -> bool {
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
        // Production scans the family prototypes with the object roots.
        gc_register_mutable_root_scanner(crate::native_payload::scan_payload_prototype_roots_mut);
        let _protos = PrototypeReset;
        SITE_BIRTH.with(|m| m.set(0));

        // The database object every birth stores (old, rooted).
        let (db, _) = alloc_old_test_object(0);
        let db_root = Box::into_raw(Box::new(ptr_bits(db as usize)));
        js_gc_register_global_root(db_root as i64);
        // The site's first birth builds both objects key by key and records
        // the two shapes it reached.
        let first = birth(*db_root);
        let first_root = Box::into_raw(Box::new(ptr_bits(first as usize)));
        js_gc_register_global_root(first_root as i64);
        let (instance, state) = recorded();
        assert!(
            instance.0 != 0 && state.0 != 0,
            "premise: the first birth recorded both shapes"
        );

        // Both keys arrays old: the sweep judges them.
        promote_young_space_for_tests();
        let i_keys = keys_of(instance);
        let s_keys = keys_of(state);
        for keys in [i_keys, s_keys] {
            assert!(
                keys != 0 && !crate::arena::pointer_in_nursery(keys),
                "premise: the recorded keys arrays are old"
            );
        }

        // Every instance of the site dies, and the post-trace recomputes drop
        // the old-carrier and cache bits. The memo still names both records.
        *first_root = NUMBER;
        crate::object::test_clear_transition_cache_root();
        crate::object::array_tail_transition::recompute_cache_carriers_after_full_trace();
        shapes::rotate_old_carrier_epoch_after_full_trace();
        shapes::rotate_old_carrier_epoch_after_full_trace();
        assert!(
            !shapes::shape_is_retired(instance) && !shapes::shape_is_retired(state),
            "premise: both recorded shapes are present"
        );
        // `born_final` replays only all-`Any` records (a number value would
        // give its slot an `F64` lane and send every birth down the full
        // path, whose canonical-keys lookups shade the keys themselves).
        assert!(
            shapes::shape_rep_for_word(instance) == 0 && shapes::shape_rep_for_word(state) == 0,
            "premise: every recorded slot is an Any lane, so the memo replays"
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

        // The post-remark window (as `weak_canonical_keys_read_barrier.rs`):
        // every root was re-scanned and drained, the cycle still births black.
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
            !is_marked(i_keys) && !is_marked(s_keys),
            "premise: nothing the mark reached names the recorded keys arrays"
        );

        // The replayed birth: both objects born black on the recorded shapes.
        SATB_LOG_SABOTAGED.with(|s| s.set(sabotaged));
        let born = birth(*db_root);
        SATB_LOG_SABOTAGED.with(|s| s.set(false));
        *born_root = ptr_bits(born as usize);
        assert_eq!(
            shapes::object_shape_stamp(born),
            instance,
            "premise: the birth replayed the recorded instance shape"
        );
        assert_eq!(
            recorded(),
            (instance, state),
            "premise: the memo is unchanged"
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
        let kept = is_marked(i_keys) && is_marked(s_keys);
        let _ = state_cycle.run_to_completion();
        if kept {
            assert!(
                !shapes::shape_is_retired(instance) && !shapes::shape_is_retired(state),
                "a recorded ShapeId lost its descriptor while a newborn carries it"
            );
            let born = (*born_root & POINTER_MASK) as *mut crate::object::ObjectHeader;
            assert_eq!(keys_of(instance), i_keys, "the instance keys array moved");
            assert_eq!(
                shapes::object_shape_stamp(born),
                instance,
                "the newborn keeps its shape"
            );
        }
        drop(Box::from_raw(first_root));
        drop(Box::from_raw(db_root));
        drop(Box::from_raw(born_root));
        drop(Box::from_raw(chain_root));
        for r in weak_roots {
            drop(Box::from_raw(r));
        }
        crate::weakref::test_support::clear_weak_holders();
        SITE_BIRTH.with(|m| m.set(0));
        crate::object::test_clear_transition_cache_root();
        shapes::test_clear_shape_table();
        kept
    })
    .join()
    .expect("native-birth fixture thread must not panic")
}

#[test]
fn a_replayed_native_birth_after_the_remark_keeps_the_recorded_keys_arrays_through_the_sweep() {
    assert!(
        replayed_birth_after_remark(false),
        "a recorded keys array was swept while a newborn carries its shape"
    );
}

#[test]
fn with_the_log_sabotaged_the_replayed_native_birth_loses_the_recorded_keys_arrays() {
    assert!(
        !replayed_birth_after_remark(true),
        "with the birth's log dropped nothing else keeps the recorded keys arrays"
    );
}
