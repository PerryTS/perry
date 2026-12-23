//! Buffer / Uint8Array runtime method dispatch (issue #639 followup).
//!
//! Split out of `object/mod.rs` (issue #1103). Pure relocation — no
//! logic changes.

use super::*;
use perry_base64::Engine as _;

fn throw_buffer_type_error_with_code(message: &'static str, code: &'static str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, code);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn is_buffer_dispatch_string(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    jsval.is_string() || jsval.is_short_string()
}

/// The `StringHeader` for a string argument `is_buffer_dispatch_string`
/// accepted. #11430: that predicate admits SSO short strings, whose NaN-box
/// carries the characters inline — there is no heap header behind the low 48
/// bits. Masking them into a pointer would dereference the inline bytes as an address
/// (`String(7)` is SSO, so node-postgres' bind of any short numeric parameter,
/// `writer.addInt32PrefixedString(String(value))` → `buffer.write(...)`, would segfault).
/// `js_get_string_pointer_unified` materializes an SSO value onto
/// the heap and returns a heap string's header unchanged.
fn buffer_dispatch_string_ptr(value: f64) -> *const crate::string::StringHeader {
    crate::value::js_get_string_pointer_unified(value) as usize
        as *const crate::string::StringHeader
}

fn buffer_dispatch_i32(value: f64) -> i32 {
    value as i32
}

/// `buf.write(string, offset?, length?, encoding?)` argument handling,
/// following Node's `Buffer.prototype.write` (lib/buffer.js) exactly
/// (#11291): an explicit `undefined` is the same as an omitted argument.
///
/// - `offset === undefined`: utf8 over the whole buffer. The later
///   arguments are ignored, including the encoding.
/// - `write(s, enc)`: a string offset with `length === undefined` is the
///   encoding.
/// - Otherwise `offset` must be an integer in `[0, len]`. `length` is
///   `undefined` (the remaining bytes), a string (the encoding, with the
///   remaining bytes), or an integer in `[0, len]` clamped to the remaining
///   bytes.
/// - A falsy encoding means utf8.
///
/// `rest` is the argument list after the string. Returns
/// `(offset, max_len, encoding_tag)`; throws Node's `ERR_INVALID_ARG_TYPE` /
/// `ERR_OUT_OF_RANGE` / `ERR_UNKNOWN_ENCODING` otherwise.
fn buffer_write_args(buf_len: i32, rest: crate::gc::RootedArgs<'_>) -> (i32, i32, i32) {
    let arg = |i: usize| rest.at(i);
    let is_undefined = |v: f64| v.to_bits() == crate::value::TAG_UNDEFINED;
    let (offset, length, encoding) = (arg(0), arg(1), arg(2));
    if is_undefined(offset) {
        return (0, buf_len, 0);
    }
    let (offset, max_len, encoding) = if is_undefined(length) && is_buffer_dispatch_string(offset) {
        (0, buf_len, offset)
    } else {
        crate::fs::validate::validate_int32(offset, "offset", 0, buf_len as i64);
        let offset = buffer_dispatch_i32(offset);
        let remaining = buf_len - offset;
        if is_undefined(length) {
            (offset, remaining, encoding)
        } else if is_buffer_dispatch_string(length) {
            (offset, remaining, length)
        } else {
            crate::fs::validate::validate_int32(length, "length", 0, buf_len as i64);
            (offset, buffer_dispatch_i32(length).min(remaining), encoding)
        }
    };
    (offset, max_len, buffer_write_encoding_tag(encoding))
}

/// Node's encoding step for `write`: a falsy encoding is utf8, and anything
/// else is coerced to a string and looked up. It fails with
/// `ERR_UNKNOWN_ENCODING`, never a type error (`write(s, 0, 1, 5)` is
/// "Unknown encoding: 5").
fn buffer_write_encoding_tag(encoding: f64) -> i32 {
    if crate::value::js_is_truthy(encoding) == 0 {
        return 0;
    }
    let encoding = if is_buffer_dispatch_string(encoding) {
        encoding
    } else {
        let s = crate::value::js_jsvalue_to_string(encoding);
        f64::from_bits(JSValue::string_ptr(s).bits())
    };
    if crate::buffer::js_buffer_is_encoding(encoding) == 0 {
        throw_unknown_encoding(encoding);
    }
    crate::buffer::js_encoding_tag_from_value(encoding)
}

/// The text of a rejected encoding.
pub(crate) fn encoding_name(value: f64) -> String {
    if let Some(text) = crate::string::key_object_inspected(value) {
        return text.to_string();
    }
    crate::fs::validate::read_js_string_pub(value)
}

/// The encoding the string `fill` is read in, by `fill` and `Buffer.alloc`, as
/// Node's `normalizeEncoding` finds it: `null` and `""` are utf8, and a value
/// that is not a string is known by its `length` and its text.
pub(crate) fn fill_encoding_tag(fill: f64, encoding: f64) -> i32 {
    let js = JSValue::from_bits(encoding.to_bits());
    if js.is_undefined() || js.is_null() {
        return 0;
    }
    if is_buffer_dispatch_string(encoding) {
        if crate::buffer::js_buffer_is_encoding(encoding) == 0
            && crate::value::js_is_truthy(encoding) != 0
        {
            throw_unknown_encoding(encoding);
        }
        return crate::buffer::js_encoding_tag_from_value(encoding);
    }
    let one_unit = crate::value::js_value_length_f64(fill) == 1.0;
    let scope = crate::gc::RuntimeHandleScope::new();
    let encoding = scope.root_nanbox_f64(encoding);
    let length = JSValue::from_bits(
        unsafe {
            crate::value::js_get_property(encoding.get_nanbox_f64(), b"length".as_ptr() as i64, 6)
        }
        .to_bits(),
    );
    let length = if crate::fs::validate::is_numeric(length) {
        length.as_number()
    } else {
        0.0
    };
    // Only the lengths of the known names read the text.
    if (3.0..=9.0).contains(&length) && length.fract() == 0.0 {
        let name = crate::value::js_jsvalue_to_string(encoding.get_nanbox_f64());
        let name = f64::from_bits(JSValue::string_ptr(name).bits());
        if crate::value::js_value_length_f64(name) == length
            && crate::buffer::js_buffer_is_encoding(name) != 0
        {
            // Node writes utf8 for an encoding that is not a string, but takes
            // a string of one unit as its code when the name is latin1.
            let tag = crate::buffer::js_encoding_tag_from_value(name);
            return if one_unit && tag == 4 { 4 } else { 0 };
        }
    }
    crate::validators::throw_invalid_arg_type(
        "encoding",
        "of type string",
        encoding.get_nanbox_f64(),
    );
}

/// Throw `TypeError [ERR_UNKNOWN_ENCODING]: Unknown encoding: <name>` with
/// the offending encoding name spelled out, matching node's message. `value`
/// is the rejected encoding argument (a string).
fn throw_unknown_encoding(value: f64) -> ! {
    let name = encoding_name(value);
    let message = format!("Unknown encoding: {name}");
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_UNKNOWN_ENCODING");
}

