//! NaN-boxed JS value ⇄ Rust conversion helpers.
//!
//! Split out of `lib.rs` to keep that file under the 2000-line size gate.
//! These are the pure value-extraction utilities the FFI entry points use to
//! read host/port/option fields off JS option objects, turn a `socket.write`
//! argument into wire bytes. Every symbol stays `pub(crate)` and is
//! re-exported from the crate root (`pub(crate) use jsvalue::*;`), so the
//! existing `crate::<fn>` call sites in `lib.rs` and the sibling modules
//! (`tls`, `classes`, `ip`, `lifecycle`, `option_setters`) are unchanged.

use perry_ffi::{BufferHeader, JsString, JsValue, ObjectHeader, StringHeader, read_string};

pub(crate) unsafe fn string_from_header_i64(ptr: i64) -> Option<String> {
    unsafe {
        let p = ptr as usize;
        // Small-handle cutoff: a POINTER-tagged payload below RECEIVER_HANDLE_FLOOR is a
        // registry handle (fetch/zlib/proxy/...), not a heap StringHeader. Reject
        // it before the dereference. See the project guideline on `value < RECEIVER_HANDLE_FLOOR`
        // handle detection.
        if p < perry_ffi::RECEIVER_HANDLE_FLOOR as _ {
            return None;
        }
        let handle = JsString::from_raw(ptr as *mut StringHeader);
        read_string(handle).map(str::to_owned)
    }
}

// Runtime entrypoints provided by perry-runtime (declared as extern so
// perry-ext-net doesn't need to depend on the perry-runtime rlib).
unsafe extern "C" {
    fn js_string_from_bytes(data: *const u8, len: u32) -> *mut StringHeader;
    fn js_object_get_field_by_name_f64(obj: *const ObjectHeader, key: *const StringHeader) -> f64;
    /// Issue #1131 — returns 1 if `ptr` is a registered Buffer /
    /// Uint8Array in the runtime's `BUFFER_REGISTRY`. This is the only
    /// safe way to tell a `BufferHeader` apart from a `StringHeader`
    /// after both have been NaN-boxed and stripped to a raw pointer
    /// (a `Buffer` carries `POINTER_TAG`, a JS string `STRING_TAG`, but
    /// the dispatch shims pass us the full NaN-box bits and we still
    /// have to distinguish a pointer-tagged Buffer from a
    /// pointer-tagged non-buffer object). Defined in
    /// `crates/perry-runtime/src/buffer.rs::js_buffer_is_buffer`.
    fn js_buffer_is_buffer(ptr: i64) -> i32;
    fn js_buffer_from_value(value: i64, encoding: i32) -> *mut BufferHeader;
    fn js_encoding_tag_from_value(value: f64) -> i32;
    fn js_buffer_is_encoding(value: f64) -> i32;
    fn js_is_truthy(value: f64) -> i32;
    fn js_util_inspect(value: f64, options: f64) -> f64;
    /// #1781 — materialize ANY string representation (heap
    /// `STRING_TAG` *or* inline `SHORT_STRING_TAG` SSO) to a real
    /// `*const StringHeader`, returned as `i64`. SSO bytes are copied
    /// onto the heap; a heap string returns its existing pointer.
    /// Returns 0 for non-strings. Defined in
    /// `crates/perry-runtime/src/value/nanbox.rs::js_get_string_pointer_unified`.
    fn js_get_string_pointer_unified(value: f64) -> i64;
}

/// Read an actual NaN-boxed JS string using its logical byte length.
///
/// `js_get_string_pointer_unified` also accepts `POINTER_TAG` values for
/// historical callers that pass raw string pointers. That permissive fallback
/// is unsafe at typed JS-value boundaries: closures and ordinary objects use
/// the same tag, and interpreting their storage as a `StringHeader` can leak
/// header bytes (including NULs) into a native hostname or path. Check the JS
/// tag first, then materialize heap and SSO strings through the shared runtime
/// helper and copy exactly `StringHeader::byte_len` bytes via `read_string`.
pub(crate) unsafe fn jsvalue_to_owned_string(value: f64) -> Option<String> {
    unsafe {
        let value_kind = JsValue::from_bits(value.to_bits());
        if !value_kind.is_any_string() {
            return None;
        }
        string_from_header_i64(js_get_string_pointer_unified(value))
    }
}

