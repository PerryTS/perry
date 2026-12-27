//! A Symbol-keyed store that its receiver refuses throws in strict code only.

use super::*;

fn refused(receiver: f64, key: f64, strict: i32) -> bool {
    crate::exception::catch_thrown(|| unsafe {
        properties::set_symbol_property_with_strictness(receiver, key, 1.0, strict)
    })
    .is_err()
}

#[test]
fn a_new_symbol_on_a_non_extensible_receiver() {
    let _global = crate::gc::global_side_table_test_lock();
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(unsafe { constructors::js_symbol_new_empty() });
    let receivers = [
        crate::object::js_object_alloc(0, 0) as i64,
        crate::array::js_array_alloc(2) as i64,
        crate::map::js_map_alloc(4) as i64,
    ];
    for receiver in receivers {
        let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(receiver));
        crate::object::js_object_prevent_extensions(receiver.get_nanbox_f64());
        let (object, key) = (receiver.get_nanbox_f64(), key.get_nanbox_f64());
        assert!(refused(object, key, 1));
        assert!(!refused(object, key, 0));
        assert!(!unsafe { js_object_has_own_symbol_property(receiver.get_nanbox_f64(), key) });
    }
}

#[test]
fn an_existing_symbol_of_a_frozen_object() {
    let _global = crate::gc::global_side_table_test_lock();
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(unsafe { constructors::js_symbol_new_empty() });
    let object = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::object::js_object_alloc(0, 0) as i64,
    ));
    assert!(!refused(object.get_nanbox_f64(), key.get_nanbox_f64(), 1));
    crate::object::js_object_freeze(object.get_nanbox_f64());
    assert!(refused(object.get_nanbox_f64(), key.get_nanbox_f64(), 1));
}

#[test]
fn a_symbol_reads_a_numeric_key_from_its_prototype() {
    let _global = crate::gc::global_side_table_test_lock();
    let scope = crate::gc::RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_f64(crate::object::builtin_prototype_value("Symbol"));
    crate::value::js_dyn_index_set(prototype.get_nanbox_f64(), 3.0, 41.0);
    let symbol = unsafe { constructors::js_symbol_new_empty() };
    assert_eq!(crate::value::js_dyn_index_get(symbol, 3.0), 41.0);
    assert_eq!(
        crate::object::js_object_get_index_polymorphic(symbol.to_bits() as i64, 3.0),
        41.0
    );
}
