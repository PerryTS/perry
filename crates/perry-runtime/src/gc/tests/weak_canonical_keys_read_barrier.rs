//! A list read from the weak canonical-keys trie after the final remark
//! (WEAKBAR1).
//!
//! The trie holds its lists weakly: a list no object carries any more is white
//! while a sliced full marks. A null-prototype keyed birth
//! (`object_alloc_null_proto_with_key_attrs`) finds its list in the trie
//! (`probe_born_layout`) and points a black newborn at it. The newborn is never
//! traced and the remark has run. Two things keep the list, its keys and its
//! attributes alive through the sweep: the trie's read barrier (`weak_hit`),
//! and the SATB log of the new keys slot in the birth's shape stamp
//! (`stamp_object_shape_id_with_carrier_note`). Either alone is enough: with
//! the read barrier off (main before this barrier) the stamp log keeps the
//! list, so that case is green. The twin is the double sabotage, read barrier
//! off (`SKIP_WEAK_HIT_SHADE`) AND stamp log dropped, and only it loses the
//! list. The read barrier is defense in depth: a list handed out by the trie
//! stays alive whatever its consumer does with it. The verdict is the mark
//! at sweep entry (marks are cleared when the cycle ends). After the full the
//! object reads back every key with its attributes.

use super::super::*;
use super::support::*;
use crate::object::canonical_keys::SKIP_WEAK_HIT_SHADE;
use crate::object::key_attrs::{ENTRY_NON_ENUMERABLE, ENTRY_NON_WRITABLE};

const DATA: u64 = 0x4045_0000_0000_0000; // 42.0
const KEYS: [&str; 3] = ["wbAlpha", "wbBeta", "wbGamma"];
const ATTRS: [u8; 3] = [0, ENTRY_NON_ENUMERABLE, ENTRY_NON_WRITABLE];

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

unsafe fn birth() -> *mut crate::object::ObjectHeader {
    let _birth = crate::gc::GcSuppressScope::new();
    let entries = [
        (KEYS[0], 7.0),
        (KEYS[1], 9.0),
        (KEYS[2], f64::from_bits(DATA)),
    ];
    crate::object::alloc::object_alloc_null_proto_with_key_attrs(&entries, &ATTRS)
}

unsafe fn keys_addr(obj: *const crate::object::ObjectHeader) -> usize {
    crate::object::object_keys_and_live_slot_count(obj).0.arr() as usize
}