/// Issue #1131 — read a NaN-boxed JS value as the raw bytes to put on
/// the wire for `socket.write(chunk)`. Outbound mirror of
/// `perry-ext-http`'s `jsvalue_to_body_bytes` (#1124): a JS
/// string and a `Buffer` have *different* memory layouts
/// (`StringHeader` is 20 bytes, `{ utf16_len, byte_len, capacity,
/// refcount, flags }`; `BufferHeader` is 8 bytes, `{ length, capacity
/// }`, data immediately after), so the layout must be known before reading.
///
/// Probe the runtime's `BUFFER_REGISTRY` first (`js_buffer_is_buffer`)
/// to pick the `BufferHeader` layout for real Buffers / Uint8Arrays;
/// otherwise read through the `StringHeader` layout for JS strings;
/// otherwise stringify numbers / bools the same way `res.write(n)`
/// does (Node throws `ERR_INVALID_ARG_TYPE` here, but Perry's existing
/// body-write paths are lenient and stringify — keep parity with
/// that). `null` / `undefined` produce `None` (no bytes written).
pub(crate) unsafe fn jsvalue_to_socket_bytes(value: f64) -> Option<Vec<u8>> {
    unsafe {
        let v = JsValue::from_bits(value.to_bits());
        if v.is_undefined() || v.is_null() {
            return None;
        }
        // Inline strings already contain their wire bytes. Copy them directly
        // instead of materializing a transient GC StringHeader on every write.
        // Heap strings retain their existing header-backed read below.
        if v.is_short_string() {
            let mut buffer = [0; perry_ffi::SHORT_STRING_MAX_LEN];
            let len = v.short_string_to_buf(&mut buffer)?;
            return Some(buffer[..len].to_vec());
        }
        if v.is_any_string() {
            let ptr = js_get_string_pointer_unified(value) as *const StringHeader;
            if ptr.is_null() {
                return None;
            }
            let len = (*ptr).byte_len as usize;
            let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
            return Some(std::slice::from_raw_parts(data, len).to_vec());
        }
        // Heap pointer — could be a Buffer / Uint8Array (BufferHeader
        // layout) or some other object. Only the buffer registry can positively
        // identify it; anything else must NOT be reinterpreted as bytes.
        if v.is_pointer() {
            let raw = (value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64;
            // Small-handle cutoff: a sub-RECEIVER_HANDLE_FLOOR payload is a registry handle, not
            // a heap pointer — never dereference it. (`value < RECEIVER_HANDLE_FLOOR` guideline.)
            if (raw as u64) < perry_ffi::RECEIVER_HANDLE_FLOOR as u64 {
                return None;
            }
            if js_buffer_is_buffer(raw) != 0 {
                let buf = raw as *const BufferHeader;
                if !buf.is_null() {
                    return Some(perry_ffi::bytes::no_gc(|scope| {
                        perry_ffi::read_buffer_bytes(buf, scope)
                            .unwrap_or(&[])
                            .to_vec()
                    }));
                }
            }
            // Non-buffer pointer: do NOT reinterpret it as a `StringHeader`. A real
            // JS string carries STRING_TAG and is handled by the `v.is_string()`
            // branch above (the runtime never tags a string with POINTER_TAG). A POINTER_TAG value
            // here is a heap object/closure using the `ObjectHeader` layout, so
            // reading it through `StringHeader` would put object metadata and
            // adjacent heap bytes on the wire (e.g. `socket.write({})`). Reject it.
            return None;
        }
        // Number / bool — stringify (parity with the lenient
        // `res.write(value)` body path; Node would throw here).
        if v.is_number() {
            return Some(v.to_number().to_string().into_bytes());
        }
        if v.is_bool() {
            return Some(
                if v.to_bool() { "true" } else { "false" }
                    .to_string()
                    .into_bytes(),
            );
        }
        None
    }
}

/// The Buffer encoding tag of a JS encoding argument; a falsy one is utf8 and
/// an unknown one throws `ERR_UNKNOWN_ENCODING`.
pub(crate) unsafe fn encoding_tag_or_throw(encoding: f64) -> i32 {
    unsafe {
        if js_is_truthy(encoding) == 0 {
            0
        } else {
            named_encoding_tag(encoding)
        }
    }
}

/// The tag that `setDefaultEncoding(encoding)` stores: a name in any case.
pub(crate) unsafe fn default_encoding_tag(encoding: f64) -> i32 {
    unsafe {
        let name = JsValue::from_bits(encoding.to_bits())
            .is_any_string()
            .then(|| jsvalue_to_owned_string(encoding))
            .flatten();
        named_encoding_tag(match name {
            Some(name) => {
                let name = perry_ffi::alloc_string(&name.to_ascii_lowercase());
                f64::from_bits(JsValue::from_string_ptr(name.as_raw()).bits())
            }
            None => encoding,
        })
    }
}

/// The tag of an encoding that must be a name node knows.
unsafe fn named_encoding_tag(encoding: f64) -> i32 {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let encoding = scope.root_nanbox(encoding);
        if !JsValue::from_bits(encoding.get().to_bits()).is_any_string()
            || js_buffer_is_encoding(encoding.get()) == 0
        {
            let name = if JsValue::from_bits(encoding.get().to_bits()).is_any_string() {
                jsvalue_to_owned_string(encoding.get()).unwrap_or_default()
            } else {
                // Node's unknown-encoding error inspects non-string arguments,
                // rather than coercing them through user-defined toString.
                let text = scope.root_nanbox(js_util_inspect(
                    encoding.get(),
                    f64::from_bits(JsValue::UNDEFINED.bits()),
                ));
                jsvalue_to_owned_string(text.get()).unwrap_or_default()
            };
            perry_ffi::throw_with_code(
                &format!("Unknown encoding: {name}"),
                "ERR_UNKNOWN_ENCODING",
                perry_ffi::ErrorKind::TypeError,
            );
        }
        js_encoding_tag_from_value(encoding.get())
    }
}