/// `Buffer.prototype.indexOf` / `lastIndexOf` / `includes(value, byteOffset,
/// end, encoding)` on the byte view at `addr` (a Buffer, or any `Uint8Array`
/// the method was called on), as Node's `bidirectionalIndexOf`
/// (`lib/buffer.js`).
///
/// A string `end` is the encoding, and a string `byteOffset` is the encoding
/// in its place. Any other `byteOffset` is `+byteOffset`; NaN (`undefined`,
/// `{}`, `"x"` …) searches the whole buffer. `end` is an exclusive bound: the
/// length when undefined, 0 when NaN. A number `value` is a byte, whatever the
/// encoding; a string takes the encoding, an unknown name throwing
/// `ERR_UNKNOWN_ENCODING`; a byte view (`isUint8Array`) takes it too, an
/// unknown name searching as utf8. Any other `value` throws
/// `ERR_INVALID_ARG_TYPE`. Both errors follow the coercions, as in Node.
///
/// # Safety
/// `addr` is a live Buffer or `Uint8Array` byte cell.
pub(crate) unsafe fn node_buffer_search(
    addr: usize,
    method_name: &str,
    args: crate::gc::RootedArgs<'_>,
) -> f64 {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let is_any_string = |v: f64| JSValue::from_bits(v.to_bits()).is_any_string();
    let arg = |i: usize| args.at(i);
    let last = method_name == "lastIndexOf";
    let (end, encoding) = if is_any_string(arg(2)) {
        (undefined, arg(2))
    } else {
        (arg(2), arg(3))
    };
    let (offset, encoding) = if is_any_string(arg(1)) {
        (undefined, arg(1))
    } else {
        (arg(1), encoding)
    };
    // The coercions below run user `valueOf`, which can collect and move the
    // operands: they are read back from these roots afterwards.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(addr as *mut u8).bits()));
    let value = scope.root_nanbox_f64(arg(0));
    let encoding = scope.root_nanbox_f64(encoding);
    let len = crate::buffer::store::length(addr) as i64;
    let end = if JSValue::from_bits(end.to_bits()).is_undefined() {
        len
    } else {
        let end = crate::builtins::js_number_coerce(end);
        // Saturating, like the offset; the search clamps both to the data.
        if end.is_nan() {
            0
        } else {
            end as i64
        }
    };
    let offset = crate::builtins::js_number_coerce(offset);
    let start = match (offset.is_nan(), last) {
        (true, true) => crate::buffer::SEARCH_TO_END,
        (true, false) => 0,
        (false, _) => offset as i64,
    };
    let (value, encoding) = (value.get_nanbox_f64(), encoding.get_nanbox_f64());
    let is_number = JSValue::from_bits(value.to_bits()).is_number();
    if !is_number && !is_any_string(value) && !is_buffer_target(value, false) {
        crate::validators::throw_invalid_arg_type(
            "value",
            "one of type number or string or an instance of Buffer or Uint8Array",
            value,
        );
    }
    // A non-string encoding (`undefined`, a number) searches as utf8.
    let enc = if is_number || !is_any_string(encoding) {
        0
    } else {
        if is_any_string(value) && crate::buffer::js_buffer_is_encoding(encoding) == 0 {
            throw_unknown_encoding(encoding);
        }
        crate::buffer::js_encoding_tag_from_value(encoding)
    };
    let buf = receiver.get_nanbox_f64();
    let at = if last {
        crate::buffer::buffer_last_index_of_in(buf, value, start, end, enc)
    } else {
        crate::buffer::buffer_index_of_in(buf, value, start, end, enc)
    };
    if method_name == "includes" {
        f64::from_bits(JSValue::bool(at >= 0).bits())
    } else {
        at as f64
    }
}

/// Whether `value` is an accepted `Buffer.prototype.copy/compare/equals`
/// target, answered from the one view classification
/// ([`super::view_brand::view_brand`]), and only for a view that carries the
/// byte storage the copy and compare routines then read
/// ([`super::view_brand::ViewBrand::has_storage`]). `copy` (`any_view`)
/// takes every `ArrayBufferView` (node's `ArrayBuffer.isView`), subclass
/// instances included; `compare`/`equals` take node's `isUint8Array` set: a
/// `Buffer`, a `Uint8Array` or an instance of a subclass of either. An
/// `ArrayBuffer`, key material, an object without view storage and every
/// non-view are rejected by both.
fn is_buffer_target(value: f64, any_view: bool) -> bool {
    super::view_brand::view_brand(value).is_some_and(|brand| {
        (any_view && brand.has_storage())
            || brand.typed_array_kind() == Some(crate::typedarray_hook_slots::KIND_UINT8)
    })
}

/// `Buffer.prototype.copy/compare/equals` reject a target outside
/// [`is_buffer_target`]'s set with `TypeError [ERR_INVALID_ARG_TYPE]` — and
/// without this guard a number/boolean argument's bit pattern is masked into a
/// bogus pointer and dereferenced (segfault). `name` is node's parameter name
/// (`target` / `otherBuffer`); `any_view` is set for `copy`.
fn validate_buffer_target(value: f64, name: &str, any_view: bool) {
    if is_buffer_target(value, any_view) {
        return;
    }
    crate::validators::throw_invalid_arg_type(name, "an instance of Buffer or Uint8Array", value);
}

/// Dispatch a Buffer / Uint8Array instance method call. Receiver address
/// is the raw heap pointer (already stripped of NaN-box tags). Routes
/// the Node-style numeric read/write/search/swap method family through
/// `crate::buffer` helpers; unknown methods return undefined.
/// Issue #639 followup: the method names `dispatch_buffer_method` recognizes,
/// kept as ONE list that generates both the predicate and the `'static` lookup.
/// `js_object_get_field_by_name`'s Buffer arm uses the predicate to decide
/// whether a non-length property read should synthesize a bound-method closure
/// (so duck-type tests like `typeof v.readUInt8 === "function"` pass and a
/// subsequent call dispatches through `js_native_call_method`).
///
/// Keep this list aligned with the `match method_name` arms below — every
/// arm there should be reachable from a method-as-value read.
macro_rules! buffer_method_names {
    ($($name:literal),+ $(,)?) => {
        pub fn is_buffer_method_name(name: &str) -> bool {
            matches!(name, $($name)|+)
        }

        /// The matched name as a `'static` string: the literal out of this
        /// list, never a borrow of `name`.
        ///
        /// `js_class_method_bind` captures the name *pointer* into the bound
        /// closure and `dispatch_bound_method` re-reads it at CALL time, so a
        /// caller that hands it bytes the caller owns gives the closure a
        /// pointer that outlives them. Codegen satisfies that contract with
        /// per-module rodata globals; runtime callers satisfy it with this.
        pub fn buffer_method_name_static(name: &str) -> Option<&'static str> {
            match name {
                $($name => Some($name),)+
                _ => None,
            }
        }
    };
}

buffer_method_names!(
    "toString",
    "inspect",
    "slice",
    "subarray",
    "set",
    "copy",
    "write",
    "toJSON",
    "export",
    "toCryptoKey",
    "fill",
    "equals",
    "compare",
    "indexOf",
    "lastIndexOf",
    "includes",
    "at",
    "swap16",
    "swap32",
    "swap64",
    // Issue #1206: explicit iterator-protocol surface.
    "values",
    "keys",
    "entries",
    // Object.prototype methods exposed on Buffer instances so
    // safer-buffer's `if (buffer.hasOwnProperty(...))` probe (and
    // similar duck-type tests in express / body-parser dependents)
    // resolve to a callable, not undefined. Without these,
    // `typeof buf.hasOwnProperty` is `"undefined"` and the
    // subsequent invocation throws "buffer.hasOwnProperty is not
    // a function" at express startup.
    "hasOwnProperty",
    "propertyIsEnumerable",
    "valueOf",
    "isPrototypeOf",
    "toLocaleString",
    "readUInt8",
    "readUint8",
    "readInt8",
    "readUInt16BE",
    "readUint16BE",
    "readUInt16LE",
    "readUint16LE",
    "readInt16BE",
    "readInt16LE",
    "readUInt32BE",
    "readUint32BE",
    "readUInt32LE",
    "readUint32LE",
    "readInt32BE",
    "readInt32LE",
    "readFloatBE",
    "readFloatLE",
    "readDoubleBE",
    "readDoubleLE",
    "readBigInt64BE",
    "readBigInt64LE",
    "readBigUInt64BE",
    "readBigUint64BE",
    "readBigUInt64LE",
    "readBigUint64LE",
    "readUIntBE",
    "readUintBE",
    "readUIntLE",
    "readUintLE",
    "readIntBE",
    "readIntLE",
    "writeUInt8",
    "writeUint8",
    "writeInt8",
    "writeUInt16BE",
    "writeUint16BE",
    "writeUInt16LE",
    "writeUint16LE",
    "writeInt16BE",
    "writeInt16LE",
    "writeUInt32BE",
    "writeUint32BE",
    "writeUInt32LE",
    "writeUint32LE",
    "writeInt32BE",
    "writeInt32LE",
    "writeFloatBE",
    "writeFloatLE",
    "writeDoubleBE",
    "writeDoubleLE",
    "writeBigInt64BE",
    "writeBigInt64LE",
    "writeBigUInt64BE",
    "writeBigUint64BE",
    "writeBigUInt64LE",
    "writeBigUint64LE",
    "writeUIntBE",
    "writeUintBE",
    "writeUIntLE",
    "writeUintLE",
    "writeIntBE",
    "writeIntLE",
    // #2901: TC39 Uint8Array base64/hex instance conversion APIs.
    "toBase64",
    "toHex",
    "setFromBase64",
    "setFromHex",
    // #2879: typed-array mutators that reach buffer dispatch for the
    // Uint8Array/Buffer shape.
    "copyWithin",
    // #2878: DataView numeric accessors. These resolve as bound-method
    // values on a DataView-marked buffer (so `typeof dv.getUint8 ===
    // "function"`); the call routes through `dispatch_buffer_method`.
    "getInt8",
    "getUint8",
    "getInt16",
    "getUint16",
    "getInt32",
    "getUint32",
    "getFloat32",
    "getFloat64",
    "setInt8",
    "setUint8",
    "setInt16",
    "setUint16",
    "setInt32",
    "setUint32",
    "setFloat32",
    "setFloat64",
    // #4365: DataView BigInt64/BigUint64 accessors (8-byte BigInt
    // read/write). Route through `dispatch_buffer_method` like the
    // other DataView numeric methods.
    "getBigInt64",
    "getBigUint64",
    "setBigInt64",
    "setBigUint64",
    // #10426: Node's internal fixed-encoding slice/write pair, present as
    // real own methods on `Buffer.prototype` (`buf.write(str, off, enc)` /
    // `buf.toString(enc, start, end)` dispatch through these internally in
    // Node; Perry exposes the same names so duck-typed reads and direct
    // calls both work, matching `Object.getOwnPropertyNames(Buffer.prototype)`).
    "asciiSlice",
    "asciiWrite",
    "base64Slice",
    "base64Write",
    "base64urlSlice",
    "base64urlWrite",
    "hexSlice",
    "hexWrite",
    "latin1Slice",
    "latin1Write",
    "ucs2Slice",
    "ucs2Write",
    "utf8Slice",
    "utf8Write",
);

