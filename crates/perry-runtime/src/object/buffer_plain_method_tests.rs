//! `try_plain_buffer_method`: which receivers and names skip the generic
//! method-call probes. A miss (`None`) is always safe; a hit must be exactly
//! what `[[Get]](buf, name)` would call.
use super::try_plain_buffer_method;
use crate::typedarray::{KIND_UINT8, js_typed_array_new};
use crate::value::JSValue;

fn boxed<T>(ptr: *mut T) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *mut u8).bits())
}

fn call(recv: f64, name: &str, args: &[f64]) -> Option<f64> {
    let key = super::MethodKey::bytes(name.as_bytes());
    unsafe { try_plain_buffer_method(recv, &key, name, args.as_ptr(), args.len()) }
}

#[test]
fn a_plain_buffer_and_its_views_dispatch_builtin_members() {
    let buf = boxed(crate::buffer::js_buffer_alloc(16, 0));
    assert_eq!(call(buf, "writeUInt8", &[7.0, 2.0]), Some(3.0));
    assert_eq!(call(buf, "readUInt8", &[2.0]), Some(7.0));
    let view = call(buf, "subarray", &[1.0, 4.0]).expect("subarray of a plain Buffer");
    assert_eq!(call(view, "readUInt8", &[1.0]), Some(7.0));
}

#[test]
fn search_reads_a_non_finite_end_apart_from_the_byte_offset() {
    let buf = boxed(crate::buffer::js_buffer_alloc(4, 7));
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    for (end, first, last) in [
        (f64::NAN, -1.0, -1.0),
        (f64::NEG_INFINITY, -1.0, -1.0),
        (f64::INFINITY, 0.0, 3.0),
    ] {
        assert_eq!(call(buf, "indexOf", &[7.0, 0.0, end]), Some(first));
        assert_eq!(call(buf, "lastIndexOf", &[7.0, undefined, end]), Some(last));
    }
    assert_eq!(call(buf, "lastIndexOf", &[7.0, f64::INFINITY]), Some(3.0));
    assert_eq!(call(buf, "indexOf", &[7.0, 0.0, f64::MAX]), Some(0.0));
}

#[test]
fn names_that_are_not_builtin_buffer_members_decline() {
    let buf = boxed(crate::buffer::js_buffer_alloc(4, 0));
    for name in [
        "hasOwnProperty",
        "propertyIsEnumerable",
        "myExtra",
        "",
        "#<perry:private-member:x>",
    ] {
        assert_eq!(call(buf, name, &[]), None, "{name}");
    }
}

#[test]
fn an_own_property_or_a_relinked_prototype_declines() {
    let own = crate::buffer::js_buffer_alloc(4, 0);
    unsafe { crate::buffer::store::bag_set(own as usize, b"unrelated", 1.0, false) };
    assert_eq!(call(boxed(own), "readUInt8", &[0.0]), None);

    let relinked = crate::buffer::js_buffer_alloc(4, 0);
    let proto = boxed(crate::object::js_object_alloc(0, 0));
    unsafe {
        crate::buffer::store::bag_set(
            relinked as usize,
            crate::buffer::store::PROTOTYPE_KEY,
            proto,
            true,
        )
    };
    assert_eq!(call(boxed(relinked), "toString", &[]), None);
}

#[test]
fn other_receivers_decline() {
    let u8 = boxed(crate::buffer::js_uint8array_alloc(4));
    assert_eq!(call(u8, "subarray", &[0.0, 1.0]), None);
    assert_eq!(call(u8, "readUInt8", &[0.0]), None);
    let typed = boxed(js_typed_array_new(KIND_UINT8 as i32, 4.0));
    assert_eq!(call(typed, "subarray", &[0.0, 1.0]), None);
    let object = boxed(crate::object::js_object_alloc(0, 0));
    assert_eq!(call(object, "toString", &[]), None);
    for value in [
        1.5,
        f64::from_bits(crate::value::TAG_UNDEFINED),
        f64::from_bits(crate::value::TAG_NULL),
    ] {
        assert_eq!(call(value, "toString", &[]), None);
    }
}