/// Refuses a chunk that is no string and no view, as node does. A KeyObject or
/// CryptoKey is none either: it is stored as a string or a buffer, so the
/// socket would send its key.
unsafe fn check_chunk(chunk: f64) {
    unsafe extern "C" {
        fn js_util_types_is_key_object(value: f64) -> f64;
        fn js_util_types_is_crypto_key(value: f64) -> f64;
        fn js_util_types_is_array_buffer_view(value: f64) -> f64;
        fn js_runtime_describe_received(value: f64) -> f64;
    }
    unsafe {
        let value = JsValue::from_bits(chunk.to_bits());
        let is = |answer: f64| js_is_truthy(answer) != 0;
        if (value.is_any_string() || is(js_util_types_is_array_buffer_view(chunk)))
            && !is(js_util_types_is_key_object(chunk))
            && !is(js_util_types_is_crypto_key(chunk))
        {
            return;
        }
        if value.is_null() {
            perry_ffi::throw_with_code(
                "May not write null values to stream",
                "ERR_STREAM_NULL_VALUES",
                perry_ffi::ErrorKind::TypeError,
            );
        }
        let received = jsvalue_to_owned_string(js_runtime_describe_received(chunk));
        perry_ffi::throw_with_code(
            &format!(
                "The \"chunk\" argument must be of type string or an instance of Buffer, \
                 TypedArray, or DataView. Received {}",
                received.unwrap_or_default()
            ),
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
    }
}

/// The bytes any view shows; none when its buffer is detached or too short.
unsafe fn view_bytes(view: f64) -> Option<Vec<u8>> {
    let view = JsValue::from_bits(view.to_bits());
    Some(perry_ffi::bytes::no_gc(|guard| {
        perry_ffi::bytes::borrow(view, guard).map_or_else(Vec::new, <[u8]>::to_vec)
    }))
}

/// Socket-only outbound conversion. Keep the legacy extractor unchanged for
/// Bun, options and certificate consumers. Validate encoding even for binary
/// chunks, but only strings pass through the canonical Buffer decoder.
///
/// # Safety
/// `value` and `encoding` are live JS values. The call allocates, so the caller roots what it
/// reads afterwards, and it throws for a wrong chunk or encoding: no destructor may be pending.
pub unsafe fn jsvalue_to_encoded_socket_bytes(value: f64, encoding: f64) -> Option<Vec<u8>> {
    unsafe { socket_write_bytes(value, encoding, 0) }
}

/// [`jsvalue_to_encoded_socket_bytes`], where a falsy encoding is
/// `default_encoding`. "buffer" goes with bytes, as a stream gives them.
pub(crate) unsafe fn socket_write_bytes(
    value: f64,
    encoding: f64,
    default_encoding: i32,
) -> Option<Vec<u8>> {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let value = scope.root_nanbox(value);
        let encoding = scope.root_nanbox(encoding);
        check_chunk(value.get());
        let is_string = JsValue::from_bits(value.get().to_bits()).is_any_string();
        let tag = if js_is_truthy(encoding.get()) == 0 {
            default_encoding
        } else if !is_string
            && JsValue::from_bits(encoding.get().to_bits()).is_any_string()
            && jsvalue_to_owned_string(encoding.get()).as_deref() == Some("buffer")
        {
            0
        } else {
            named_encoding_tag(encoding.get())
        };
        if !is_string {
            return view_bytes(value.get());
        }
        let buffer =
            scope.root_addr(js_buffer_from_value(value.get().to_bits() as i64, tag) as i64);
        // Conversion has finished: copy in a non-allocating GC borrow window,
        // without carrying a buffer pointer into transport projection or JS.
        Some(perry_ffi::bytes::no_gc(|guard| {
            perry_ffi::read_buffer_bytes(buffer.get() as *const BufferHeader, guard)
                .unwrap_or(&[])
                .to_vec()
        }))
    }
}

