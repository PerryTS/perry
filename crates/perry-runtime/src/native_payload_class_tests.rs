use super::*;
use crate::native_class_ids as ids;
use crate::object::property_ops::{
    call_with_this_and_args, is_constructor_function, key_to_rust_string,
};
use crate::{ClosureHeader, js_nanbox_string};

extern "C" fn read(_: *const ClosureHeader, this: JsThis) -> f64 {
    require_brand(this, &FAMILY);
    17.0
}

fn function(name: &str) -> f64 {
    ordinary_function(
        name,
        crate::fn_info!(read, 0; with_declared(0), with_flags(closure::FN_STRICT)),
        0,
    )
}

static FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: ids::SQLITE_STATEMENT_ITERATOR,
    name: "Statement",
    constructor_export: None,
    constructor_length: 0,
    links_owner: false,
    install_prototype: |p| p.data("get", function("get"), true, true, true),
};

fn key(s: &str) -> f64 {
    js_nanbox_string(crate::string::js_string_from_str(s) as i64)
}

fn get(obj: f64, name: &str) -> f64 {
    unsafe { object::js_object_get_property_key(obj, key(name)) }
}

fn descriptor(obj: f64, name: &str) -> f64 {
    object::js_object_get_own_property_descriptor(obj, key(name))
}

fn text(value: f64) -> String {
    key_to_rust_string(value).unwrap()
}

fn expect_type_error(f: impl FnOnce() -> f64, message: &str) {
    let error = crate::exception::catch_js_throw(f).unwrap_err();
    assert_eq!(text(get(error, "name")), "TypeError");
    assert_eq!(text(get(error, "message")), message);
}

fn construct(f: f64) -> f64 {
    unsafe { object::js_new_function_construct(f, std::ptr::null(), 0) }
}

#[test]
fn private_families_have_disjoint_brands_and_prototype_slots() {
    let mut slots = std::collections::HashSet::new();
    for id in [
        ids::SQLITE_DATABASE_SYNC,
        ids::SQLITE_STATEMENT_SYNC,
        ids::SQLITE_STATEMENT_ITERATOR,
        ids::ASYNC_RESOURCE_LEGACY,
        ids::ASYNC_LOCAL_STORAGE_LEGACY,
    ] {
        assert!(ids::is_native_payload_class_id(id));
        assert!(ids::is_native_backed_class_id(id));
        assert!(slots.insert(slot_index(id)));
    }
}

#[test]
fn zero_length_method_is_constructable_and_checks_the_payload() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let proto = prototype_value(&FAMILY);
    let method = get(proto, "get");
    assert_eq!(get(method, "length"), 0.0);
    assert_eq!(text(get(method, "name")), "get");
    assert!(is_constructor_function(method));
    assert_eq!(
        text(get(descriptor(method, "prototype"), "writable")),
        "true"
    );
    let real = alloc(&FAMILY, (), 0, &[]);
    assert_eq!(call_with_this_and_args(method, real, &[]), 17.0);
    let forged = js_nanbox_pointer(object::js_object_alloc(0, 0) as i64);
    object::js_object_set_prototype_of(forged, proto);
    for receiver in [undefined(), forged] {
        expect_type_error(
            || call_with_this_and_args(method, receiver, &[]),
            "Illegal invocation",
        );
    }
    expect_type_error(|| construct(method), "Illegal invocation");
}
