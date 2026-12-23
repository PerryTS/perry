//! #17242: a generator function's own `prototype` wins over the
//! `prototype` of its recorded [[Prototype]], `%GeneratorFunction.prototype%`
//! (whose own `prototype` is `%GeneratorPrototype%` itself).

extern "C" fn body(_closure: *const super::ClosureHeader, _this: super::JsThis) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn key(name: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ) as i64)
}

fn check(alloc: impl FnOnce() -> *mut super::ClosureHeader) {
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = crate::gc::RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(alloc() as i64));
    let addr = || crate::value::js_nanbox_get_pointer(function.get_nanbox_f64()) as usize;
    let kind = scope.root_nanbox_f64(
        crate::object::generator_function_proto_of(addr()).expect("a generator kind prototype"),
    );
    // Record the link, as a compiled method's birth does.
    crate::object::js_object_set_prototype_of(function.get_nanbox_f64(), kind.get_nanbox_f64());
    let shared = scope.root_nanbox_f64(crate::proxy::js_reflect_get(
        kind.get_nanbox_f64(),
        key("prototype"),
        kind.get_nanbox_f64(),
    ));
    let read = scope.root_nanbox_f64(super::closure_get_dynamic_prop(addr(), "prototype"));
    assert_ne!(
        read.get_nanbox_u64(),
        shared.get_nanbox_u64(),
        "the read is the function's own prototype, not the kind's shared one"
    );
    assert_eq!(
        crate::object::js_object_get_prototype_of(read.get_nanbox_f64()).to_bits(),
        shared.get_nanbox_u64(),
        "the own prototype inherits from the kind's shared prototype"
    );
    let again = super::closure_get_dynamic_prop(addr(), "prototype");
    assert_eq!(again.to_bits(), read.get_nanbox_u64(), "one own prototype");
}

#[test]
fn a_generator_with_a_recorded_parent_reads_its_own_prototype() {
    check(|| super::js_closure_alloc(crate::fn_info!(body, 0; with_flags(super::FN_GENERATOR)), 0));
}

#[test]
fn an_async_generator_with_a_recorded_parent_reads_its_own_prototype() {
    check(|| {
        super::js_closure_alloc(
            crate::fn_info!(body, 0; with_flags(super::FN_GENERATOR | super::FN_ASYNC | super::FN_ASYNC_GENERATOR)),
            0,
        )
    });
}

/// `C.#g` is the declared function, not a stub that calls it by name (#17593).
#[test]
fn a_private_static_generator_value_is_its_declared_function() {
    const CLASS_ID: u32 = 0x0075_9300;
    let name = b"#g";
    let info = crate::fn_info!(body, 0; with_flags(super::FN_GENERATOR));
    unsafe {
        use crate::object::parent_static as statics;
        crate::object::js_register_class_id(CLASS_ID);
        let (id, len) = (i64::from(CLASS_ID), name.len() as i64);
        statics::js_register_class_static_method(
            id,
            name.as_ptr(),
            len,
            body as *const () as i64,
            0,
            0,
        );
        statics::js_register_class_static_method_entry(id, name.as_ptr(), len, info as i64);
    }
    let value = || {
        let class = crate::object::class_value::class_value(CLASS_ID);
        crate::object::native_module::class_private_static_method_value_for_name(
            CLASS_ID, "#g", class,
        )
    };
    check(|| {
        let function = crate::value::js_nanbox_get_pointer(value()) as *mut super::ClosureHeader;
        assert_eq!(unsafe { (*function).info }, info);
        function
    });
    assert_eq!(value().to_bits(), value().to_bits(), "one function object");
}