/// True iff `val_f64` carries `POINTER_TAG` (0x7FFD) — a real pointer
/// to a heap object or closure. Used to discriminate the
/// positional `net.connect(port, host)` overload (arg1 is a plain
/// number) from the options-object `net.connect({host, port}, cb?)`
/// overload (arg1 is a NaN-boxed object pointer), and to detect a
/// real `connectListener` closure in the trailing arg slot.
///
/// Narrower than "any NaN-tagged value": the dispatch table pads
/// missing user args with `TAG_UNDEFINED` (`0x7FFC` band), so this
/// check has to reject `undefined` cleanly to keep "user passed only
/// 2 args" from misfiring as "user passed a callback". Issue #770.
pub(crate) fn is_nanboxed_pointer(val_f64: f64) -> bool {
    (val_f64.to_bits() >> 48) == 0x7FFD
}

/// Unbox a NaN-boxed value to the raw 48-bit pointer payload, regardless
/// of which `0x7FFx` tag it carries.
pub(crate) unsafe fn unbox_pointer(val_f64: f64) -> *mut u8 {
    let bits = val_f64.to_bits();
    (bits & 0x0000_FFFF_FFFF_FFFF) as *mut u8
}

/// Extract a string field from a NaN-boxed JS object. Accepts string
/// values and numeric values (numbers stringified) — Node accepts both
/// shapes for `port` etc.
pub(crate) unsafe fn get_object_string_field(obj_f64: f64, field_name: &str) -> Option<String> {
    unsafe {
        if !is_nanboxed_pointer(obj_f64) {
            return None;
        }
        let obj_ptr = unbox_pointer(obj_f64) as *const ObjectHeader;
        // Small-handle cutoff before dereferencing: `is_nanboxed_pointer` only
        // checks the POINTER_TAG, so a sub-RECEIVER_HANDLE_FLOOR payload (a registry handle, not
        // a heap object) would otherwise be read as an ObjectHeader. `< RECEIVER_HANDLE_FLOOR`
        // also subsumes the null check. See the `value < RECEIVER_HANDLE_FLOOR` handle guideline.
        if (obj_ptr as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
            return None;
        }
        let roots = perry_ffi::TransientRootScope::enter();
        let object = roots.root_nanbox(obj_f64);
        let key = js_string_from_bytes(field_name.as_ptr(), field_name.len() as u32);
        let obj_ptr = unbox_pointer(object.get()) as *const ObjectHeader;
        let val_f64 = js_object_get_field_by_name_f64(obj_ptr, key);
        let val = JsValue::from_bits(val_f64.to_bits());
        if val.is_undefined() || val.is_null() {
            return None;
        }
        if val.is_any_string() {
            return jsvalue_to_owned_string(val_f64);
        }
        if val.is_number() {
            return Some(format!("{}", val.to_number() as i64));
        }
        None
    }
}

pub(crate) unsafe fn get_object_value_field(obj_f64: f64, field_name: &str) -> Option<f64> {
    unsafe {
        if !is_nanboxed_pointer(obj_f64) {
            return None;
        }
        let obj_ptr = unbox_pointer(obj_f64) as *const ObjectHeader;
        if (obj_ptr as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
            return None;
        }
        let roots = perry_ffi::TransientRootScope::enter();
        let object = roots.root_nanbox(obj_f64);
        let key = js_string_from_bytes(field_name.as_ptr(), field_name.len() as u32);
        let obj_ptr = unbox_pointer(object.get()) as *const ObjectHeader;
        Some(js_object_get_field_by_name_f64(obj_ptr, key))
    }
}

