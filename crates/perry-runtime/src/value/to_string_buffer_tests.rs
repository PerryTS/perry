//! String conversion regressions for BufferHeader-backed values.

use super::*;

fn text(ptr: *const crate::string::StringHeader) -> String {
    unsafe { crate::object::has_own_helpers::str_from_string_header(ptr) }
        .expect("string conversion returns UTF-8")
        .to_string()
}

fn boxed(ptr: *mut crate::buffer::BufferHeader) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *const u8).bits())
}

fn with_printable_bytes(ptr: *mut crate::buffer::BufferHeader) -> f64 {
    unsafe {
        crate::buffer::bytes::no_gc(|scope| {
            crate::buffer::bytes::bytes_mut(crate::value::js_nanbox_pointer(ptr as i64), scope)
                .unwrap()
                .copy_from_slice(b"hi")
        });
    }
    boxed(ptr)
}

#[test]
fn array_buffer_backed_values_use_their_object_tags() {
    let ab = with_printable_bytes(crate::buffer::js_array_buffer_new(2));
    let sab = with_printable_bytes(crate::buffer::js_shared_array_buffer_new(2));
    let value = crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::DataView, b"hi");
    let dv = JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::buffer::BufferHeader>()
        .cast_mut();
    let dv = with_printable_bytes(dv);

    for (value, expected) in [
        (ab, "[object ArrayBuffer]"),
        (sab, "[object SharedArrayBuffer]"),
        (dv, "[object DataView]"),
    ] {
        assert_eq!(text(js_jsvalue_to_string(value)), expected);
        assert_eq!(text(js_jsvalue_to_string_method(value)), expected);
        assert_eq!(
            text(crate::buffer::js_value_to_string_with_encoding(value, 1)),
            expected
        );
    }

    let buffer = with_printable_bytes(crate::buffer::js_buffer_alloc(2, 0));
    assert_eq!(text(js_jsvalue_to_string(buffer)), "hi");
    assert_eq!(
        text(crate::buffer::js_value_to_string_with_encoding(buffer, 1)),
        "6869"
    );
}

/// A short string's payload is its text, not an address to read a buffer at.
#[test]
fn a_short_string_receiver_is_not_read_as_a_buffer() {
    let argument = f64::from_bits(JSValue::short_string_unchecked(b"hex").bits());
    for bytes in [&b""[..], b"a", b"txt", b"abcde"] {
        let value = f64::from_bits(JSValue::short_string_unchecked(bytes).bits());
        let expected = std::str::from_utf8(bytes).unwrap();
        assert_eq!(
            text(crate::buffer::js_value_to_string_with_encoding(value, 1)),
            expected
        );
        let result = crate::buffer::js_value_to_string_with_encoding_or_radix(value, 1, argument);
        assert_eq!(
            text(crate::value::js_get_string_pointer_unified(result) as *const _),
            expected
        );
    }
}

