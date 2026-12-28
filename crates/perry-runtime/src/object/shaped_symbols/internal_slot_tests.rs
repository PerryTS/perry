//! Internal slots defined with [`super::define_internal_slots`] are the first
//! storage slots of the object and no property: keys, names, symbols and JSON
//! show none, and program properties added later (inline and past the inline
//! slots) take slots after them, so a by-index read still finds the state.

use super::*;
use crate::value::{js_nanbox_pointer, js_nanbox_string};

/// A class id no runtime family uses (scripts/check/class_id_collisions.py scans
/// non-test code only).
const TEST_CLASS_ID: u32 = 0xFFFF_7E51;

fn json(value: f64) -> String {
    // SAFETY: a value of a live test object.
    let text = unsafe { crate::json::js_json_stringify(value, 0) };
    crate::validators::received::read_js_string_pub(js_nanbox_string(text as i64))
}

fn names(obj: *mut ObjectHeader) -> String {
    let boxed = js_nanbox_pointer(obj as i64);
    let names = json(crate::object::js_object_get_own_property_names(boxed));
    // Reflect.ownKeys lists symbol keys too: a private key is none of them.
    let own_keys = crate::proxy::js_reflect_own_keys(boxed);
    let count =
        crate::array::js_array_length(crate::value::js_nanbox_get_pointer(own_keys) as *mut _);
    format!("{names} {count} {}", json(boxed))
}

fn set_named(obj: *mut ObjectHeader, name: &str, value: f64) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_set_field_by_name(obj, key, value);
}

#[test]
fn internal_slots_are_the_first_storage_slots_and_no_property() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _ = crate::state::state();
    let slots: [&'static super::super::layout_desc::StaticAtom; 3] = [
        &super::super::runtime_layouts::NP_SYMBOL_UNDERLYING_ITERATOR,
        &super::super::runtime_layouts::NP_SYMBOL_HELPER_COUNTER,
        &super::super::runtime_layouts::NP_SYMBOL_GENERATOR_STATE,
    ];
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(js_object_alloc(TEST_CLASS_ID, slots.len() as u32));
    define_internal_slots(&obj, &slots);
    let ptr = || obj.get_raw_mut_ptr::<ObjectHeader>();
    for i in 0..3 {
        js_object_set_field(ptr(), i, JSValue::number(100.0 + i as f64));
    }
    assert_eq!(names(ptr()), "[] 0 {}");

    // A program key takes the slot after the internal ones, also past the
    // inline slots, and a program symbol is listed while the private ones
    // are not.
    for i in 0..40 {
        set_named(ptr(), &format!("k{i}"), i as f64);
    }
    for i in 0..3 {
        assert_eq!(
            js_object_get_field(ptr(), i).to_number(),
            100.0 + i as f64,
            "slot {i}"
        );
    }
    let listed = names(ptr());
    assert!(listed.starts_with("[\"k0\",\"k1\","), "{listed}");
    assert!(listed.contains("] 40 {\"k0\":0,"), "{listed}");
    let k0 = crate::string::js_string_from_bytes(b"k0".as_ptr(), 2);
    assert_eq!(
        crate::object::js_object_get_field_by_name(ptr(), k0).to_number(),
        0.0
    );

    // By-index writes of the state leave the program keys alone.
    js_object_set_field(ptr(), 1, JSValue::number(7.0));
    assert_eq!(
        crate::object::js_object_get_field_by_name(ptr(), k0).to_number(),
        0.0
    );
    assert_eq!(js_object_get_field(ptr(), 1).to_number(), 7.0);
}