/// Fixed encoding tag for one of Node's internal `Buffer.prototype`
/// `<encoding>Slice`/`<encoding>Write` methods (#10426). Tags match
/// `js_encoding_tag_from_value`'s numbering (0=utf8 … 6=utf16le/ucs2).
fn fixed_slice_write_encoding(method_name: &str) -> Option<i32> {
    Some(match method_name {
        "utf8Slice" | "utf8Write" => 0,
        "hexSlice" | "hexWrite" => 1,
        "base64Slice" | "base64Write" => 2,
        "base64urlSlice" | "base64urlWrite" => 3,
        "latin1Slice" | "latin1Write" => 4,
        "asciiSlice" | "asciiWrite" => 5,
        "ucs2Slice" | "ucs2Write" => 6,
        _ => return None,
    })
}

pub(super) unsafe fn buffer_secret_export_format(bits: f64) -> Option<String> {
    let options = JSValue::from_bits(bits.to_bits());
    if !options.is_pointer() {
        return None;
    }
    let obj = options.as_pointer::<ObjectHeader>();
    if (obj as usize) < 0x1000 {
        return None;
    }
    let key = crate::string::js_string_from_bytes(b"format".as_ptr(), 6);
    let val = js_object_get_field_by_name(obj, key);
    // Heap or inline SSO string (#11519): `"pem"`/`"der"`/`"jwk"` built at
    // runtime are short enough to be SSO.
    crate::string::with_string_value_bytes(f64::from_bits(val.bits()), |bytes| {
        String::from_utf8_lossy(bytes).to_ascii_lowercase()
    })
}

unsafe fn secret_key_jwk_object(buf_ptr: *mut crate::buffer::BufferHeader) -> f64 {
    let encoded = crate::buffer::bytes::no_gc(|scope| {
        let bytes =
            crate::buffer::bytes::bytes(crate::value::js_nanbox_pointer(buf_ptr as i64), scope)
                .expect("live secret key");
        perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    });
    let obj = js_object_alloc(0, 2);
    let kty_key = crate::string::js_string_from_bytes(b"kty".as_ptr(), 3);
    let kty_val = crate::string::js_string_from_bytes(b"oct".as_ptr(), 3);
    js_object_set_field_by_name(
        obj,
        kty_key,
        f64::from_bits(JSValue::string_ptr(kty_val).bits()),
    );
    let k_key = crate::string::js_string_from_bytes(b"k".as_ptr(), 1);
    let k_val = crate::string::js_string_from_bytes(encoded.as_ptr(), encoded.len() as u32);
    js_object_set_field_by_name(
        obj,
        k_key,
        f64::from_bits(JSValue::string_ptr(k_val).bits()),
    );
    f64::from_bits(JSValue::pointer(obj as *mut u8).bits())
}

unsafe fn js_string_from_value(bits: f64) -> Option<String> {
    // Heap or inline SSO string (#11519).
    crate::string::with_string_value_bytes(bits, |bytes| {
        std::str::from_utf8(bytes).ok().map(str::to_string)
    })
    .flatten()
}

