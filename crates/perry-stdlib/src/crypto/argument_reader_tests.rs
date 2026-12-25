//! Every reader of an argument returns its bytes or throws: an empty copy in
//! place of an error would be used like real bytes.
use super::*;
use perry_runtime::exception::catch_js_throw;
use perry_runtime::value::{js_ffi_arg_ptr, js_nanbox_pointer};

const KEY: &[u8] = b"16 bytes of key.";

fn text(bytes: &[u8]) -> f64 {
    unsafe { nanbox_str(js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)) }
}

fn secret_key_object() -> f64 {
    js_nanbox_pointer(unsafe { js_crypto_create_secret_key(text(KEY), nanbox_undefined()) } as i64)
}

fn crypto_key() -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let algorithm = scope.root_raw_mut_ptr(js_object_alloc(0, 2));
    unsafe {
        let cipher = scope.root_nanbox_f64(text(b"AES-CBC"));
        let name = js_string_from_bytes(b"name".as_ptr(), 4);
        js_object_set_field_by_name(algorithm.get_raw_mut_ptr(), name, cipher.get_nanbox_f64());
        let usages = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(1));
        let encrypt = text(b"encrypt");
        let usages = scope.root_raw_mut_ptr(perry_runtime::js_array_push_f64(
            usages.get_raw_mut_ptr(),
            encrypt,
        ));
        let format = scope.root_nanbox_f64(text(b"raw"));
        let data = scope.root_nanbox_f64(js_nanbox_pointer(alloc_buffer_from_slice(KEY) as i64));
        let promise = crate::webcrypto::js_webcrypto_import_key(
            format.get_nanbox_f64(),
            data.get_nanbox_f64(),
            js_nanbox_pointer(algorithm.get_raw_mut_ptr::<perry_runtime::ObjectHeader>() as i64),
            f64::from_bits(JSValue::bool(true).bits()),
            js_nanbox_pointer(usages.get_raw_mut_ptr::<perry_runtime::ArrayHeader>() as i64),
        );
        assert_eq!(perry_runtime::promise::js_promise_state(promise), 1);
        perry_runtime::promise::js_promise_result(promise)
    }
}

type Reader = (&'static str, unsafe fn(f64) -> Vec<u8>);

/// The readers of a boxed value.
const VALUES: [Reader; 3] = [
    ("argument_bytes", |v| unsafe { argument_bytes(v) }),
    ("encoded_argument_bytes", |v| unsafe {
        encoded_argument_bytes(v, Some(EncodingTag::Utf8)).to_vec()
    }),
    ("with_hash_update_bytes", |v| unsafe {
        with_hash_update_bytes(&[v], <[u8]>::to_vec)
    }),
];

/// The readers of an unboxed reference; their entries refuse a number.
const POINTERS: [Reader; 4] = [
    ("bytes_from_ptr", |v| unsafe {
        bytes_from_ptr(js_ffi_arg_ptr(v))
    }),
    ("utf8_bytes_from_ptr", |v| unsafe {
        utf8_bytes_from_ptr(js_ffi_arg_ptr(v))
    }),
    ("secret_bytes_from_ptr", |v| unsafe {
        secret_bytes_from_ptr(js_ffi_arg_ptr(v)).to_vec()
    }),
    ("name_bytes_from_ptr", |v| unsafe {
        name_bytes_from_ptr(js_ffi_arg_ptr(v))
    }),
];

#[test]
fn a_reader_returns_the_bytes_or_throws() {
    crate::test_runtime::initialize();
    for (reader, read) in VALUES.into_iter().chain(POINTERS) {
        let read = |value: f64| catch_js_throw(|| unsafe { read(value) });
        for value in [
            text(KEY),
            js_nanbox_pointer(unsafe { alloc_buffer_from_slice(KEY) } as i64),
        ] {
            assert_eq!(read(value).unwrap(), KEY, "{reader}");
        }
        for value in [text(b""), text(b"ab")] {
            assert!(read(value).unwrap().len() <= 2, "{reader}");
        }
        for (kind, value) in [
            ("object", js_nanbox_pointer(js_object_alloc(0, 0) as i64)),
            (
                "array",
                js_nanbox_pointer(perry_runtime::js_array_alloc(0) as i64),
            ),
            (
                "map",
                js_nanbox_pointer(perry_runtime::map::js_map_alloc(0) as i64),
            ),
        ] {
            assert!(read(value).is_err(), "{reader}, {kind}");
        }
        for (kind, value) in [
            ("KeyObject", secret_key_object()),
            ("CryptoKey", crypto_key()),
        ] {
            if let Ok(bytes) = read(value) {
                assert_eq!(bytes, KEY, "{reader}, {kind}");
            }
        }
    }
    for (reader, read) in VALUES {
        for value in [
            20.0,
            1e300,
            nanbox_undefined(),
            f64::from_bits(JSValue::null().bits()),
        ] {
            assert!(
                catch_js_throw(|| unsafe { read(value) }).is_err(),
                "{reader}, {:x}",
                value.to_bits()
            );
        }
    }
}

#[test]
fn a_check_for_bytes_knows_its_kinds() {
    use perry_runtime::validators::is_buffer_like;
    crate::test_runtime::initialize();
    let bytes = js_nanbox_pointer(unsafe { alloc_buffer_from_slice(KEY) } as i64);
    assert!(is_buffer_like(bytes));
    unsafe {
        js_crypto_timing_safe_equal(bytes, bytes);
        js_crypto_random_fill_sync(bytes, nanbox_undefined(), nanbox_undefined());
    }
    for value in [text(b"x"), text(KEY), 20.0, 1e300, nanbox_undefined()] {
        assert!(!is_buffer_like(value));
        let equal = catch_js_throw(|| unsafe { js_crypto_timing_safe_equal(value, bytes) });
        assert!(equal.is_err());
        let fill = catch_js_throw(|| {
            js_crypto_random_fill_sync(value, nanbox_undefined(), nanbox_undefined())
        });
        assert!(fill.is_err());
    }
}

#[test]
fn a_number_is_no_buffer_whatever_its_bits_are() {
    crate::test_runtime::initialize();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let bytes = scope.root_nanbox_f64(js_nanbox_pointer(
        unsafe { alloc_buffer_from_slice(KEY) } as i64
    ));
    let bytes = || bytes.get_nanbox_f64();
    let number = f64::from_bits(0x4010 << 48 | bytes().to_bits() & 0x0000_FFFF_FFFF_FFFF);
    assert_eq!(perry_runtime::buffer::object_address(number), None);
    assert!(!perry_runtime::validators::is_buffer_like(number));
    let undefined = nanbox_undefined();
    let calls: [&dyn Fn() -> f64; 3] = [
        &|| js_crypto_random_fill_sync(number, undefined, undefined),
        &|| unsafe { js_crypto_random_fill_async(number, undefined, undefined, undefined) },
        &|| unsafe { js_crypto_timing_safe_equal(number, bytes()) },
    ];
    for call in calls {
        assert!(catch_js_throw(call).is_err());
    }
    assert_eq!(unsafe { argument_bytes(bytes()) }, KEY);
}