pub(crate) unsafe fn get_object_number_field(obj_f64: f64, field_name: &str) -> Option<f64> {
    unsafe {
        if !is_nanboxed_pointer(obj_f64) {
            return None;
        }
        let obj_ptr = unbox_pointer(obj_f64) as *const ObjectHeader;
        // Small-handle cutoff before dereferencing: `is_nanboxed_pointer` only
        // checks the POINTER_TAG, so a sub-RECEIVER_HANDLE_FLOOR payload (a registry handle, not
        // a heap object) would otherwise be read as an ObjectHeader. `< RECEIVER_HANDLE_FLOOR`
        // also subsumes the null check. See the `value < RECEIVER_HANDLE_FLOOR` handle guideline.
        if (obj_ptr as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
            return None;
        }
        let roots = perry_ffi::TransientRootScope::enter();
        let object = roots.root_nanbox(obj_f64);
        let key = js_string_from_bytes(field_name.as_ptr(), field_name.len() as u32);
        let obj_ptr = unbox_pointer(object.get()) as *const ObjectHeader;
        let val_f64 = js_object_get_field_by_name_f64(obj_ptr, key);
        let val = JsValue::from_bits(val_f64.to_bits());
        if val.is_undefined() || val.is_null() {
            return None;
        }
        if val.is_number() {
            return Some(val.to_number());
        }
        // Some npm code passes `port` as a string — accept that too.
        if val.is_any_string()
            && let Some(s) = jsvalue_to_owned_string(val_f64)
            && let Ok(n) = s.parse::<f64>()
        {
            return Some(n);
        }
        None
    }
}