unsafe fn object_field_string_value(obj_bits: f64, name: &[u8]) -> Option<String> {
    let raw = obj_bits.to_bits();
    if (raw >> 48) as u16 != 0x7FFD {
        return None;
    }
    let obj = (raw & 0x0000_FFFF_FFFF_FFFF) as *const ObjectHeader;
    if (obj as usize) < 0x1000 {
        return None;
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let val = js_object_get_field_by_name(obj, key);
    js_string_from_value(f64::from_bits(val.bits()))
}

unsafe fn secret_to_crypto_key(addr: usize, algorithm_bits: f64) -> f64 {
    let name = js_string_from_value(algorithm_bits)
        .or_else(|| object_field_string_value(algorithm_bits, b"name"))
        .unwrap_or_default();
    let upper = name.to_ascii_uppercase();
    let algo_id = match upper.as_str() {
        "HMAC" => 1,
        "AES-GCM" => 2,
        "AES-KW" => 3,
        "AES-CBC" => 4,
        "AES-CTR" => 5,
        "HKDF" => 6,
        "PBKDF2" => 7,
        "CHACHA20-POLY1305" => 15,
        "KMAC128" => 23,
        "KMAC256" => 24,
        "AES-OCB" => 25,
        _ => return f64::from_bits(JSValue::undefined().bits()),
    };
    let hash_name = object_field_string_value(algorithm_bits, b"hash")
        .or_else(|| {
            let raw = algorithm_bits.to_bits();
            if (raw >> 48) as u16 != 0x7FFD {
                return None;
            }
            let obj = (raw & 0x0000_FFFF_FFFF_FFFF) as *const ObjectHeader;
            let key = crate::string::js_string_from_bytes(b"hash".as_ptr(), 4);
            let hash_val = js_object_get_field_by_name(obj, key);
            object_field_string_value(f64::from_bits(hash_val.bits()), b"name")
        })
        .unwrap_or_else(|| "SHA-256".to_string());
    let hash_id = match hash_name.to_ascii_uppercase().replace('-', "").as_str() {
        "SHA1" => 1,
        "SHA256" => 2,
        "SHA384" => 3,
        "SHA512" => 4,
        _ => 2,
    };
    // `keyObject.toCryptoKey()` returns a NEW CryptoKey (node: `ko !== ck`),
    // and the KeyObject keeps being one. A buffer's flavor is its GC type
    // (#10694), so the key bytes go into a fresh cell carrying the CryptoKey
    // brand rather than re-branding the KeyObject's own cell.
    let input = crate::value::js_nanbox_pointer(addr as i64);
    let value = crate::buffer::bytes::copy_value(crate::buffer::bytes::Brand::CryptoKey, input)
        .expect("live key bytes");
    let out = JSValue::from_bits(value.to_bits()).as_pointer::<crate::buffer::BufferHeader>();
    crate::buffer::set_crypto_key_meta(out as usize, algo_id, hash_id, 1);
    f64::from_bits(JSValue::pointer(out as *mut u8).bits())
}

/// `toString(encoding, start, end)` on a Node Buffer: the one decode both
/// the method call (`buf.toString(..)`, [`dispatch_buffer_method`]) and the
/// `Buffer.prototype.toString` member
/// (`callable_exports::buffer_prototype_to_string`) run.
pub(crate) unsafe fn buffer_to_string_call(
    buf_ptr: *mut crate::buffer::BufferHeader,
    args: crate::gc::RootedArgs<'_>,
) -> f64 {
    use crate::buffer::{
        js_buffer_to_string, js_buffer_to_string_range, js_encoding_tag_from_value,
    };
    use crate::builtins::{js_ge, js_gt, js_le, js_to_integer_or_infinity};

    let string = |ptr| f64::from_bits(JSValue::string_ptr(ptr).bits());
    if args.is_empty() {
        return string(js_buffer_to_string(buf_ptr, 0));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let buffer = scope.root_raw_mut_ptr(buf_ptr);
    let len = crate::buffer::store::raw_length(buf_ptr as usize) as f64;
    let empty = || string(crate::string::js_get_empty_string().cast_mut());
    // Each comparison and Math.trunc in lib/buffer.js performs its own
    // conversion. A valueOf can change the next result, throw, or collect.
    let at = |i| JSValue::from_bits(args.at(i).to_bits());
    let start = if args.len() < 2 || js_le(at(1), JSValue::number(0.0)).as_bool() {
        0.0
    } else if js_ge(at(1), JSValue::number(len)).as_bool() {
        return empty();
    } else {
        js_to_integer_or_infinity(args.at(1))
    };
    let end =
        if args.len() < 3 || at(2).is_undefined() || js_gt(at(2), JSValue::number(len)).as_bool() {
            len
        } else {
            js_to_integer_or_infinity(args.at(2))
        };
    if end <= start {
        return empty();
    }
    let enc = if at(0).is_undefined() {
        0
    } else {
        // getEncodingOps uses encoding + '' only after the empty-range exits.
        let name = if is_buffer_dispatch_string(args.at(0)) {
            args.at(0)
        } else {
            crate::value::js_dynamic_string_or_number_add(args.at(0), empty())
        };
        let name = scope.root_nanbox_f64(name);
        if crate::buffer::js_buffer_is_encoding(name.get_nanbox_f64()) == 0 {
            throw_unknown_encoding(string(crate::builtins::js_template_string_coerce(
                args.at(0),
            )));
        }
        js_encoding_tag_from_value(name.get_nanbox_f64())
    };
    // A later conversion can invalidate an earlier bounds check.
    if start < 0.0 || end > len {
        crate::validators::received::throw_range_error_with_code("Index out of range");
    }
    buffer.with_mut_ptr::<crate::buffer::BufferHeader, _>(|buf| {
        string(js_buffer_to_string_range(
            buf,
            enc,
            start as i32,
            end as i32,
        ))
    })
}

/// `ArrayBuffer.prototype.slice` / `SharedArrayBuffer.prototype.slice` on a
/// brand-checked receiver (the prototype thunks call this; an instance call
/// reaches them through the prototype member). ToIntegerOrInfinity on
/// `start` and `end` (an object argument's `valueOf` runs, left to right),
/// then ArrayBufferSpeciesCreate, then the copy. A detached ArrayBuffer
/// refuses with a TypeError before and after the species lookup.
pub(crate) unsafe fn array_buffer_slice(addr: usize, args: crate::gc::RootedArgs<'_>) -> f64 {
    let shared = crate::buffer::is_shared_array_buffer(addr);
    let index = |v: f64| -> i32 {
        let n = crate::builtins::js_number_coerce(v);
        if n.is_nan() {
            return 0;
        }
        let t = n.trunc();
        if t >= i32::MAX as f64 {
            i32::MAX
        } else if t <= i32::MIN as f64 {
            i32::MIN
        } else {
            t as i32
        }
    };
    let detached_error = || {
        crate::collection_iter::throw_type_error(
            "Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer",
        )
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let buffer = scope.root_raw_mut_ptr(addr as *mut crate::buffer::BufferHeader);
    let detached = || {
        !shared
            && buffer.with_mut_ptr::<crate::buffer::BufferHeader, _>(|buf| {
                crate::buffer::is_detached_buffer(buf as usize)
            })
    };
    if detached() {
        detached_error();
    }
    let len = buffer.with_mut_ptr::<crate::buffer::BufferHeader, _>(|buf| {
        crate::buffer::store::length(buf as usize) as i32
    });
    let start = index(args.first().unwrap_or(0.0));
    let end = match args.get(1) {
        Some(v) if !JSValue::from_bits(v.to_bits()).is_undefined() => index(v),
        _ => len,
    };
    // SpeciesConstructor is observed only after BOTH index coercions. It may
    // run getters and collect, so the buffer is re-read from its handle.
    buffer.with_mut_ptr::<crate::buffer::BufferHeader, _>(|buf| {
        super::global_this::validate_array_buffer_species_constructor(buf as usize)
    });
    if detached() {
        detached_error();
    }
    let result = buffer.with_mut_ptr::<crate::buffer::BufferHeader, _>(|buf| {
        crate::buffer::buffer_slice_copy(buf, start, end)
    });
    f64::from_bits(JSValue::pointer(result as *mut u8).bits())
}

/// `[[Get]](buf, name)` for an own member `name` of `Buffer.prototype`, on
/// the Buffer at `addr`, once the program has written that prototype: its own
/// shadow bit (`prototype_unwritten(Buffer)`, which reads clear through the
/// stand-in until `Buffer.prototype` is built). `None` while it is unwritten,
/// for a receiver that is not a Buffer, for a name that is not such a member
/// (an inherited `%TypedArray%` member is not this fact). A builtin member the
/// lookup still finds is returned as that same closure, so its identity
/// matches `Buffer.prototype[name]`; a caller that dispatches checks
/// `is_buffer_prototype_method_thunk` itself. The receiver's own properties
/// are the caller's, read before this.
#[inline(always)]
pub(crate) fn buffer_written_member(addr: usize, name: &str) -> Option<JSValue> {
    if crate::object::builtin_proto::prototype_unwritten(
        crate::object::builtin_proto::BuiltinProto::Buffer,
    ) {
        return None;
    }
    crate::typedarray_hook_slots::buffer_written_member(addr, name)
}

/// Canonical `Buffer.prototype` method closure for an unwritten prototype
/// (#10527). Callers must check own properties and [`buffer_written_member`]
/// first.
#[inline(always)]
pub(crate) fn buffer_prototype_method(addr: usize, name: &str) -> Option<JSValue> {
    crate::typedarray_hook_slots::buffer_prototype_method_value(addr, name)
}

/// The name dispatch once the program has written `Buffer.prototype`, linked
/// through the typed-array hook group (`dispatch_buffer_method` reaches it
/// behind the shadow bit). A Buffer's own property and a non-Buffer receiver
/// are [`dispatch_builtin_buffer_method`]'s. A builtin member the lookup
/// finds runs the body it names, which an aliasing write can make differ from
/// `name`; any other own member of `Buffer.prototype` is what
/// `[[Get]](buf, name)` finds, called with the Buffer as `this`.
///
/// # Safety
/// As [`dispatch_buffer_method`].
pub(crate) unsafe fn dispatch_written_buffer_lookup(
    addr: usize,
    method_name: &str,
    args: crate::gc::RootedArgs<'_>,
) -> f64 {
    if !crate::buffer::buffer_has_own_prop(addr, method_name) {
        if let Some(member) = buffer_written_member_lookup(addr, method_name) {
            if let Some(builtin) =
                crate::object::native_module::callable_exports::buffer_prototype_thunk_method(
                    member,
                )
            {
                return dispatch_builtin_buffer_body(addr, builtin, args, false);
            }
            let buf_f64 = f64::from_bits(JSValue::pointer(addr as *mut u8).bits());
            return call_buffer_member(member, buf_f64, &args.to_vec());
        }
    }
    dispatch_builtin_buffer_method(addr, method_name, args)
}

/// The lookup behind [`buffer_written_member`], linked through the typed-array
/// hook group.
pub(crate) fn buffer_written_member_lookup(addr: usize, name: &str) -> Option<JSValue> {
    if !crate::buffer::is_node_buffer(addr)
        || !crate::object::native_module::callable_exports::is_buffer_prototype_member(name)
    {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(addr as *mut u8).bits()));
    let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ));
    let raw = || crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64()) as usize;
    let proto_bits = crate::object::prototype_chain::object_static_prototype(raw())
        .unwrap_or_else(|| crate::object::builtin_prototype_value("Buffer").to_bits());
    let value = key.with_const_ptr(|key: *const crate::StringHeader| {
        crate::object::prototype_chain::resolve_inherited_field_from_prototype(
            raw(),
            proto_bits,
            key,
        )
        .unwrap_or_else(JSValue::undefined)
    });
    Some(value)
}

/// Call the member [`buffer_written_member`] found, with the Buffer as `this`.
fn call_buffer_member(member: JSValue, buf_f64: f64, args: &[f64]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(buf_f64);
    let member = scope.root_nanbox_f64(f64::from_bits(member.bits()));
    if matches!(
        member.get_nanbox_f64().to_bits(),
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
    ) {
        crate::closure::throw_not_callable();
    }
    match crate::collection_iter::call_with_this_capturing_throw(
        member.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
        args,
    ) {
        Ok(value) => value,
        Err(error) => crate::exception::rethrow_caught(error),
    }
}

