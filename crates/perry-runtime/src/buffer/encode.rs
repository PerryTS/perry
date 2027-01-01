use super::*;

/// Convert a buffer slice to a string. Honors the optional `start`/`end`
/// range (Node semantics: `start` clamped to `[0, len]`, `end` clamped to
/// `[start, len]`; defaults are `start=0, end=len`).
///
/// `encoding`: 0 = utf8 (default), 1 = hex, 2 = base64, 3 = base64url,
/// 4 = latin1/binary, 5 = ascii, 6 = utf16le/ucs2.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_to_string_range(
    buf_ptr: *const BufferHeader,
    encoding: i32,
    start: i32,
    end: i32,
) -> *mut StringHeader {
    let buf_ptr =
        crate::value::addr_class::word_payload_addr(buf_ptr as u64) as *const BufferHeader;
    if buf_ptr.is_null() || (buf_ptr as usize) < 0x1000 {
        return js_string_from_bytes(ptr::null(), 0);
    }

    let decoded = {
        let source = super::bytes::ReadLease::buffer_or_empty(crate::value::js_nanbox_pointer(
            buf_ptr as i64,
        ));
        let len = source.len() as i32;
        let s = start.max(0).min(len);
        let e = end.max(s).min(len);
        let bytes = &source[s as usize..e as usize];

        decode_bytes_to_string(bytes, encoding)
    };
    // Thrown once the byte lease is released (a JS throw skips Rust drops).
    decoded.unwrap_or_else(|StringTooLong| crate::string::throw_string_too_long())
}

/// Convert a buffer to a string
/// encoding: 0 = utf8 (default), 1 = hex, 2 = base64, 3 = base64url,
/// 4 = latin1/binary, 5 = ascii, 6 = utf16le/ucs2.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_to_string(
    buf_ptr: *const BufferHeader,
    encoding: i32,
) -> *mut StringHeader {
    // Strip NaN-boxing tags if present so callers can pass an i64 that came
    // from `bitcast double → i64` without unboxing first. The LLVM backend
    // NaN-boxes Buffer pointers with POINTER_TAG (0x7FFD), and the dispatch
    // path in `js_value_to_string_with_encoding` below passes the raw bits
    // straight through.
    let buf_ptr =
        crate::value::addr_class::word_payload_addr(buf_ptr as u64) as *const BufferHeader;
    if buf_ptr.is_null() || (buf_ptr as usize) < 0x1000 {
        return js_string_from_bytes(ptr::null(), 0);
    }

    let decoded = {
        let source = super::bytes::ReadLease::buffer_or_empty(crate::value::js_nanbox_pointer(
            buf_ptr as i64,
        ));
        let bytes = &*source;

        decode_bytes_to_string(bytes, encoding)
    };
    // Thrown once the byte lease is released (a JS throw skips Rust drops).
    decoded.unwrap_or_else(|StringTooLong| crate::string::throw_string_too_long())
}

/// A decode whose result would exceed `MAX_STRING_LENGTH` UTF-16 units: the
/// caller throws `ERR_STRING_TOO_LONG` once nothing Rust-owned is pending.
pub struct StringTooLong;

impl StringTooLong {
    pub fn throw(self) -> ! {
        crate::string::throw_string_too_long()
    }
}

/// Decode `bytes` in `encoding` (0 = utf8, 1 = hex, 2 = base64,
/// 3 = base64url, 4 = latin1, 5 = ascii, 6 = utf16le). The result length is
/// known from the encoding before anything is built; UTF-8 is measured after
/// decoding (see [`try_utf8_string`]).
pub fn decode_bytes_to_string(
    bytes: &[u8],
    encoding: i32,
) -> Result<*mut StringHeader, StringTooLong> {
    let n = bytes.len();
    let units = match encoding {
        1 => n.saturating_mul(2),
        2 => n.div_ceil(3).saturating_mul(4),
        3 => n.saturating_mul(4).div_ceil(3),
        4 | 5 => n,
        6 => n / 2,
        _ => 0,
    };
    if units > crate::string::MAX_STRING_LENGTH {
        return Err(StringTooLong);
    }
    Ok(match encoding {
        // v0.5.772 perf: hex/base64 outputs are pure ASCII — the in-place
        // encoder writes directly into a fresh StringHeader allocated via
        // `js_string_from_ascii_bytes` (no compute_utf16_len byte-walk).
        1 => hex_encode_into_string(bytes),
        2 => base64_encode_into_string(bytes),
        3 => base64url_encode_into_string(bytes),
        4 => latin1_bytes_to_string(bytes),
        5 => ascii_bytes_to_string(bytes),
        6 => utf16le_bytes_to_string(bytes),
        // UTF-8 (default) — Node spec: invalid UTF-8 sequences are replaced
        // with U+FFFD. Pre-fix this path passed the raw bytes straight to
        // `js_string_from_bytes`, whose downstream `compute_utf16_len` ran
        // `str::from_utf8_unchecked` (UB on non-UTF-8) → SIGSEGV in the
        // multi-byte counter on random binary buffers. Issue #609.
        _ => return try_utf8_string(bytes),
    })
}

