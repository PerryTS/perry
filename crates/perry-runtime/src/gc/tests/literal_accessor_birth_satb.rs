//! R-LIT-ACCESSOR births after the final remark (TALOOP6).
//!
//! `js_object_alloc_literal_key_attrs` births an accessor literal on the
//! canonical key list of its keys. A list an earlier birth published is held
//! only weakly by the canonical-keys trie, so in the post-remark window of a
//! sliced full it can be white. The newborn is born black and never traced,
//! so only the birth's shade of its key list (and the list's keys and attrs)
//! keeps that list alive; the accessor halves are fresh closures stored with
//! `js_object_literal_store_accessor`. After the full, both accessors run,
//! the data key reads back and the descriptors keep their attributes and their
//! get/set identity. The birth's shape stamp SATB-logs the new keys slot
//! (object/shapes.rs, `stamp_object_shape_id_with_carrier_note`), and the
//! trie's read barrier shades the list it hands to the birth
//! (object/canonical_keys.rs, `weak_hit`). Either keeps the list; the twin
//! drops both (`SATB_LOG_SABOTAGED` and `SKIP_WEAK_HIT_SHADE`, set around the
//! birth only) and shows the list lost at sweep entry.

use super::super::barrier::satb::SATB_LOG_SABOTAGED;
use super::super::*;
use super::support::*;
use crate::object::alloc::{js_object_alloc_literal_key_attrs, js_object_literal_store_accessor};
use crate::object::canonical_keys::SKIP_WEAK_HIT_SHADE;
use std::sync::atomic::{AtomicU64, Ordering};

const PACKED: &[u8] = b"x\0y\0d\0";
const KINDS: &[u8] = b"bgd";
const DATA: u64 = 0x4045_0000_0000_0000; // 42.0
static SET_SEEN: AtomicU64 = AtomicU64::new(0);

extern "C" fn get_capture(
    closure: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 0)
}

extern "C" fn set_record(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    v: f64,
) -> f64 {
    SET_SEEN.store(v.to_bits(), Ordering::SeqCst);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

unsafe fn birth() -> *mut crate::object::ObjectHeader {
    js_object_alloc_literal_key_attrs(
        PACKED.as_ptr(),
        PACKED.len() as u32,
        KINDS.as_ptr(),
        KINDS.len() as u32,
    )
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

fn closure(f: *const crate::closure::JsFunctionInfo, capture: f64) -> f64 {
    let c = crate::closure::js_closure_alloc(f, 1);
    crate::closure::js_closure_set_capture_f64(c, 0, capture);
    crate::value::js_nanbox_pointer(c as i64)
}

/// Birth the literal after the final remark of a sliced full on a key list an
/// earlier birth published, finish the full; report whether the list survived
/// (and then check the object end to end). `sabotaged`: the birth's stamp drops its SATB log word
/// and the trie's read barrier does not shade the list it hands out.
fn literal_birth_after_remark(sabotaged: bool) -> bool {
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

            // THE SUBJECT: the post-remark birth with fresh accessor closures.
            if sabotaged {
                SATB_LOG_SABOTAGED.with(|s| s.set(true));
                SKIP_WEAK_HIT_SHADE.with(|s| s.set(true));
            }
            let obj = birth();
            SATB_LOG_SABOTAGED.with(|s| s.set(false));
            SKIP_WEAK_HIT_SHADE.with(|s| s.set(false));
            assert_eq!(
                keys_addr(obj),
                list,
                "premise: the birth reuses the published list"
            );
            *root = ptr_bits(obj as usize);
            let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
            let get_x = closure(crate::fn_info!(get_capture, 0), 7.0);
            let set_x = closure(crate::fn_info!(set_record, 1), undefined);
            js_object_literal_store_accessor((*root & POINTER_MASK) as *mut _, 0, get_x, undefined);
            js_object_literal_store_accessor((*root & POINTER_MASK) as *mut _, 0, undefined, set_x);
            let get_y = closure(crate::fn_info!(get_capture, 0), 9.0);
            js_object_literal_store_accessor((*root & POINTER_MASK) as *mut _, 1, get_y, undefined);
            crate::object::js_object_set_field(
                (*root & POINTER_MASK) as *mut _,
                2,
                crate::JSValue::from_bits(DATA),
            );

            // The verdict is the mark the sweep reads: enter the sweep (the gap
            // drain, the weak prunes and the sweep snapshot run in its first slice).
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
                let (slots, n) = crate::object::keys_array_dense_slots(list as *const _);
                for i in 0..n.min(3) {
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
            assert_eq!(get(obj, "x"), 7.0f64.to_bits(), "the merged getter runs");
            assert_eq!(get(obj, "y"), 9.0f64.to_bits(), "the getter-only key runs");
            assert_eq!(get(obj, "d"), DATA, "the data key reads back");
            crate::object::js_object_set_field_by_name(obj, key("x"), 5.0);
            assert_eq!(
                SET_SEEN.load(Ordering::SeqCst),
                5.0f64.to_bits(),
                "the setter runs"
            );
            let objv = crate::value::js_nanbox_pointer(obj as i64);
            let dx1 = crate::object::js_object_get_own_property_descriptor(objv, key_value("x"));
            let dx2 = crate::object::js_object_get_own_property_descriptor(objv, key_value("x"));
            let dx1 = (dx1.to_bits() & POINTER_MASK) as *const crate::object::ObjectHeader;
            let dx2 = (dx2.to_bits() & POINTER_MASK) as *const crate::object::ObjectHeader;
            assert_eq!(get(dx1, "enumerable"), crate::value::TAG_TRUE);
            assert_eq!(get(dx1, "configurable"), crate::value::TAG_TRUE);
            assert_eq!(get(dx1, "value"), crate::value::TAG_UNDEFINED);
            let (g, s) = (get(dx1, "get"), get(dx1, "set"));
            assert!(crate::JSValue::from_bits(g).is_pointer(), "x has a getter");
            assert!(crate::JSValue::from_bits(s).is_pointer(), "x has a setter");
            assert_ne!(g, s, "the getter and setter are distinct closures");
            assert_eq!(
                (g, s),
                (get(dx2, "get"), get(dx2, "set")),
                "get/set identity is stable"
            );
            let dy = crate::object::js_object_get_own_property_descriptor(objv, key_value("y"));
            let dy = (dy.to_bits() & POINTER_MASK) as *const crate::object::ObjectHeader;
            assert!(
                crate::JSValue::from_bits(get(dy, "get")).is_pointer(),
                "y has a getter"
            );
            assert_eq!(
                get(dy, "set"),
                crate::value::TAG_UNDEFINED,
                "y has no setter"
            );
            assert_eq!(get(dy, "enumerable"), crate::value::TAG_TRUE);
            let dd = crate::object::js_object_get_own_property_descriptor(objv, key_value("d"));
            let dd = (dd.to_bits() & POINTER_MASK) as *const crate::object::ObjectHeader;
            assert_eq!(get(dd, "value"), DATA);
            assert_eq!(get(dd, "writable"), crate::value::TAG_TRUE);
            drop(Box::from_raw(chain_root));
            true
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn a_post_remark_accessor_literal_keeps_its_published_key_list() {
    assert!(
        literal_birth_after_remark(false),
        "the shaded key list survived the full"
    );
}

#[test]
fn the_unshaded_twin_loses_the_key_list() {
    assert!(
        !literal_birth_after_remark(true),
        "without the stamp's SATB log and the read barrier the post-remark birth must lose its weakly held list"
    );
}