/// The name dispatch of a method call on the Buffer (or view) at `addr`.
/// BUFEQ: once the program has written `Buffer.prototype` (its own shadow bit,
/// clear through the stand-in until it is built), a Buffer's own member of
/// that prototype is what `[[Get]](buf, name)` finds: the dispatch is then the
/// typed-array group's [`dispatch_written_buffer_lookup`]. One bit test
/// selects it or the builtin dispatch, which stays its own body.
///
/// # Safety
/// `addr` is a live Buffer or buffer view; `args_ptr` names `args_len` values
/// (or is null).
pub unsafe fn dispatch_buffer_method(
    addr: usize,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    // The entry's roots: a conversion in a body can collect, the caller's buffer
    // is not rewritten, and a temporary receiver has no other root.
    let scope = crate::gc::RuntimeHandleScope::new();
    scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(addr as *mut u8).bits()));
    let args = unsafe { scope.root_args_raw(args_ptr, args_len) };
    crate::typedarray_hook_slots::buffer_dispatch()(addr, method_name, args)
}

/// The body of [`dispatch_buffer_method`], reached through its install.
///
/// # Safety
/// As [`dispatch_buffer_method`].
#[inline(never)]
pub(crate) unsafe fn dispatch_installed_buffer_method(
    addr: usize,
    method_name: &str,
    args: crate::gc::RootedArgs<'_>,
) -> f64 {
    // One test selects the body; both run with this call's own arguments.
    let dispatch: BufferDispatch = if crate::object::builtin_proto::prototype_unwritten(
        crate::object::builtin_proto::BuiltinProto::Buffer,
    ) {
        dispatch_builtin_buffer_method
    } else {
        crate::typedarray_hook_slots::written_buffer_dispatch()
    };
    dispatch(addr, method_name, args)
}

/// A `Buffer.prototype` builtin method called on a Node Buffer that owns no
/// property and keeps `Buffer.prototype` as its `[[Prototype]]`: the
/// method's name dispatch, or `None` for every other receiver and name.
///
/// Own properties and a custom prototype live only in the cell's bag, so a
/// cell without one (an owner with link 0, a view linked straight to its
/// owner) has neither, and `[[Get]](buf, name)` finds the member of
/// `Buffer.prototype`. [`dispatch_buffer_method`] then answers it as the
/// generic method-call path would after its probes, none of which claims
/// such a receiver.
///
/// # Safety
/// `object` is any value; `args_ptr` names `args_len` values (or is null).
#[inline]
pub(crate) unsafe fn try_plain_buffer_method(
    object: f64,
    name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let receiver = JSValue::from_bits(object.to_bits());
    if !receiver.is_pointer() {
        return None;
    }
    // The receiver's kind first: every pointer receiver of the by-name tower
    // passes here, and the name test below is a scan of the Buffer
    // prototype's member list. Both tests only read, so their order does not
    // change which receiver this claims.
    let addr = receiver.as_pointer::<u8>() as usize;
    let header = crate::value::addr_class::try_read_gc_header(addr)?;
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return None;
    }
    let obj_type = crate::buffer::header::byte_cell_type(addr)?;
    if obj_type & !crate::codegen_abi::BYTES_TYPE_VIEW != crate::gc::GC_TYPE_BUFFER
        || !crate::object::native_module::callable_exports::is_buffer_prototype_member(name)
        || !crate::buffer::store::bag(addr).is_null()
        || !crate::buffer::is_node_buffer(addr)
    {
        return None;
    }
    Some(dispatch_buffer_method(addr, name, args_ptr, args_len))
}

