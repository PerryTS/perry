//! What compiled code takes from a layout word alone when it stores an
//! optional key (perry-codegen `expr/family_slot.rs`): the slot is there, it
//! holds the hole while the key is absent, and an object that must not take
//! the plain store is on another word (`layout_desc::debug_assert_word_admits`).

use super::*;
use crate::object::layout_desc::perry_alloc_layout;

fn family() -> *const PerryLayoutDesc {
    std::ptr::addr_of!(CLASS_HOLEY)
}

unsafe fn has_optional_key(obj: *const ObjectHeader) -> bool {
    crate::object::key_view::object_may_have_holes(obj)
}

/// Freeze, seal, preventExtensions and a new [[Prototype]] move the object
/// off the family's word, so a store that compares it declines.
#[test]
fn integrity_and_a_new_prototype_leave_the_family_word() {
    let _global = crate::gc::global_side_table_test_lock();
    crate::gc::initialize_runtime_fixture();
    let ops: [(&str, extern "C" fn(f64) -> f64); 3] = [
        ("freeze", crate::object::js_object_freeze),
        ("seal", crate::object::js_object_seal),
        (
            "preventExtensions",
            crate::object::js_object_prevent_extensions,
        ),
    ];
    for (name, op) in ops {
        let scope = crate::gc::RuntimeHandleScope::new();
        unsafe {
            let obj = scope.root_raw_mut_ptr(perry_alloc_layout(family()));
            let word = obj.with_mut_ptr(|o: *mut ObjectHeader| (*o).parent_class_id);
            op(obj.with_mut_ptr(|o: *mut ObjectHeader| crate::js_nanbox_pointer(o as i64)));
            let after = obj.with_mut_ptr(|o: *mut ObjectHeader| (*o).parent_class_id);
            assert_ne!(after, word, "{name} must leave the family word");
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let obj = scope.root_raw_mut_ptr(perry_alloc_layout(family()));
        let word = obj.with_mut_ptr(|o: *mut ObjectHeader| (*o).parent_class_id);
        let proto = crate::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
        crate::object::js_object_set_prototype_of(
            obj.with_mut_ptr(|o: *mut ObjectHeader| crate::js_nanbox_pointer(o as i64)),
            proto,
        );
        let after = obj.with_mut_ptr(|o: *mut ObjectHeader| (*o).parent_class_id);
        assert_ne!(
            after, word,
            "a new [[Prototype]] must leave the family word"
        );
    }
}

/// The allocators that fill their slots with `undefined` never reach a layout
/// with an optional key, not even for the family's own key names, at birth or
/// once every key is added: their lists hold plain entries.
#[test]
fn undefined_filled_births_never_reach_a_layout_with_optional_keys() {
    let _global = crate::gc::global_side_table_test_lock();
    crate::gc::initialize_runtime_fixture();
    const NAMES: &[u8] = b"holes_a\0holes_b\0holes_c\0holes_d";
    const CLASS: u32 = 60896;
    let (names, len) = (NAMES.as_ptr(), NAMES.len() as u32);
    unsafe {
        let word = (*perry_alloc_layout(family())).parent_class_id;
        let check = |what: &str, obj: *mut ObjectHeader| {
            assert!(
                !has_optional_key(obj),
                "{what}: a layout with an optional key"
            );
            assert_ne!((*obj).parent_class_id, word, "{what}: the family's word");
        };
        check(
            "with_shape",
            crate::object::js_object_alloc_with_shape(0x6EE1, 4, names, len),
        );
        check(
            "class_with_keys",
            crate::object::js_object_alloc_class_with_keys(CLASS, 0, 4, names, len),
        );
        check(
            "class_dynamic_parent",
            crate::object::js_object_alloc_class_dynamic_parent(CLASS + 1, 4, names, len),
        );
        let keys = crate::object::js_build_class_keys_array(CLASS + 2, 4, names, len, 0);
        check(
            "class_inline_keys",
            crate::object::js_object_alloc_class_inline_keys(CLASS + 2, 0, 4, keys),
        );
        for (what, start) in [
            ("alloc", crate::object::js_object_alloc(0, 4)),
            ("alloc_fast", crate::object::js_object_alloc_fast(0, 0)),
            (
                "empty shape",
                crate::object::js_object_alloc_with_shape(0x6EE2, 0, names, 0),
            ),
        ] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let obj = scope.root_raw_mut_ptr(start);
            obj.with_mut_ptr(|o: *mut ObjectHeader| check(what, o));
            for key in [&H_A, &H_B, &H_C, &H_D] {
                obj.with_mut_ptr(|o: *mut ObjectHeader| {
                    js_object_set_field_by_name(o, key.string, 1.0)
                });
                obj.with_mut_ptr(|o: *mut ObjectHeader| check(what, o));
            }
        }
    }
}

/// The check itself: the family's word on an object that is too small, and on
/// one whose absent optional slots hold `undefined`.
#[test]
#[cfg(any(debug_assertions, feature = "shape-fact-audit"))]
fn the_word_check_refuses_a_short_or_undefined_filled_object() {
    let _global = crate::gc::global_side_table_test_lock();
    crate::gc::initialize_runtime_fixture();
    unsafe {
        let word = crate::codegen_abi::LayoutWord((*perry_alloc_layout(family())).parent_class_id);
        let check = |obj: *mut ObjectHeader| {
            crate::object::layout_desc::debug_assert_word_admits(obj, 0, word)
        };
        let undefined_filled = crate::object::js_object_alloc(0, 4);
        crate::test_support::expect_child_panic("of an absent key is no hole", || {
            check(undefined_filled)
        });
        let fields =
            crate::meta_slots_of!(crate::meta_obj_runtime_born!(undefined_filled)) as *mut u64;
        for i in 0..HOLEY::SLOT_COUNT {
            // GC_STORE_AUDIT(POINTER_FREE): a hole over `undefined` in the
            // test's own fresh object; neither word is a pointer.
            *fields.add(i) = crate::value::TAG_HOLE;
        }
        // Holes in every slot: admitted.
        check(undefined_filled);
        let short = short_object();
        crate::test_support::expect_child_panic("past the end of the object", || check(short));
    }
}

/// An object with the fewest inline slots there are, all holes.
#[cfg(debug_assertions)]
unsafe fn short_object() -> *mut ObjectHeader {
    let obj = crate::object::js_object_alloc(0, 0);
    let fields = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj)) as *mut u64;
    let capacity = crate::object::object_inline_capacity(obj);
    assert!(
        (capacity as usize) < HOLEY::SLOT_COUNT,
        "the floor covers the layout"
    );
    for i in 0..capacity as usize {
        // GC_STORE_AUDIT(POINTER_FREE): a hole into this test's fresh object.
        *fields.add(i) = crate::value::TAG_HOLE;
    }
    obj
}