fn key(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn key_value(name: &str) -> f64 {
    f64::from_bits(crate::value::STRING_TAG | key(name) as u64)
}

unsafe fn get(obj: *const crate::object::ObjectHeader, name: &str) -> u64 {
    crate::object::js_object_get_field_by_name(obj, key(name)).bits()
}

unsafe fn descriptor(
    obj: *mut crate::object::ObjectHeader,
    name: &str,
) -> *const crate::object::ObjectHeader {
    let objv = crate::value::js_nanbox_pointer(obj as i64);
    let d = crate::object::js_object_get_own_property_descriptor(objv, key_value(name));
    (d.to_bits() & POINTER_MASK) as *const crate::object::ObjectHeader
}

/// Birth the object after the final remark of a sliced full on a key list an
/// earlier birth published, finish the full; report whether the list survived
/// (and then check the object end to end). `sabotaged`: skip the read barrier;
/// `stamp_log_sabotaged`: the birth's shape stamp drops its SATB log word.
fn keyed_birth_after_remark(sabotaged: bool, stamp_log_sabotaged: bool) -> bool {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || unsafe {
            let _copying = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _scan = ConservativeScanDisabledGuard::new();
            reset_global_roots();
            let _roots = ShadowAndGlobalRootResetGuard;
            crate::gc::ensure_gc_initialized();

            // An earlier birth publishes the list; the list is promoted old and
            // then held only by the weak canonical-keys trie.
            let root = Box::into_raw(Box::new(crate::value::TAG_UNDEFINED));
            js_gc_register_global_root(root as i64);
            *root = ptr_bits(birth() as usize);
            promote_young_space_for_tests();
            let list = keys_addr((*root & POINTER_MASK) as *const _);
            assert_ne!(list, 0, "premise: the first birth has a key list");
            assert!(
                !crate::arena::pointer_in_nursery(list),
                "premise: the list is old"
            );
            *root = crate::value::TAG_UNDEFINED;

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
            promote_young_space_for_tests();
            // A long old chain keeps the cycle busy until the remark.
            let mut next = DATA;
            for _ in 0..256 {
                let (c, c_fields) = alloc_old_test_object(1);
                c_fields.write(next);
                next = ptr_bits(c as usize);
            }
            let chain_root = Box::into_raw(Box::new(next));
            js_gc_register_global_root(chain_root as i64);

            let mut state = GcCycleState::new_full(GcTriggerSnapshot {
                kind: GcTriggerKind::Manual,
                steps_before: Some(GcStepSnapshot::current()),
            });
            state.set_progress_kind(GcProgressKind::NormalIncremental);
            // The post-remark window, as `function_birth_satb.rs` reaches it:
            // weak processing with work (weak refs to old targets) is open.
            let mut steps = 0usize;
            while state.atomic_finalize_subphase_for_tests() != Some("weak_processing")
                || crate::weakref::test_support::full_weak_processing_work_units() < 1
            {
                state.step(GcWorkBudget::bounded(1));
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
                !is_marked(list),
                "premise: nothing reaches the old list strongly"
            );

            // THE SUBJECT: the post-remark birth finds the white list in the trie.
            if sabotaged {
                SKIP_WEAK_HIT_SHADE.with(|s| s.set(true));
            }
            if stamp_log_sabotaged {
                super::super::barrier::satb::SATB_LOG_SABOTAGED.with(|s| s.set(true));
            }
            let obj = birth();
            super::super::barrier::satb::SATB_LOG_SABOTAGED.with(|s| s.set(false));
            SKIP_WEAK_HIT_SHADE.with(|s| s.set(false));
            assert_eq!(
                keys_addr(obj),
                list,
                "premise: the birth reuses the published list"
            );
            *root = ptr_bits(obj as usize);
            assert_eq!(
                is_marked(list),
                !sabotaged,
                "the read barrier marks the handed-out list"
            );

            // The verdict is the mark the sweep reads: run the cycle to its
            // sweep and enter it (the gap drain, the weak prunes and the sweep
            // snapshot happen in that first sweep slice).
            let mut steps = 0usize;
            while state.phase() != GcCyclePhase::Sweep {
                state.step(GcWorkBudget::bounded(1));
                steps += 1;
                assert!(
                    steps < 200_000,
                    "premise: the cycle never reached its sweep"
                );
            }
            state.step(GcWorkBudget::bounded(1));
            let survived = is_marked(list);
            if survived {
                // The list's keys and attributes were traced, not just the list.
                let (slots, n) = crate::object::keys_array_dense_slots(list as *const _);
                for i in 0..n.min(KEYS.len()) {
                    let k = (*slots.add(i)).to_bits() & POINTER_MASK;
                    if !crate::string::is_image_string(k as *const crate::StringHeader) {
                        assert!(is_marked(k as usize), "the list's key {i} is traced");
                    }
                }
                let attrs = crate::object::key_attrs::keys_attrs(list as *const _);
                assert!(!attrs.is_null(), "premise: the list carries attributes");
                assert!(
                    is_marked(attrs as usize),
                    "the list's attributes are traced"
                );
            }
            let _ = state.run_to_completion();
            if !survived {
                // The object names a freed list: leave without touching it.
                drop(Box::from_raw(chain_root));
                return false;
            }
            let _ = gc_collect_minor();
            let obj = (*root & POINTER_MASK) as *mut crate::object::ObjectHeader;
            assert_eq!(keys_addr(obj), list, "the object keeps its key list");
            assert_eq!(get(obj, KEYS[0]), 7.0f64.to_bits());
            assert_eq!(get(obj, KEYS[1]), 9.0f64.to_bits());
            assert_eq!(get(obj, KEYS[2]), DATA);
            let d0 = descriptor(obj, KEYS[0]);
            assert_eq!(get(d0, "enumerable"), crate::value::TAG_TRUE);
            assert_eq!(get(d0, "writable"), crate::value::TAG_TRUE);
            let d1 = descriptor(obj, KEYS[1]);
            assert_eq!(
                get(d1, "enumerable"),
                crate::value::TAG_FALSE,
                "the attributes survive"
            );
            assert_eq!(get(d1, "value"), 9.0f64.to_bits());
            let d2 = descriptor(obj, KEYS[2]);
            assert_eq!(
                get(d2, "writable"),
                crate::value::TAG_FALSE,
                "the attributes survive"
            );
            assert_eq!(get(d2, "value"), DATA);
            // The trie still answers the same list for the same keys.
            let again = birth();
            assert_eq!(keys_addr(again), list, "the trie kept the list's node");
            drop(Box::from_raw(chain_root));
            true
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_post_remark_keyed_birth_keeps_its_weakly_held_key_list() {
    assert!(
        keyed_birth_after_remark(false, false),
        "the read barrier kept the key list"
    );
    assert!(
        keyed_birth_after_remark(false, true),
        "the read barrier alone keeps the key list"
    );
}

#[test]
fn the_unbarriered_birth_is_kept_by_its_stamp_log() {
    assert!(
        keyed_birth_after_remark(true, false),
        "the shape stamp's SATB log keeps the key list"
    );
}

#[test]
fn the_twin_without_either_loses_the_key_list() {
    assert!(
        !keyed_birth_after_remark(true, true),
        "without the read barrier and the stamp log the list must be lost"
    );
}
