use super::*;
use crate::{closure, object, value::JSValue};

#[test]
fn copied_method_definition_survives_prototype_replacement() {
    const CID: u32 = 0x7e35;
    let key = b"handler";
    let info = super::tests::image_info();
    extern "C" fn raw(_: f64) -> f64 {
        0.0
    }
    unsafe {
        object::js_register_class_name(CID, b"SourceHolder".as_ptr(), 12);
        object::class_registry::js_register_class_method_with_entry(
            CID.into(),
            key.as_ptr(),
            key.len() as i64,
            raw as *const () as usize as i64,
            0,
            0,
            0,
            info as *const _ as usize as i64,
        );
    }
    assert_eq!(
        object::existing_class_method_body_code_v2(CID, "handler"),
        None
    );
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(object::class_decl_prototype_value(CID));
    assert_eq!(
        object::existing_class_method_body_code_v2(CID, "handler"),
        Some(raw as *const () as usize)
    );
    let instance = object::js_object_alloc(CID, 0);
    let handle = scope.root_nanbox_f64(object::native_module::js_class_method_snapshot_bind(
        crate::value::js_nanbox_pointer(instance as i64),
        key.as_ptr(),
        key.len(),
    ));
    let property = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let proto = JSValue::from_bits(proto.get_nanbox_u64()).as_pointer::<object::ObjectHeader>();
    object::js_object_set_field_by_name(proto.cast_mut(), property, 42.0);
    assert_eq!(
        object::existing_class_method_body_code_v2(CID, "handler"),
        None
    );
    let closure = JSValue::from_bits(handle.get_nanbox_u64()).as_pointer::<ClosureHeader>();
    assert_eq!(
        closure::get_valid_func_ptr(closure),
        closure::BOUND_METHOD_FUNC_PTR
    );
    assert_eq!(
        unsafe { object::runtime_function_body_code_v1(closure) },
        Some(raw as *const () as usize)
    );
    let result = unsafe {
        closure::body_call::call_value(handle.get_nanbox_f64(), closure::JsThis::UNDEFINED, &[])
    };
    assert!(JSValue::from_bits(result.to_bits()).is_undefined());
    let mut output = PerryFunctionDefinitionV1::default();
    let (mut module, mut name) = ([0; 18], [0; 11]);
    assert_eq!(
        unsafe {
            perry_function_definition_copy_v2(
                closure.cast(),
                &mut output,
                module.as_mut_ptr(),
                18,
                name.as_mut_ptr(),
                11,
            )
        },
        0
    );
    assert_eq!(output.character_position, 42);
    assert_eq!(&name, "handler😀".as_bytes());
}
