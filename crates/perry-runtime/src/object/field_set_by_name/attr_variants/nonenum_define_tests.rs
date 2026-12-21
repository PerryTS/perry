//! `super(message)` into an Error-family parent installs `message` with
//! CreateNonEnumerableDataPropertyOrThrow (#16411): an inherited `message`
//! setter never runs, and the instance owns a writable, non-enumerable,
//! configurable data property.
use super::*;

per_test_global! {
    static SET_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
}

extern "C" fn message_setter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    SET_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn key(name: &[u8]) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ) as i64)
}

fn object() -> f64 {
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64)
}

fn set(obj: f64, name: &[u8], value: f64) {
    crate::object::property_ops::reflect::js_reflect_set(obj, key(name), value, obj);
}

fn get(obj: f64, name: &[u8]) -> f64 {
    crate::object::property_ops::reflect::js_reflect_get(obj, key(name), obj)
}

#[test]
fn an_inherited_message_setter_does_not_run() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::gc_init();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let proto = object();
    let setter = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
        crate::fn_info!(message_setter, 1),
        0,
    ) as i64);
    let bag = object();
    set(bag, b"set", setter);
    set(bag, b"configurable", f64::from_bits(crate::value::TAG_TRUE));
    crate::object::js_object_define_property(proto, key(b"message"), bag);
    let instance = object();
    crate::object::js_object_set_prototype_of(instance, proto);
    SET_CALLS.store(0, std::sync::atomic::Ordering::SeqCst);

    let message_key = crate::string::js_string_from_bytes(b"message".as_ptr(), 7);
    js_object_set_field_by_name_nonenum(
        crate::value::js_nanbox_get_pointer(instance) as *mut ObjectHeader,
        message_key,
        5.0,
    );

    assert_eq!(
        SET_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "setter never runs"
    );
    assert_eq!(
        crate::object::js_object_has_own(instance, key(b"message")).to_bits(),
        crate::value::TAG_TRUE,
        "message is an own property"
    );
    let desc = crate::object::js_object_get_own_property_descriptor(instance, key(b"message"));
    assert_eq!(get(desc, b"value"), 5.0);
    for (field, expected) in [
        (b"writable".as_slice(), crate::value::TAG_TRUE),
        (b"enumerable".as_slice(), crate::value::TAG_FALSE),
        (b"configurable".as_slice(), crate::value::TAG_TRUE),
    ] {
        assert_eq!(
            get(desc, field).to_bits(),
            expected,
            "{}",
            String::from_utf8_lossy(field)
        );
    }
}
