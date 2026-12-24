//! A method call whose member is missing throws a TypeError for every receiver,
//! also a Proxy (whose read gave `undefined`, and so did the call) and a name
//! that is no valid UTF-8.
use super::*;

fn new_object() -> f64 {
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64)
}

fn string(bytes: &[u8]) -> f64 {
    let s = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    f64::from_bits(JSValue::string_ptr(s).bits())
}

fn throws(call: impl FnOnce() -> f64) -> bool {
    crate::exception::catch_js_throw(call).is_err()
}

#[test]
fn a_missing_member_is_a_type_error_through_every_entry() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    crate::object::js_get_global_this();
    let object = new_object();
    let proxy = crate::proxy_hooks::proxy_new(new_object(), new_object());
    assert_eq!(crate::proxy_hooks::proxy_is_proxy(proxy), 1);
    let none = std::ptr::null::<f64>();
    for receiver in [object, proxy] {
        for name in [b"nope".as_slice(), b"\xED\xA0\x80"] {
            // SAFETY: the name bytes and the receivers outlive the calls.
            unsafe {
                assert!(throws(|| js_native_call_method(
                    receiver,
                    name.as_ptr().cast(),
                    name.len(),
                    none,
                    0
                )));
                let key = string(name);
                assert!(throws(|| js_native_call_method_value(
                    receiver, key, none, 0
                )));
                assert!(throws(|| js_native_call_method_value_apply(
                    receiver, key, 0
                )));
            }
        }
    }
    // SAFETY: as above; a Proxy's numeric read is its whole `[[Get]]`.
    assert!(throws(|| unsafe {
        js_native_call_method_value(proxy, 7.0, none, 0)
    }));
}
