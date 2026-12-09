//! #15932 review: `key in err` for an Error whose own builtin slot is absent
//! asks its prototype for presence only. With a Proxy prototype that is the
//! `has` trap; the `get` trap must not run (Node 26: `"message" in err` with
//! `has() { return true }` and `get() { return undefined }` is `true`, and
//! `get` is never called).
use super::*;

per_test_global! {
    static HAS_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static GET_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
}

extern "C" fn has_trap(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _target: f64,
    _key: f64,
) -> f64 {
    HAS_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    f64::from_bits(crate::value::TAG_TRUE)
}

extern "C" fn get_trap(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _target: f64,
    _key: f64,
    _receiver: f64,
) -> f64 {
    GET_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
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

#[test]
fn an_error_with_a_proxy_prototype_asks_the_has_trap() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::gc_init();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let handler = object();
    for (name, trap) in [
        (b"has".as_slice(), crate::fn_info!(has_trap, 2)),
        (b"get".as_slice(), crate::fn_info!(get_trap, 3)),
    ] {
        let trap =
            crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(trap, 0) as i64);
        crate::object::property_ops::reflect::js_reflect_set(handler, key(name), trap, handler);
    }
    let proxy = crate::proxy_hooks::proxy_new(object(), handler);
    let err = crate::value::js_nanbox_pointer(crate::error::js_error_new() as i64);
    crate::object::js_object_set_prototype_of(err, proxy);
    HAS_CALLS.store(0, std::sync::atomic::Ordering::SeqCst);
    GET_CALLS.store(0, std::sync::atomic::Ordering::SeqCst);
    let found = js_in_operator(err, key(b"message"));
    assert_eq!(
        found.to_bits(),
        crate::value::TAG_TRUE,
        "the has trap answers true"
    );
    assert_eq!(
        HAS_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "has runs once"
    );
    assert_eq!(
        GET_CALLS.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "get never runs"
    );
}
