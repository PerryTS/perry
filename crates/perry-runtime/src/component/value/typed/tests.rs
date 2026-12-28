use super::*;
use crate::{component, value::js_nanbox_pointer};

extern "C-unwind" fn getter(
    closure: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
    let throws = crate::closure::js_closure_get_capture_f64(closure, 1) == 1.0;
    crate::gc::gc_collect_minor();
    if throws {
        crate::exception::test_throw(value.get_nanbox_f64());
    }
    value.get_nanbox_f64()
}

fn accessor(object: f64, key: &[u8], value: f64, throws: bool) {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let value = scope.root_nanbox_f64(value);
    let function = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(unwind getter, 0),
        2,
    ));
    crate::closure::js_closure_set_capture_f64(
        function.get_raw_mut_ptr(),
        0,
        value.get_nanbox_f64(),
    );
    crate::closure::js_closure_set_capture_f64(
        function.get_raw_mut_ptr(),
        1,
        if throws { 1.0 } else { 0.0 },
    );
    let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
        key.as_ptr(),
        key.len() as u32,
    ));
    crate::object::js_object_define_getter(
        object.get_nanbox_f64(),
        crate::value::js_nanbox_string(
            key.get_raw_const_ptr::<crate::string::StringHeader>() as i64
        ),
        js_nanbox_pointer(function.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64),
    );
}