#[test]
fn buffer_dispatch_to_string_uses_object_tags_for_non_indexed_views() {
    use crate::buffer::BufferHeader;
    use crate::gc::RuntimeHandleScope;

    let scope = RuntimeHandleScope::new();
    let ab = scope.root_nanbox_f64(boxed(crate::buffer::js_array_buffer_new(2)));
    crate::buffer::bytes::no_gc(|scope| {
        // SAFETY: this test owns the rooted byte view and no other view can
        // access its bytes during this no-GC borrow.
        unsafe {
            crate::buffer::bytes::bytes_mut(
                crate::value::js_nanbox_pointer(ab.get_nanbox_f64().to_bits() as i64),
                scope,
            )
            .unwrap()
            .copy_from_slice(b"hi");
        }
    });

    let sab = scope.root_nanbox_f64(boxed(crate::buffer::js_shared_array_buffer_new(2)));
    crate::buffer::bytes::no_gc(|scope| {
        // SAFETY: this test owns the rooted shared view and no other thread
        // or view accesses its bytes during this no-GC borrow.
        unsafe {
            crate::buffer::bytes::bytes_mut(
                crate::value::js_nanbox_pointer(sab.get_nanbox_f64().to_bits() as i64),
                scope,
            )
            .unwrap()
            .copy_from_slice(b"hi");
        }
    });

    let value = crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::DataView, b"hi");
    let dv_ptr = JSValue::from_bits(value.to_bits())
        .as_pointer::<BufferHeader>()
        .cast_mut();
    let dv = scope.root_nanbox_f64(boxed(dv_ptr));

    let short_hex = scope.root_nanbox_f64(f64::from_bits(
        JSValue::short_string_unchecked(b"hex").bits(),
    ));
    let heap_hex = scope.root_nanbox_f64(f64::from_bits(
        JSValue::string_ptr(crate::string::js_string_from_bytes(b"hex".as_ptr(), 3)).bits(),
    ));

    // The short encoding and the literal both must be ignored for the three
    // non-indexed byte-family receivers.
    for (value, expected) in [
        (&ab, "[object ArrayBuffer]"),
        (&sab, "[object SharedArrayBuffer]"),
        (&dv, "[object DataView]"),
    ] {
        for encoding in [&short_hex, &heap_hex] {
            let current = value.get_nanbox_f64();
            let addr = JSValue::from_bits(current.to_bits()).as_pointer::<u8>() as usize;
            let argument = encoding.get_nanbox_f64();
            let result =
                unsafe { crate::object::dispatch_buffer_method(addr, "toString", &argument, 1) };
            let result = scope.root_nanbox_f64(result);
            assert_eq!(
                text(
                    crate::value::js_get_string_pointer_unified(result.get_nanbox_f64())
                        as *const _
                ),
                expected
            );
        }
    }

    // Control: Buffer.toString continues to consume the same short encoding.
    let buffer = scope.root_nanbox_f64(boxed(crate::buffer::js_buffer_alloc(2, 0)));
    crate::buffer::bytes::no_gc(|scope| {
        // SAFETY: this test owns the rooted Buffer and no other view can
        // access its bytes during this no-GC borrow.
        unsafe {
            crate::buffer::bytes::bytes_mut(
                crate::value::js_nanbox_pointer(buffer.get_nanbox_f64().to_bits() as i64),
                scope,
            )
            .unwrap()
            .copy_from_slice(b"hi");
        }
    });
    let current = buffer.get_nanbox_f64();
    let addr = JSValue::from_bits(current.to_bits()).as_pointer::<u8>() as usize;
    let argument = short_hex.get_nanbox_f64();
    let result = unsafe { crate::object::dispatch_buffer_method(addr, "toString", &argument, 1) };
    let result = scope.root_nanbox_f64(result);
    assert_eq!(
        text(crate::value::js_get_string_pointer_unified(result.get_nanbox_f64()) as *const _),
        "6869"
    );
}

/// `buf.toString(encoding)` decodes only while `toString` is the builtin of
/// `Buffer.prototype`: a buffer that holds its own `toString` or
/// `[[Prototype]]`, and a written `Buffer.prototype`, take the method call
/// (sabotage: `encoding_receiver` without `to_string_is_builtin`).
#[test]
fn a_buffer_with_to_string_replaced_makes_the_method_call() {
    use crate::object::builtin_prototype_value;
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            crate::object::js_get_global_this();
            let scope = crate::gc::RuntimeHandleScope::new();
            let make = || {
                scope.root_nanbox_f64(with_printable_bytes(crate::buffer::js_buffer_alloc(2, 0)))
            };
            let key = || crate::string::js_string_from_bytes(b"toString".as_ptr(), 8) as *const _;
            let object = |v: f64| {
                (v.to_bits() & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader
            };
            let hex = f64::from_bits(JSValue::short_string_unchecked(b"hex").bits());
            // `Some(text)` when the bytes were decoded, `None` when the call threw
            // because the member found is no function.
            let decoded = |buffer: f64| {
                crate::exception::catch_js_throw(|| {
                    let r =
                        crate::buffer::js_value_to_string_with_encoding_or_radix(buffer, 1, hex);
                    text(crate::value::js_get_string_pointer_unified(r) as *const _)
                })
                .ok()
            };
            let (plain, own, bagged) = (make(), make(), make());
            let write = |target: f64| {
                crate::object::js_object_set_field_by_name(object(target), key(), 1.0)
            };
            write(own.get_nanbox_f64());
            crate::object::js_object_set_field_by_name(
                object(bagged.get_nanbox_f64()),
                crate::string::js_string_from_bytes(b"extra".as_ptr(), 5),
                1.0,
            );
            assert_eq!(decoded(plain.get_nanbox_f64()).as_deref(), Some("6869"));
            assert_eq!(decoded(bagged.get_nanbox_f64()).as_deref(), Some("6869"));
            assert_eq!(decoded(own.get_nanbox_f64()), None, "own toString");
            write(builtin_prototype_value("Buffer"));
            assert_eq!(decoded(plain.get_nanbox_f64()), None, "Buffer.prototype");
        })
        .unwrap()
        .join()
        .unwrap();
}