/// Decode bytes as Node `latin1`/`binary`: each byte becomes U+00xx.
fn latin1_bytes_to_string(bytes: &[u8]) -> *mut StringHeader {
    if bytes.is_ascii() {
        return js_string_from_ascii_bytes(bytes.as_ptr(), bytes.len() as u32);
    }
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from(b));
    }
    js_string_from_bytes(out.as_ptr(), out.len() as u32)
}

/// Decode bytes as Node `ascii`: each byte is masked to 7 bits.
fn ascii_bytes_to_string(bytes: &[u8]) -> *mut StringHeader {
    let mut out = Vec::with_capacity(bytes.len());
    for &b in bytes {
        out.push(b & 0x7F);
    }
    js_string_from_ascii_bytes(out.as_ptr(), out.len() as u32)
}

/// Decode UTF-16LE byte pairs. Node drops an incomplete trailing byte and
/// keeps an unpaired surrogate as that code unit (not U+FFFD), so the result
/// is built as WTF-8 (#15735).
fn utf16le_bytes_to_string(bytes: &[u8]) -> *mut StringHeader {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair));
    let mut out = Vec::with_capacity(bytes.len() / 2 * 3);
    let mut buf = [0u8; 4];
    for unit in char::decode_utf16(units) {
        match unit {
            Ok(ch) => out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes()),
            Err(lone) => {
                out.extend_from_slice(&crate::string::encode_3byte_wtf8(lone.unpaired_surrogate()))
            }
        }
    }
    crate::string::js_string_from_wtf8_bytes(out.as_ptr(), out.len() as u32)
}

/// Build a Perry string (validated UTF-8) from a buffer's raw bytes.
/// Invalid UTF-8 sequences are replaced with U+FFFD per the WHATWG / Node
/// `Buffer.toString('utf8')` contract. Issue #609.
///
/// ASCII input (HTTP bodies, most JSON) takes one `is_ascii` scan into
/// `js_string_from_ascii_bytes`. Well-formed non-ASCII input takes one SIMD
/// validation and one UTF-16 count (`js_string_from_utf8_if_valid`); std's
/// scalar `from_utf8_lossy` scan runs only for ill-formed input, where it
/// inserts the U+FFFD replacements.
pub(crate) fn buf_bytes_to_utf8_string(bytes: &[u8]) -> *mut StringHeader {
    try_utf8_string(bytes).unwrap_or_else(|StringTooLong| crate::string::throw_string_too_long())
}

/// [`buf_bytes_to_utf8_string`] that reports an over-long result instead of
/// throwing, with the decoded text already dropped.
pub(crate) fn try_utf8_string(bytes: &[u8]) -> Result<*mut StringHeader, StringTooLong> {
    if bytes.is_ascii() {
        if bytes.len() > crate::string::MAX_STRING_LENGTH {
            return Err(StringTooLong);
        }
        return Ok(js_string_from_ascii_bytes(
            bytes.as_ptr(),
            bytes.len() as u32,
        ));
    }
    match crate::string::js_string_from_utf8_if_valid(bytes, crate::string::MAX_STRING_LENGTH) {
        Some(Ok(s)) => return Ok(s),
        Some(Err(())) => return Err(StringTooLong),
        None => {}
    }
    let cow = String::from_utf8_lossy(bytes);
    if crate::string::decoded_text_over_limit(&cow) {
        return Err(StringTooLong);
    }
    Ok(js_string_from_bytes(cow.as_ptr(), cow.len() as u32))
}

