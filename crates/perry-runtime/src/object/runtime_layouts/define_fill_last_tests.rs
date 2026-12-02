use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

unsafe fn define_data(receiver: &RuntimeHandle<'_>, key: &StaticAtom, value: f64, plain: bool) {
    let scope = RuntimeHandleScope::new();
    let bag = scope.root_raw_mut_ptr(js_object_alloc_null_proto(0, 0));
    let set = |name, value| {
        let field = crate::string::intern_ascii_literal(name);
        bag.with_mut_ptr(|obj| js_object_set_field_by_name(obj, field, value));
    };
    set(b"value", value);
    if plain {
        for name in [b"writable".as_slice(), b"enumerable", b"configurable"] {
            set(name, f64::from_bits(TRUE));
        }
    }
    js_object_define_property(
        receiver.get_nanbox_f64(),
        crate::js_nanbox_string(key.string as i64),
        crate::js_nanbox_pointer(bag.get_raw_mut_ptr::<ObjectHeader>() as i64),
    );
}

unsafe fn descriptor(receiver: &RuntimeHandle<'_>, key: &StaticAtom) -> (f64, bool, bool, bool) {
    let scope = RuntimeHandleScope::new();
    let bag = scope.root_nanbox_f64(js_object_get_own_property_descriptor(
        receiver.get_nanbox_f64(),
        crate::js_nanbox_string(key.string as i64),
    ));
    assert_ne!(bag.get_nanbox_u64(), crate::value::TAG_UNDEFINED);
    let read = |name| {
        let field = crate::string::intern_ascii_literal(name);
        js_object_get_field_by_name_f64(
            (bag.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut ObjectHeader,
            field,
        )
    };
    let flag = |name| match read(name).to_bits() {
        TRUE => true,
        crate::value::TAG_FALSE => false,
        _ => panic!("missing descriptor flag"),
    };
    (
        read(b"value"),
        flag(b"writable"),
        flag(b"enumerable"),
        flag(b"configurable"),
    )
}

unsafe fn own_names(receiver: &RuntimeHandle<'_>) -> Vec<String> {
    names(array_of(crate::proxy::js_reflect_own_keys(
        receiver.get_nanbox_f64(),
    )))
}

#[test]
fn plain_definition_moves_the_key_last_and_delete_then_define_appends_it_again() {
    crate::gc::initialize_runtime_fixture();
    let scope = RuntimeHandleScope::new();
    unsafe {
        let object = born(HOLEY_PERMUTED::desc(), &scope);
        let receiver = scope.root_nanbox_f64(crate::js_nanbox_pointer(
            object.get_raw_mut_ptr::<ObjectHeader>() as i64,
        ));
        define_data(&receiver, &H_A, 1.0, true);
        object.with_const_ptr(|obj: *const ObjectHeader| {
            assert_ne!((*obj).parent_class_id, HOLEY_PERMUTED::WORD);
            assert!(!crate::object::overflow::has_overflow(obj));
            let keys = object_keys(obj);
            assert_eq!(keys.storage_slot(keys.count() - 1), 3);
        });
        assert_eq!(own_names(&receiver), ["holes_b", "holes_d", "holes_a"]);
        assert_eq!(descriptor(&receiver, &H_A), (1.0, true, true, true));
        define_data(&receiver, &H_C, 3.0, true);
        assert_eq!(
            own_names(&receiver),
            ["holes_b", "holes_d", "holes_a", "holes_c"]
        );
        assert_eq!(
            js_object_delete_dynamic_value(
                receiver.get_nanbox_f64(),
                crate::js_nanbox_string(H_A.string as i64)
            ),
            1
        );
        assert_eq!(own_names(&receiver), ["holes_b", "holes_d", "holes_c"]);
        define_data(&receiver, &H_A, 5.0, true);
        assert_eq!(
            own_names(&receiver),
            ["holes_b", "holes_d", "holes_c", "holes_a"]
        );
        assert_eq!(descriptor(&receiver, &H_A), (5.0, true, true, true));
    }
}

#[test]
fn non_default_definition_moves_last_only_when_the_slot_carries_its_attributes() {
    crate::gc::initialize_runtime_fixture();
    for (layout, matches) in [(DEFINED_HOLE::desc(), true), (HOLEY::desc(), false)] {
        let scope = RuntimeHandleScope::new();
        unsafe {
            let object = if matches {
                scope.root_raw_mut_ptr(crate::object::layout_desc::perry_alloc_layout(layout))
            } else {
                born(layout, &scope)
            };
            let receiver = scope.root_nanbox_f64(crate::js_nanbox_pointer(
                object.get_raw_mut_ptr::<ObjectHeader>() as i64,
            ));
            let (key, visible) = if matches {
                object.with_mut_ptr(|obj| js_object_set_field_by_name(obj, H_C.string, 3.0));
                (&H_B, vec!["holes_a", "holes_c"])
            } else {
                (&H_A, vec!["holes_b", "holes_d"])
            };
            define_data(&receiver, key, 9.0, false);
            object.with_const_ptr(|obj: *const ObjectHeader| {
                assert_eq!(crate::object::overflow::has_overflow(obj), !matches);
            });
            assert_eq!(descriptor(&receiver, key), (9.0, false, false, false));
            assert_eq!(
                names(js_object_keys_value(receiver.get_nanbox_f64())),
                visible
            );
            let mut all = visible;
            all.push(if matches { "holes_b" } else { "holes_a" });
            assert_eq!(own_names(&receiver), all);
        }
    }
}

#[test]
fn out_of_order_class_field_returns_the_stored_value_on_the_sibling() {
    crate::gc::initialize_runtime_fixture();
    let scope = RuntimeHandleScope::new();
    unsafe {
        let object = born(std::ptr::addr_of!(CLASS_HOLEY), &scope);
        let value = scope.root_raw_mut_ptr(js_object_alloc_null_proto(0, 0));
        let result = js_class_field_add(
            crate::js_nanbox_pointer(object.get_raw_mut_ptr::<ObjectHeader>() as i64),
            crate::js_nanbox_string(H_A.string as i64),
            crate::js_nanbox_pointer(value.get_raw_mut_ptr::<ObjectHeader>() as i64),
        );
        assert_eq!(
            result.to_bits(),
            crate::js_nanbox_pointer(value.get_raw_mut_ptr::<ObjectHeader>() as i64).to_bits()
        );
        object.with_mut_ptr(|obj: *mut ObjectHeader| {
            assert_ne!(
                (*obj).parent_class_id,
                (*std::ptr::addr_of!(CLASS_HOLEY)).layout_id
            );
            assert!(!crate::object::overflow::has_overflow(obj));
            assert_eq!(get(obj, &H_A), result.to_bits());
        });
    }
}
