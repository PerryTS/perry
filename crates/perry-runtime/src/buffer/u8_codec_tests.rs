//! The base64/hex methods of `Uint8Array` refuse an argument of the wrong
//! type by its tag, read their options in order, and look the receiver up
//! only after the option getters ran.

use super::u8_codec::*;
use crate::error::{ERROR_KIND_TYPE_ERROR, ErrorHeader};
use crate::gc::RuntimeHandleScope;
use crate::value::{JSValue, TAG_UNDEFINED, js_nanbox_pointer, js_nanbox_string};

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

fn assert_type_error<R>(what: &str, f: impl FnOnce() -> R) {
    let caught = match crate::exception::catch_thrown(f) {
        Ok(_) => panic!("{what}: returned"),
        Err(caught) => caught,
    };
    let addr = crate::value::js_nanbox_get_pointer(caught.value()) as usize;
    unsafe {
        assert!(crate::error::ptr_is_native_error(addr), "{what}");
        assert_eq!(
            (*(addr as *const ErrorHeader)).error_kind,
            ERROR_KIND_TYPE_ERROR,
            "{what}"
        );
    }
}

fn heap_string(text: &str) -> f64 {
    js_nanbox_string(crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64)
}

fn bytes_of(value: f64) -> Vec<u8> {
    super::bytes::no_gc(|scope| {
        super::bytes::bytes(value, scope)
            .expect("live bytes")
            .to_vec()
    })
}

fn bag(fields: &[(&str, f64)]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let values: crate::gc::RootedSlice<'_> = fields
        .iter()
        .map(|(_, v)| scope.root_nanbox_f64(*v))
        .collect();
    let object = scope
        .root_nanbox_f64(js_nanbox_pointer(
            crate::object::js_object_alloc(0, fields.len() as u32) as i64,
        ));
    for ((name, _), value) in fields.iter().zip(&values) {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let object = crate::value::js_nanbox_get_pointer(object.get_nanbox_f64());
        crate::object::js_object_set_field_by_name(
            object as *mut crate::object::ObjectHeader,
            key,
            value.get_nanbox_f64(),
        );
    }
    object.get_nanbox_f64()
}

#[test]
fn text_that_is_not_a_string_is_a_type_error() {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(js_nanbox_pointer(super::js_uint8array_alloc(4) as i64));
    let object = scope.root_nanbox_f64(bag(&[]));
    let array = scope.root_nanbox_f64(js_nanbox_pointer(crate::array::js_array_alloc(1) as i64));
    let values = [
        ("undefined", UNDEFINED),
        ("null", f64::from_bits(crate::value::TAG_NULL)),
        ("true", f64::from_bits(JSValue::bool(true).bits())),
        ("zero", 0.0),
        ("five", 5.0),
        ("nan", f64::NAN),
        ("negative", -1.0),
        // A denormal: its bits look like a small address.
        ("tiny", f64::from_bits(0x2f_0000_1000)),
        ("int32", f64::from_bits(0x7FFE_0000_0000_0005)),
        ("object", object.get_nanbox_f64()),
        ("array", array.get_nanbox_f64()),
        ("bytes", receiver.get_nanbox_f64()),
    ];
    for (what, value) in values {
        let bits = value.to_bits() as i64;
        let addr = || crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64());
        assert_type_error(what, || js_u8_from_base64(bits, UNDEFINED));
        assert_type_error(what, || js_u8_from_hex(bits));
        assert_type_error(what, || js_u8_set_from_base64(addr(), bits, UNDEFINED));
        assert_type_error(what, || js_u8_set_from_hex(addr(), bits));
    }
    assert_eq!(bytes_of(receiver.get_nanbox_f64()), [0; 4]);
}

#[test]
fn heap_and_inline_strings_decode_into_a_uint8array() {
    let inline = f64::from_bits(JSValue::try_short_string(b"00ff").expect("inline").bits());
    for text in [heap_string("00ff"), inline] {
        let out = js_u8_from_hex(text.to_bits() as i64) as usize;
        assert!(super::is_uint8array_buffer(out));
        assert_eq!(bytes_of(js_nanbox_pointer(out as i64)), [0, 255]);
    }
    let out = js_u8_from_base64(heap_string("AP8Q").to_bits() as i64, UNDEFINED) as usize;
    assert!(super::is_uint8array_buffer(out));
    assert_eq!(bytes_of(js_nanbox_pointer(out as i64)), [0, 255, 16]);
}

#[test]
fn options_are_undefined_or_an_object_with_known_names() {
    let scope = RuntimeHandleScope::new();
    let text = scope.root_nanbox_f64(heap_string("-_-_"));
    let decode = |options: f64| js_u8_from_base64(text.get_nanbox_f64().to_bits() as i64, options);
    for (what, options) in [
        ("null", f64::from_bits(crate::value::TAG_NULL)),
        ("number", 5.0),
        ("string", heap_string("base64url")),
    ] {
        assert_type_error(what, || decode(options));
    }
    assert_type_error("alphabet number", || decode(bag(&[("alphabet", 5.0)])));
    assert_type_error("alphabet name", || {
        decode(bag(&[("alphabet", heap_string("base32"))]))
    });
    assert_type_error("last chunk", || {
        decode(bag(&[
            ("alphabet", heap_string("base64url")),
            ("lastChunkHandling", heap_string("lax")),
        ]))
    });
    let out = decode(bag(&[("alphabet", heap_string("base64url"))]));
    assert_eq!(bytes_of(js_nanbox_pointer(out as i64)), [251, 255, 191]);
}