/// UTF-8 (lossy) text of `bytes` for a reader that settles a promise
/// (`Blob#text`, `Response#text`, `Request#text`, body `json()`): text
/// longer than `MAX_STRING_LENGTH` gives node's `ERR_STRING_TOO_LONG` error
/// value to reject with. Nothing is thrown, so the caller's byte buffer is
/// released as usual.
pub fn utf8_string_or_too_long_error(bytes: &[u8]) -> Result<*mut StringHeader, f64> {
    try_utf8_string(bytes).map_err(|StringTooLong| crate::string::string_too_long_error().value())
}

/// Does `toString(encoding)` decode this byte view? Only `Buffer.prototype`
/// overrides `toString`; a plain `Uint8Array` inherits
/// `%TypedArray%.prototype.toString` (the element join, arguments ignored),
/// which `js_jsvalue_to_string` answers.
fn encodes_on_to_string(addr: usize) -> bool {
    is_byte_indexed_buffer(addr)
        && super::buffer_brand(addr) != Some(super::BufferBrand::Uint8Array)
}

/// Is the `toString` of the Node Buffer at `addr` still the builtin of
/// `Buffer.prototype`? The buffer has neither a `toString` nor a `[[Prototype]]`
/// of its own, both of which live only in its property bag, and the program has
/// not written `Buffer.prototype`.
fn to_string_is_builtin(addr: usize) -> bool {
    use crate::object::builtin_proto::{BuiltinProto, prototype_unwritten};
    // SAFETY: the caller proved `addr` a live byte cell.
    let bag = unsafe { super::store::bag(addr) };
    prototype_unwritten(BuiltinProto::Buffer)
        && (bag.is_null()
            || (!super::buffer_has_own_prop(addr, "toString")
                && crate::object::prototype_chain::object_static_prototype(addr).is_none()))
}

/// The buffer behind `value` when `value.toString(arg)` reads `arg` as an
/// encoding: its method is the builtin ([`to_string_is_builtin`]). A buffer is
/// `POINTER_TAG`-boxed; any other word is no buffer address.
fn encoding_receiver(value: f64) -> Option<*const BufferHeader> {
    let bits = value.to_bits();
    let addr = if crate::value::JSValue::from_bits(bits).is_pointer() {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else {
        return None;
    };
    (encodes_on_to_string(addr) && to_string_is_builtin(addr))
        .then_some(addr as *const BufferHeader)
}

/// Universal `.toString(encoding?)` dispatch used by the LLVM backend's
/// `lower_call.rs` for chained `.toString(arg)` calls where the receiver
/// type is not statically known.
///
/// - If the receiver is a byte-indexed buffer (POINTER_TAG-boxed),
///   route to `js_buffer_to_string` with the encoding tag.
/// - Otherwise fall through to `js_jsvalue_to_string` (encoding ignored,
///   matches Node behavior for non-Buffer values like numbers/objects).
///
/// `enc_tag` is the i32 produced by `js_encoding_tag_from_value` or a
/// compile-time-folded literal; see `js_buffer_to_string` for the tag table.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_to_string_with_encoding(value: f64, enc_tag: i32) -> *mut StringHeader {
    if let Some(buffer) = encoding_receiver(value) {
        return js_buffer_to_string(buffer, enc_tag);
    }
    crate::value::js_jsvalue_to_string(value)
}

crate::cteval!(pure);
/// `value.toString(arg)` where `arg` is statically a *string* and `value` is
/// NOT statically a string/array. The arg is ambiguous: for a `Buffer`
/// receiver it is an encoding name; for a `Number`/`BigInt` receiver it is the
/// radix (ECMAScript coerces a string radix via ToNumber — `(255).toString("16")`
/// === `"ff"`, #2864). We can only disambiguate at runtime by the receiver's
/// type, so codegen passes both the pre-parsed encoding `enc_tag` and the raw
/// NaN-boxed `arg` value. Buffers whose `toString` is the builtin use the
/// encoding; every other receiver is `js_value_to_string_method_arg`'s, the
/// ordinary method call.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_to_string_with_encoding_or_radix(
    value: f64,
    enc_tag: i32,
    arg: f64,
) -> f64 {
    if let Some(buffer) = encoding_receiver(value) {
        let text = js_buffer_to_string(buffer, enc_tag);
        return f64::from_bits(crate::value::JSValue::string_ptr(text).bits());
    }
    crate::value::js_value_to_string_method_arg(value, arg)
}

