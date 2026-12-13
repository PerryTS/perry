//! A runtime [[Get]] on a primitive VALUE reaches its wrapper prototype on
//! every pointer width: the value entry never hands a Boolean, BigInt or
//! Number to the receiver-handle entry, whose 32-bit word drops the tag.

use crate::value::{JSValue, TAG_TRUE};

fn key(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn is_function(value: f64) -> bool {
    let bits = value.to_bits();
    bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr((bits & crate::value::POINTER_MASK) as usize)
}

#[test]
fn a_primitive_base_reads_its_prototype_method() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_gc = crate::gc::GcSuppressScope::new();
    let global = crate::object::js_object_alloc(0, 0);
    crate::object::populate_global_this_builtins(global);
    let read = |base: f64, name: &str| super::get_slow::get_field_by_name_of_value(base, key(name));
    assert!(
        is_function(read(f64::from_bits(TAG_TRUE), "valueOf")),
        "true.valueOf"
    );
    // 0.1's low word is no address: the handle entry would dereference it.
    assert!(is_function(read(0.1, "toFixed")), "(0.1).toFixed");
    assert!(JSValue::from_bits(read(0.1, "missing").to_bits()).is_undefined());
}