/// Read a boolean option off a NaN-boxed JS object. Accepts real
/// booleans plus numbers. `None` when the field is absent/undefined/null. #4971.
pub(crate) unsafe fn get_object_bool_field(obj_f64: f64, field_name: &str) -> Option<bool> {
    unsafe {
        if !is_nanboxed_pointer(obj_f64) {
            return None;
        }
        let obj_ptr = unbox_pointer(obj_f64) as *const ObjectHeader;
        // Small-handle cutoff before dereferencing: `is_nanboxed_pointer` only
        // checks the POINTER_TAG, so a sub-RECEIVER_HANDLE_FLOOR payload (a registry handle, not
        // a heap object) would otherwise be read as an ObjectHeader. `< RECEIVER_HANDLE_FLOOR`
        // also subsumes the null check. See the `value < RECEIVER_HANDLE_FLOOR` handle guideline.
        if (obj_ptr as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
            return None;
        }
        let roots = perry_ffi::TransientRootScope::enter();
        let object = roots.root_nanbox(obj_f64);
        let key = js_string_from_bytes(field_name.as_ptr(), field_name.len() as u32);
        let obj_ptr = unbox_pointer(object.get()) as *const ObjectHeader;
        let val = JsValue::from_bits(js_object_get_field_by_name_f64(obj_ptr, key).to_bits());
        if val.is_undefined() || val.is_null() {
            return None;
        }
        if val.is_bool() {
            return Some(val.to_bool());
        }
        if val.is_number() {
            return Some(val.to_number() != 0.0);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::alloc_string;

    /// Encode `bytes` (len ≤ 5) as an inline SSO `SHORT_STRING_TAG`
    /// NaN-box, mirroring the runtime's `JSValue::try_short_string`:
    /// tag 0x7FF9, length in bits 40..=47, data little-endian in bits
    /// 0..=39. This is exactly the representation codegen hands the
    /// `socket.write` shim for a short string literal.
    fn sso(bytes: &[u8]) -> f64 {
        assert!(bytes.len() <= 5);
        let mut payload: u64 = 0;
        for (i, &b) in bytes.iter().enumerate() {
            payload |= (b as u64) << (i * 8);
        }
        let bits = 0x7FF9_0000_0000_0000_u64 | ((bytes.len() as u64) << 40) | payload;
        f64::from_bits(bits)
    }

    /// #1781 regression — a short string (`socket.write("hi")`) arrives
    /// as an inline SSO value, not a `STRING_TAG` heap pointer. Before
    /// the fix `jsvalue_to_socket_bytes` gated on the strict
    /// `is_string()` (STRING_TAG only); the SSO value matched no branch
    /// and the byte payload was silently dropped (returned `None`).
    /// It must now convert to its UTF-8 bytes.
    #[test]
    fn socket_bytes_handles_sso_short_string() {
        let _serial = crate::test_serial();
        let bytes = unsafe { jsvalue_to_socket_bytes(sso(b"hi")) };
        assert_eq!(
            bytes.as_deref(),
            Some(&b"hi"[..]),
            "SSO short string must convert to its bytes, not be dropped (#1781)"
        );
        // Empty string and the 5-byte boundary are also SSO.
        assert_eq!(
            unsafe { jsvalue_to_socket_bytes(sso(b"")) }.as_deref(),
            Some(&b""[..])
        );
        assert_eq!(
            unsafe { jsvalue_to_socket_bytes(sso(b"hello")) }.as_deref(),
            Some(&b"hello"[..])
        );
    }

    /// A heap `STRING_TAG` string (length > 5) still converts — the fix
    /// must not regress the long-string path.
    #[test]
    fn socket_bytes_handles_heap_string() {
        let _serial = crate::test_serial();
        let s = alloc_string("longer-than-sso");
        let v = JsValue::from_string_ptr(s.as_raw());
        let bytes = unsafe { jsvalue_to_socket_bytes(f64::from_bits(v.bits())) };
        assert_eq!(bytes.as_deref(), Some(&b"longer-than-sso"[..]));
    }

    /// #8909 — native address conversion must copy only the logical string
    /// payload and must never treat a callback/object pointer's storage as a
    /// `StringHeader`. `listen(port, callback)` puts the callback in the same
    /// positional slot used by `listen(port, host, callback)`; accepting its
    /// POINTER_TAG used to feed closure-header NUL bytes to `TcpListener::bind`.
    #[test]
    fn address_string_boundary_accepts_strings_and_rejects_pointer_storage() {
        let _serial = crate::test_serial();
        let host = alloc_string("127.0.0.1");
        let heap_string = f64::from_bits(JsValue::from_string_ptr(host.as_raw()).bits());
        let converted = unsafe { jsvalue_to_owned_string(heap_string) };
        assert_eq!(converted.as_deref(), Some("127.0.0.1"));
        assert!(!converted.unwrap().contains('\0'));

        assert_eq!(
            unsafe { jsvalue_to_owned_string(sso(b"::1")) }.as_deref(),
            Some("::1"),
            "short inline host strings must retain their logical length"
        );

        // Use a valid allocation behind the wrong tag so this regression test
        // safely proves the tag check. The pre-fix listen conversion accepted
        // every POINTER_TAG (including a real closure) and read its storage as
        // a string header.
        let pointer_tagged_storage = f64::from_bits(JsValue::from_object_ptr(host.as_raw()).bits());
        assert!(unsafe { jsvalue_to_owned_string(pointer_tagged_storage) }.is_none());
        assert!(
            unsafe { jsvalue_to_owned_string(f64::from_bits(JsValue::UNDEFINED.bits())) }.is_none()
        );
    }

    /// The clean non-string reject must still hold: a `POINTER_TAG`
    /// heap object that is NOT a registered Buffer must produce `None`,
    /// never be reinterpreted through `StringHeader` (the
    /// object-memory-leak / garbage-on-the-wire path). Guards against
    /// reintroducing the bug while widening the string branch.
    #[test]
    fn socket_bytes_rejects_non_buffer_object() {
        let _serial = crate::test_serial();
        perry_ffi::initialize_runtime_fixture();
        let obj_f64 = crate::payload_socket::error("EIO", "boom");
        assert!(JsValue::from_bits(obj_f64.to_bits()).is_pointer());
        let bytes = unsafe { jsvalue_to_socket_bytes(obj_f64) };
        assert!(
            bytes.is_none(),
            "a non-buffer heap object must not be read as bytes"
        );
        // null / undefined still yield no bytes.
        assert!(unsafe { jsvalue_to_socket_bytes(f64::from_bits(JsValue::NULL.bits())) }.is_none());
        assert!(
            unsafe { jsvalue_to_socket_bytes(f64::from_bits(JsValue::UNDEFINED.bits())) }.is_none()
        );
    }
}