/// The signature of [`dispatch_buffer_method`] and of the bodies it selects.
pub(crate) type BufferDispatch = unsafe fn(usize, &str, crate::gc::RootedArgs<'_>) -> f64;

/// `%TypedArray%.prototype.copyWithin(target, start, end)` over a Buffer or
/// `Uint8Array` byte cell, whose elements are single bytes: a memmove of the
/// selected range. Returns the receiver. An undefined `end` is the length.
///
/// The index coercions can run user `valueOf`, so the range is clamped to the
/// bytes the view spans after them, not to the length read before.
pub(crate) unsafe fn byte_view_copy_within(view: f64, target: f64, start: f64, end: f64) -> f64 {
    // The entry's roots: converting one index can collect, which moves the
    // others and leaves a temporary receiver without a root.
    let scope = crate::gc::RuntimeHandleScope::new();
    scope.root_nanbox_f64(view);
    unsafe { byte_view_copy_within_rooted(view, scope.root_args(&[target, start, end])) }
}

/// [`byte_view_copy_within`] on rooted operands; the caller roots `view`.
unsafe fn byte_view_copy_within_rooted(view: f64, args: crate::gc::RootedArgs<'_>) -> f64 {
    let addr = (view.to_bits() & crate::value::POINTER_MASK) as usize;
    let len = crate::buffer::store::validated_length(addr) as i64;
    let rel = |v: f64| -> i64 {
        let n = crate::builtins::js_number_coerce(v);
        if n.is_nan() {
            return 0;
        }
        if !n.is_finite() {
            return if n > 0.0 { len } else { 0 };
        }
        let idx = n.trunc() as i64;
        if idx < 0 {
            (len + idx).max(0)
        } else {
            idx.min(len)
        }
    };
    let to = rel(args.get(0).unwrap_or(0.0));
    let from = rel(args.get(1).unwrap_or(0.0));
    let final_ = if JSValue::from_bits(args.at(2).to_bits()).is_undefined() {
        len
    } else {
        rel(args.at(2))
    };
    let count = (final_ - from).min(len - to);
    if count > 0 {
        crate::buffer::bytes::no_gc(|scope| {
            crate::buffer::bytes::bytes_mut(view, scope).map(|data| {
                let span = data.len() as i64;
                let count = count.min(span - from).min(span - to);
                if count > 0 {
                    data.copy_within(from as usize..(from + count) as usize, to as usize);
                }
            })
        })
        .unwrap_or_else(|_| crate::buffer::store::invalid_view());
    }
    view
}

/// The builtin name dispatch: the receiver's own property, the `#BUFNS` view
/// members, then the Buffer and typed-array method bodies by name.
pub(crate) unsafe fn dispatch_builtin_buffer_method(
    addr: usize,
    method_name: &str,
    args: crate::gc::RootedArgs<'_>,
) -> f64 {
    dispatch_builtin_buffer_body(addr, method_name, args, true)
}

/// [`dispatch_builtin_buffer_method`]; `own_lookup` false runs the builtin
/// body even when the receiver owns a member of that name, as a call through
/// a `Buffer.prototype` closure does.
#[inline(never)]
pub(crate) unsafe fn dispatch_builtin_buffer_body(
    addr: usize,
    method_name: &str,
    args: crate::gc::RootedArgs<'_>,
    own_lookup: bool,
) -> f64 {
    let buf_f64 = f64::from_bits(JSValue::pointer(addr as *mut u8).bits());
    let buf_ptr = addr as *mut crate::buffer::BufferHeader;
    // An OWN property shadows the prototype method of the same name (Node's
    // Buffer is an ordinary Uint8Array). mysql2's `MockBuffer` overwrites the
    // write methods of a zero-length Buffer with a no-op to MEASURE a packet
    // before allocating it; dispatching the native method regardless would
    // write into the empty buffer and throw RangeError [ERR_OUT_OF_RANGE].
    // The same walk of the bag answers whether the cell owns `constructor` or
    // a [[Prototype]] link: the cell's half of the species proof that
    // `slice` / `subarray` below take.
    let [own_method, own_ctor, own_proto] = crate::buffer::store::bag_holds_each(
        crate::buffer::store::bag(addr),
        [
            method_name.as_bytes(),
            b"constructor",
            crate::buffer::store::PROTOTYPE_KEY.as_bytes(),
        ],
    );
    if own_method && own_lookup {
        let own_scope = crate::gc::RuntimeHandleScope::new();
        let own_receiver = own_scope.root_nanbox_f64(buf_f64);
        let own = crate::buffer::buffer_read_own_prop(addr, method_name)
            .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
        let own = own_scope.root_nanbox_f64(own);
        let own_value = own.get_nanbox_f64();
        let own_js = JSValue::from_bits(own_value.to_bits());
        if own_js.is_undefined() || own_js.is_null() {
            crate::closure::throw_not_callable();
        }
        return match crate::collection_iter::call_with_this_capturing_throw(
            own_value,
            own_receiver.get_nanbox_f64(),
            &args.to_vec(),
        ) {
            Ok(value) => value,
            Err(error) => crate::exception::rethrow_caught(error),
        };
    }
    // #BUFNS: an ArrayBuffer / SharedArrayBuffer / DataView is an ordinary
    // object. Every method call is the receiver's [[Get]] (own, then its
    // [[Prototype]] chain) called with the view as `this`, as in node: the
    // kind's own members are the prototype thunks, so a member the program
    // replaced (`DataView.prototype.getInt8 = f`) is the one called. A Buffer
    // method (`dv.subarray`) is not a member: "is not a function".
    if crate::buffer::is_non_indexed_buffer_view(addr) {
        if method_name.starts_with("__perry_") {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(buf_f64);
        let key =
            crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
        let raw = crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64()) as usize;
        let value = crate::object::view_get(raw as *const ObjectHeader, key);
        let value = scope.root_nanbox_f64(f64::from_bits(value.bits()));
        if value.get_nanbox_f64().to_bits() == crate::value::TAG_UNDEFINED
            || value.get_nanbox_f64().to_bits() == crate::value::TAG_NULL
        {
            let kind = crate::object::view_kind_name(raw);
            crate::error::js_throw_type_error_not_a_function(
                kind.as_ptr(),
                kind.len(),
                method_name.as_ptr(),
                method_name.len(),
            )
        }
        return match crate::collection_iter::call_with_this_capturing_throw(
            value.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            &args.to_vec(),
        ) {
            Ok(value) => value,
            Err(error) => crate::exception::rethrow_caught(error),
        };
    }
    let arg_i32 = |i: usize| -> i32 {
        if i < args.len() {
            // 7.1.5 ToIntegerOrInfinity( ToNumber( arg ) ): an object operand
            // runs its `valueOf` (the sibling Array `slice` conversion).
            crate::array::array_slice_value_to_index(args.at(i))
        } else {
            0
        }
    };
    let arg_or_zero = |i: usize| -> f64 {
        if i < args.len() {
            args.at(i)
        } else {
            0.0
        }
    };
    let arg_or_undefined = |i: usize| -> f64 {
        if i < args.len() {
            args.at(i)
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
    };
    let i32_bool = |b: i32| f64::from_bits(JSValue::bool(b != 0).bits());
    let i32_num = |n: i32| n as f64;
    // The numeric accessors take at most three operands and root them before
    // they convert one.
    let operands = [args.at(0), args.at(1), args.at(2)];
    let operands = &operands[..args.len().min(3)];
    if let Some(value) = crate::buffer::dispatch_numeric_read(buf_f64, method_name, operands) {
        return value;
    }
    if let Some(next_offset) = crate::buffer::dispatch_numeric_write(buf_f64, method_name, operands)
    {
        return next_offset;
    }

    match method_name {
        // `length` is the inherited `%TypedArray%.prototype` accessor of a
        // Buffer or Uint8Array, never a method: `buf.length()` calls the
        // Number it returns, a TypeError (ECMA-262 7.3.14 Call). A member
        // READ that reaches the by-name dispatcher answers in
        // `js_native_call_method_nullsafe`.
        "length" => crate::error::js_throw_type_error_not_a_function(
            std::ptr::null(),
            0,
            method_name.as_ptr(),
            method_name.len(),
        ),
        "toString" if crate::buffer::is_secret_key(addr) => {
            let s = crate::string::js_string_from_bytes(b"[object KeyObject]".as_ptr(), 18);
            f64::from_bits(JSValue::string_ptr(s).bits())
        }
        // A plain `Uint8Array` inherits `%TypedArray%.prototype.toString`
        // (the element join, arguments ignored); only `Buffer.prototype`
        // overrides it with the encoding-aware decode below.
        "toString"
            if crate::buffer::buffer_brand(addr)
                == Some(crate::buffer::BufferBrand::Uint8Array) =>
        {
            super::typed_array_proto_thunks::uint8_array_to_string(addr)
        }
        "toString" => buffer_to_string_call(buf_ptr, args),
        // TC39 Uint8Array base64/hex conversion APIs (#2901). Perry aliases
        // Uint8Array → Buffer, so these instance methods reach buffer dispatch.
        "toBase64" => {
            let opts = arg_or_undefined(0);
            let s = crate::buffer::js_u8_to_base64(addr as i64, opts);
            f64::from_bits(JSValue::string_ptr(s).bits())
        }
        "toHex" => {
            let s = crate::buffer::js_u8_to_hex(addr as i64);
            f64::from_bits(JSValue::string_ptr(s).bits())
        }
        "setFromBase64" => {
            let str_handle = arg_or_undefined(0).to_bits() as i64;
            let opts = arg_or_undefined(1);
            crate::buffer::js_u8_set_from_base64(addr as i64, str_handle, opts)
        }
        "setFromHex" => {
            let str_handle = arg_or_undefined(0).to_bits() as i64;
            crate::buffer::js_u8_set_from_hex(addr as i64, str_handle)
        }
        "inspect" => {
            crate::builtins::js_util_inspect(buf_f64, f64::from_bits(crate::value::TAG_UNDEFINED))
        }
        // A `Uint8Array` takes `%TypedArray%.prototype.slice` / `subarray`
        // (ToIntegerOrInfinity, TypedArraySpeciesCreate); a Node `Buffer`
        // keeps its own same-brand result below.
        "slice" | "subarray" if crate::buffer::is_uint8array_buffer(addr) => {
            super::typed_array_proto_thunks::uint8_slice_method(
                addr,
                method_name,
                args,
                !own_ctor && !own_proto,
            )
        }
        "slice" | "subarray" => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let buffer = scope.root_raw_mut_ptr(buf_ptr);
            let len = buffer.with_mut_ptr::<crate::buffer::BufferHeader, _>(|buf| {
                crate::buffer::store::length(buf as usize) as i32
            });
            let start = arg_i32(0);
            let end = if args.len() >= 2 && !JSValue::from_bits(args.at(1).to_bits()).is_undefined()
            {
                arg_i32(1)
            } else {
                len
            };
            let source_is_uint8array = crate::buffer::is_uint8array_buffer(addr);
            let result = buffer.with_mut_ptr::<crate::buffer::BufferHeader, _>(|buf| {
                if method_name == "slice" && source_is_uint8array {
                    crate::buffer::buffer_slice_copy(buf, start, end)
                } else {
                    crate::buffer::js_buffer_slice(buf, start, end)
                }
            });
            // #10873 (ES2024 %TypedArray%.prototype.subarray): a subarray of a
            // length-tracking view taken WITHOUT an `end` is itself
            // length-tracking; with an `end` it is fixed-length (the default
            // every view over a resizable buffer is registered with).
            if method_name == "subarray"
                && (args.len() < 2 || JSValue::from_bits(args.at(1).to_bits()).is_undefined())
                && crate::buffer::view::is_length_tracking(addr)
            {
                crate::buffer::view::mark_length_tracking(result as usize);
            }
            f64::from_bits(JSValue::pointer(result as *mut u8).bits())
        }
        "set" => {
            let source = args
                .first()
                .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
            crate::buffer::js_buffer_set_from_value(buf_ptr, source, arg_or_zero(1))
        }
        // #2879: `Uint8Array.prototype.copyWithin` — Buffer/Uint8Array elements
        // are single bytes, so copy at byte granularity. Returns the receiver.
        "copyWithin" => byte_view_copy_within_rooted(buf_f64, args),
        // Issue #1206: explicit iterator-protocol surface. Each helper
        // returns a Buffer-iterator object whose `.next()` is dispatched
        // through `dispatch_buffer_iterator_method` in `iter.rs`.
        "values" => crate::buffer::js_buffer_values(buf_f64),
        "keys" => crate::buffer::js_buffer_keys(buf_f64),
        "entries" => crate::buffer::js_buffer_entries(buf_f64),
        // `src.copy(dst, targetStart?, sourceStart?, sourceEnd?)` — mirrors
        // Node's Buffer.prototype.copy. Returns the number of bytes copied.
        "copy" => {
            if args.is_empty() {
                validate_buffer_target(f64::from_bits(crate::value::TAG_UNDEFINED), "target", true);
            }
            validate_buffer_target(args.at(0), "target", true);
            let dst_bits = args.at(0).to_bits();
            let dst_addr = if (dst_bits >> 48) >= 0x7FF8 {
                dst_bits & 0x0000_FFFF_FFFF_FFFF
            } else {
                dst_bits
            };
            let dst_ptr = dst_addr as *mut crate::buffer::BufferHeader;
            let target_start = if args.len() >= 2 { arg_i32(1) } else { 0 };
            let source_start = if args.len() >= 3 { arg_i32(2) } else { 0 };
            let source_end = if args.len() >= 4 {
                arg_i32(3)
            } else {
                crate::buffer::store::raw_length(buf_ptr as usize) as i32
            };
            crate::buffer::js_buffer_copy(buf_ptr, dst_ptr, target_start, source_start, source_end)
                as f64
        }
        // #10426: Node's internal `<encoding>Slice(start, end)` /
        // `<encoding>Write(string, offset, length)` pair — the same
        // operation as `toString(encoding, start, end)` / `write(string,
        // offset, length, encoding)` with the encoding fixed by the method
        // name instead of an argument.
        "asciiSlice" | "base64Slice" | "base64urlSlice" | "hexSlice" | "latin1Slice"
        | "ucs2Slice" | "utf8Slice" => {
            let enc = fixed_slice_write_encoding(method_name).unwrap_or(0);
            let len = crate::buffer::store::raw_length(buf_ptr as usize) as i32;
            let start = if !args.is_empty() { arg_i32(0) } else { 0 };
            let end = if args.len() >= 2 { arg_i32(1) } else { len };
            let str_ptr = crate::buffer::js_buffer_to_string_range(buf_ptr, enc, start, end);
            f64::from_bits(JSValue::string_ptr(str_ptr).bits())
        }
        "asciiWrite" | "base64Write" | "base64urlWrite" | "hexWrite" | "latin1Write"
        | "ucs2Write" | "utf8Write" => {
            if args.is_empty() || !is_buffer_dispatch_string(args.at(0)) {
                throw_buffer_type_error_with_code(
                    "argument must be a string",
                    "ERR_INVALID_ARG_TYPE",
                );
            }
            let enc = fixed_slice_write_encoding(method_name).unwrap_or(0);
            let offset = if args.len() >= 2 { arg_i32(1) } else { 0 };
            let max_len = if args.len() >= 3 {
                arg_i32(2)
            } else {
                crate::buffer::store::raw_length(buf_ptr as usize) as i32 - offset
            };
            // Read after the conversions above: they can collect.
            let str_ptr = buffer_dispatch_string_ptr(args.at(0));
            crate::buffer::js_buffer_write_len(buf_ptr, str_ptr, offset, max_len, enc) as f64
        }
        "toJSON" => crate::buffer::js_buffer_to_json(buf_f64),
        // `buf.write(string, offset?, length?, encoding?)` — writes the
        // utf8/hex/base64 encoding of `string` into `buf` at `offset`.
        // Returns the number of bytes written.
        "write" => {
            if args.is_empty() || !is_buffer_dispatch_string(args.at(0)) {
                throw_buffer_type_error_with_code(
                    "argument must be a string",
                    "ERR_INVALID_ARG_TYPE",
                );
            }
            let (offset, max_len, enc) = buffer_write_args(
                crate::buffer::store::raw_length(buf_ptr as usize) as i32,
                args.tail(1),
            );
            // Read after the conversions above: they can collect.
            let str_ptr = buffer_dispatch_string_ptr(args.at(0));
            crate::buffer::js_buffer_write_len(buf_ptr, str_ptr, offset, max_len, enc) as f64
        }
        "export" if crate::buffer::is_secret_key(addr) => {
            let format = args.first().and_then(|v| buffer_secret_export_format(v));
            if matches!(format.as_deref(), Some("jwk")) {
                return secret_key_jwk_object(buf_ptr);
            }
            crate::buffer::bytes::copy_value(
                crate::buffer::bytes::Brand::Buffer,
                crate::value::js_nanbox_pointer(addr as i64),
            )
            .expect("live key bytes")
        }
        "toCryptoKey" if crate::buffer::is_secret_key(addr) && !args.is_empty() => {
            secret_to_crypto_key(addr, args.at(0))
        }
        "fill" => {
            let value = args
                .first()
                .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
            // A plain Uint8Array is a typed array: %TypedArray%.prototype.fill
            // (reached through the typed-array hook, so a binary without typed
            // arrays does not link it), not Buffer.prototype.fill.
            if !crate::buffer::is_node_buffer(addr) {
                let arg = |i: usize| args.get(i);
                let result = crate::typedarray_hook_slots::js_typed_array_fill(
                    buf_ptr as *mut crate::typedarray::TypedArrayHeader,
                    value,
                    arg(1).is_some() as i32,
                    arg(1).unwrap_or(f64::NAN),
                    arg(2).is_some() as i32,
                    arg(2).unwrap_or(f64::NAN),
                );
                if !result.is_null() {
                    return f64::from_bits(JSValue::pointer(result as *mut u8).bits());
                }
            }
            // `fill(string, [offset[, end]], encoding)`: the encoding takes the
            // place of the arguments left out before it.
            let is_string = |i: usize| args.get(i).is_some_and(is_buffer_dispatch_string);
            let no_offset = JSValue::from_bits(args.at(1).to_bits()).is_undefined();
            let encoding = if !is_string(0) {
                None
            } else if no_offset || is_string(1) {
                Some(1)
            } else if is_string(2) {
                Some(2)
            } else {
                Some(3)
            };
            let enc = encoding
                .and_then(|i| args.get(i))
                .map_or(0, |name| fill_encoding_tag(args.at(0), name));
            // Read after the encoding, whose `toString` may resize the buffer.
            let len = crate::buffer::store::raw_length(buf_ptr as usize) as f64;
            let (start, end) = if no_offset || encoding == Some(1) {
                (0.0, len)
            } else {
                use crate::validators::{validate_integer, MAX_SAFE_INTEGER};
                let start = validate_integer(args.at(1), "offset", 0.0, MAX_SAFE_INTEGER);
                let no_end = JSValue::from_bits(args.at(2).to_bits()).is_undefined();
                let end = if no_end || encoding == Some(2) {
                    len
                } else {
                    validate_integer(args.at(2), "end", 0.0, len)
                };
                if start >= end {
                    return buf_f64;
                }
                (start, end)
            };
            let result = crate::buffer::js_buffer_fill_value_range(
                buf_ptr,
                args.at(0),
                start as i32,
                end as i32,
                enc,
            );
            f64::from_bits(JSValue::pointer(result as *mut u8).bits())
        }
        // A secret KeyObject is a buffer cell, but its `equals` is
        // `KeyObject.prototype.equals`, not `Buffer.prototype.equals`.
        "equals" if crate::buffer::is_secret_key(addr) => {
            let other = args
                .first()
                .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
            let other_addr = crate::value::addr_class::object_ref_addr(other);
            if other_addr != 0 && crate::buffer::is_secret_key(other_addr) {
                return i32_bool(crate::buffer::js_buffer_equals(
                    buf_ptr,
                    other_addr as *const crate::buffer::BufferHeader,
                ));
            }
            if crate::string::asymmetric_key_meta(other).is_none() {
                crate::validators::throw_invalid_arg_type(
                    "otherKeyObject",
                    "an instance of KeyObject",
                    other,
                );
            }
            i32_bool(0)
        }
        "equals" => {
            validate_buffer_target(
                args.first()
                    .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED)),
                "otherBuffer",
                false,
            );
            let other_bits = args.at(0).to_bits();
            let other_addr = if (other_bits >> 48) >= 0x7FF8 {
                other_bits & 0x0000_FFFF_FFFF_FFFF
            } else {
                other_bits
            };
            let other = other_addr as *const crate::buffer::BufferHeader;
            i32_bool(crate::buffer::js_buffer_equals(buf_ptr, other))
        }
        "compare" => {
            validate_buffer_target(
                args.first()
                    .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED)),
                "target",
                false,
            );
            let other_bits = args.at(0).to_bits();
            let other_addr = if (other_bits >> 48) >= 0x7FF8 {
                other_bits & 0x0000_FFFF_FFFF_FFFF
            } else {
                other_bits
            };
            let other = other_addr as *const crate::buffer::BufferHeader;
            if args.len() >= 2 {
                let target_len = if other.is_null() {
                    0
                } else {
                    crate::buffer::store::raw_length(other as usize) as i32
                };
                let source_len = crate::buffer::store::raw_length(buf_ptr as usize) as i32;
                let arg_i32_or = |i: usize, default: i32| -> i32 {
                    if i < args.len() {
                        let value = JSValue::from_bits(args.at(i).to_bits());
                        if value.is_undefined() {
                            default
                        } else {
                            args.at(i) as i32
                        }
                    } else {
                        default
                    }
                };
                i32_num(crate::buffer::js_buffer_compare_range(
                    buf_ptr,
                    other,
                    arg_i32_or(1, 0),
                    arg_i32_or(2, target_len),
                    arg_i32_or(3, 0),
                    arg_i32_or(4, source_len),
                ))
            } else {
                i32_num(crate::buffer::js_buffer_compare(buf_ptr, other))
            }
        }
        // A plain `Uint8Array` (or a subclass instance) has
        // `%TypedArray%.prototype`'s search methods: only a Number equal to an
        // element matches, and the `fromIndex` is ToIntegerOrInfinity.
        "indexOf" | "lastIndexOf" | "includes" if !crate::buffer::is_node_buffer(addr) => {
            crate::object::typed_array_proto_thunks::dispatch_uint8_buffer_method(
                addr,
                method_name,
                args,
            )
            .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
        }
        "indexOf" | "lastIndexOf" | "includes" => node_buffer_search(addr, method_name, args),
        "at" => crate::buffer::buffer_at(addr, arg_or_zero(0)),
        "swap16" => {
            crate::buffer::js_buffer_swap16(buf_f64);
            buf_f64
        }
        "swap32" => {
            crate::buffer::js_buffer_swap32(buf_f64);
            buf_f64
        }
        "swap64" => {
            crate::buffer::js_buffer_swap64(buf_f64);
            buf_f64
        }
        // ── Object.prototype fallbacks on Buffer instances ──
        // safer-buffer (loaded by express) probes Buffer instances with
        // `if (buffer.hasOwnProperty(...))`. Pre-fix every non-buffer-specific
        // method read returned undefined, so the call threw
        // "buffer.hasOwnProperty is not a function". Mirror the generic
        // ObjectHeader behaviour wired up in PR #978: hasOwnProperty checks
        // numeric indices against the buffer length (Node spec — indexed
        // bytes are own properties, `length` is on the prototype), and
        // the remaining Object.prototype methods get spec-shaped stubs.
        "hasOwnProperty" => {
            let key_is_own = if args.is_empty() {
                false
            } else {
                let key_bits = args.at(0).to_bits();
                if let Some(own) = crate::string::with_string_value_bytes(args.at(0), |bytes| {
                    // A string key — heap or inline SSO (#11519). Only
                    // numeric-string indices that are in bounds count as own
                    // properties for Buffer/Uint8Array.
                    std::str::from_utf8(bytes)
                        .ok()
                        .and_then(|s| s.parse::<u32>().ok())
                        .is_some_and(|idx| idx < crate::buffer::store::raw_length(buf_ptr as usize))
                }) {
                    own
                } else if !(0x7FF8..=0x7FFF).contains(&(key_bits >> 48)) {
                    // raw f64 numeric key (NaN-boxing tags occupy 0x7FF8..=0x7FFF)
                    let n = args.at(0);
                    if n.is_finite() && n.fract() == 0.0 && n >= 0.0 {
                        let idx = n as u32;
                        let buf_len = crate::buffer::store::raw_length(buf_ptr as usize);
                        idx < buf_len
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            i32_bool(key_is_own as i32)
        }
        "propertyIsEnumerable" => {
            // Same key→own check as hasOwnProperty; indexed bytes on a
            // Buffer are enumerable own data properties.
            let key_is_own = if args.is_empty() {
                false
            } else {
                if let Some(own) = crate::string::with_string_value_bytes(args.at(0), |bytes| {
                    // A string key — heap or inline SSO (#11519). Only
                    // numeric-string indices that are in bounds count as own
                    // properties for Buffer/Uint8Array.
                    std::str::from_utf8(bytes)
                        .ok()
                        .and_then(|s| s.parse::<u32>().ok())
                        .is_some_and(|idx| idx < crate::buffer::store::raw_length(buf_ptr as usize))
                }) {
                    own
                } else if !args.at(0).is_nan() {
                    let n = args.at(0);
                    if n.is_finite() && n.fract() == 0.0 && n >= 0.0 {
                        let idx = n as u32;
                        let buf_len = crate::buffer::store::raw_length(buf_ptr as usize);
                        idx < buf_len
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            i32_bool(key_is_own as i32)
        }
        // `buf.valueOf()` returns the Buffer itself in Node (Uint8Array
        // inherits the no-op valueOf from Object.prototype, but for the
        // duck-test usage in safer-buffer/express-graph the receiver
        // round-trip is what matters).
        "valueOf" => f64::from_bits(JSValue::pointer(addr as *mut u8).bits()),
        // `buf.toLocaleString()` — Node delegates to toString() with no
        // args, which yields the utf8 decode. Match that.
        //
        // #8139: `Buffer.prototype.toLocaleString` is an OWN override on
        // `Buffer`. A plain `Uint8Array` inherits
        // `%TypedArray%.prototype.toLocaleString`, which is the element JOIN —
        // `new Uint8Array([3,1,2]).toLocaleString()` is `"3,1,2"` in node, not
        // the three raw bytes. Perry backs both with the same `BufferHeader`,
        // so this arm must not claim a plain `Uint8Array`. Ask the
        // receiver-kind question ABOVE the arm by declining here: the catch-all
        // then delegates to `dispatch_uint8_buffer_method`, whose
        // `toLocaleString` is already `uint8_join` (correct for bytes, which
        // are all below the first digit-grouping boundary).
        "toLocaleString" if !crate::buffer::is_uint8array_buffer(addr) => {
            let str_ptr = crate::buffer::js_buffer_to_string(buf_ptr, 0);
            f64::from_bits(JSValue::string_ptr(str_ptr).bits())
        }
        // `buf.isPrototypeOf(other)` — buffers aren't prototype objects in
        // user code, so this is always false (matches Node when `buf` is
        // a Buffer instance rather than `Buffer.prototype`).
        "isPrototypeOf" => i32_bool(0),
        // A `Uint8Array` / `Uint8ClampedArray` (and Node `Buffer`, a Uint8Array
        // subclass) reaches this buffer dispatcher via the dynamic
        // `(ta as any).method(...)` path — `handle_methods` routes a
        // registered-buffer receiver here before the `%TypedArray%.prototype`
        // tower. The arms above only implement the Node `Buffer` API surface, so
        // the inherited `%TypedArray%.prototype` iteration methods
        // (`every`/`some`/`map`/`forEach`/`find`/`reduce`/…) fell through to this
        // catch-all and silently returned `undefined` — never validating the
        // callback (#5591: `every`/`some` must throw a `TypeError` for a
        // non-callable callback) nor iterating. Delegate any method the Buffer
        // API doesn't claim to the shared uint8 typed-array dispatcher (it
        // validates callbacks and reads the typed store); it returns `None` for
        // names it doesn't implement.
        _ => {
            if super::typed_array_proto_thunks::is_typed_array_buffer(addr) {
                if let Some(r) = super::typed_array_proto_thunks::dispatch_uint8_buffer_method(
                    addr,
                    method_name,
                    args,
                ) {
                    return r;
                }
            }
            // Internal perry hooks (`using` disposal probes and friends) may
            // reach any receiver; they are duck-typed and must stay non-throwing.
            if method_name.starts_with("__perry_") {
                return f64::from_bits(crate::value::TAG_UNDEFINED);
            }
            // A method neither the Buffer API nor %TypedArray%.prototype
            // implements must throw like Node (`buf.charCodeAt is not a
            // function`), not silently return undefined. The silent fallback
            // turned a readFileSync-now-returns-Buffer migration into invisible
            // data corruption downstream: `content.charCodeAt(i)` yielded
            // undefined in every comparison, so e.g. a NUL-byte binary-file
            // scan misclassified every text file while the program kept
            // running as if the calls had worked. Same shape as the string /
            // number primitive catch-alls, which already route here.
            crate::error::js_throw_type_error_not_a_function(
                b"Buffer".as_ptr(),
                6,
                method_name.as_ptr(),
                method_name.len(),
            )
        }
    }
}

#[cfg(test)]
#[path = "buffer_dispatch_write_args_tests.rs"]
mod write_args_tests;

#[cfg(test)]
#[path = "buffer_written_member_tests.rs"]
mod written_member_tests;

#[cfg(test)]
#[path = "buffer_dispatch_target_tests.rs"]
mod target_tests;

#[cfg(test)]
#[path = "buffer_plain_method_tests.rs"]
mod plain_method_tests;