/// `value.toString(arg)` whose method was read before `arg` was evaluated, and
/// was the builtin of a number or of a Buffer: what `arg` did to the receiver or
/// to its prototype does not count.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_builtin_to_string_arg(value: f64, arg: f64) -> f64 {
    let bits = value.to_bits();
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if crate::value::JSValue::from_bits(bits).is_pointer() && encodes_on_to_string(addr) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let args = [arg];
        let args = scope.root_args(&args);
        // SAFETY: a live Buffer, held by the caller's root of `value`.
        return unsafe {
            crate::object::buffer_dispatch::buffer_to_string_call(addr as *mut BufferHeader, args)
        };
    }
    crate::value::js_value_to_string_method_arg(value, arg)
}

/// Keepalive anchor: `js_value_to_string_with_encoding_or_radix` is emitted
/// only from generated `.o`, so the auto-optimize whole-program LLVM rebuild
/// would internalize + dead-strip it without a `#[used]` reference (see
/// project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_VALUE_TO_STRING_ENCODING_OR_RADIX: extern "C" fn(f64, i32, f64) -> f64 =
    js_value_to_string_with_encoding_or_radix;

/// Print a buffer in Node.js `<Buffer xx xx ...>` format to stdout
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_print(buf_ptr: *const BufferHeader) {
    if buf_ptr.is_null() {
        println!("<Buffer >");
        return;
    }
    {
        let source = super::bytes::ReadLease::buffer_or_empty(crate::value::js_nanbox_pointer(
            buf_ptr as i64,
        ));
        let len = source.len();
        let bytes = &*source;
        let mut out = String::with_capacity(9 + len * 3);
        out.push_str("<Buffer ");
        for (i, b) in bytes.iter().enumerate() {
            if i != 0 {
                out.push(' ');
            }
            out.push_str(&format!("{:02x}", b));
        }
        out.push('>');
        println!("{}", out);
    }
}

crate::cteval!(pure);
/// Get the length of a buffer
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_length(buf_ptr: *const BufferHeader) -> i32 {
    // Strip NaN-boxing tags if present (POINTER_TAG-boxed buffer pointers).
    let buf_ptr =
        crate::value::addr_class::word_payload_addr(buf_ptr as u64) as *const BufferHeader;
    if buf_ptr.is_null() || (buf_ptr as usize) < 0x1000 {
        return 0;
    }
    unsafe { super::store::length(buf_ptr as usize) as i32 }
}

/// Materialize a buffer (Uint8Array) as a regular Array of f64 byte values.
/// Used by `js_array_clone` / `js_array_concat` to give `Array.from(uint8arr)`,
/// `[...uint8arr]`, and the for-of `ArrayFrom`-wrapped iterable the byte
/// values rather than the byte buffer reinterpreted as f64s. Issue #578.
pub fn buffer_to_array(buf_ptr: *const BufferHeader) -> *mut ArrayHeader {
    // Strip NaN-box if present.
    let buf_ptr =
        crate::value::addr_class::word_payload_addr(buf_ptr as u64) as *const BufferHeader;
    if buf_ptr.is_null() || (buf_ptr as usize) < 0x1000 {
        return crate::array::js_array_alloc(0);
    }
    unsafe {
        let source = super::bytes::ReadLease::new(crate::value::js_nanbox_pointer(buf_ptr as i64))
            .unwrap_or_else(|_| super::store::invalid_view());
        let len = source.len();
        let array = crate::array::js_array_alloc(len as u32);
        let dst = crate::array::array_elements_ptr(array) as *mut f64;
        for (i, byte) in source.iter().enumerate() {
            *dst.add(i) = *byte as f64;
        }
        (*array).length = len as u32;
        array
    }
}

#[cfg(test)]
mod nullish_receiver_tests {
    use super::js_value_to_string_with_encoding_or_radix;

    #[test]
    fn a_nullish_receiver_throws() {
        for tag in [crate::value::TAG_UNDEFINED, crate::value::TAG_NULL] {
            let thrown = crate::exception::catch_js_throw(|| {
                js_value_to_string_with_encoding_or_radix(f64::from_bits(tag), 0, 16.0)
            });
            assert!(thrown.is_err(), "receiver {tag:#x} gave a string");
        }
    }
}
