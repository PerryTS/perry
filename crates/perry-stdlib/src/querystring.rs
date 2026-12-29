//! `node:querystring` — legacy URL-encoded form parser/serialiser.
//!
//! Node still ships this even though `URLSearchParams` superseded it
//! (deprecated since Node 11) — enough npm packages depend on it that
//! Perry can't punt. This module supplies:
//!
//!   * `js_querystring_escape(str)` — Node's percent-encoder. Encodes
//!     every byte outside `[A-Za-z0-9-_.!~*'()]`. Differs from
//!     `encodeURIComponent` only in that Node uses a small lookup
//!     table and accepts a custom `encodeURIComponent` override at
//!     the `parse`/`stringify` layer (we accept the override slot but
//!     don't expose it yet — adding the optional-callback arm in a
//!     follow-up if needed).
//!   * `js_querystring_unescape(str)` — Node's `decodeURIComponent`
//!     wrapped to swallow malformed `%XX` sequences (returns the raw
//!     `%` instead of throwing — matches Node 18+ behaviour).
//!   * `js_querystring_parse(str, sep, eq)` — splits on `sep`
//!     (default `&`), each pair on `eq` (default `=`), unescapes both
//!     sides, builds an object where repeated keys produce arrays.
//!   * `js_querystring_stringify(obj, sep, eq)` — opposite direction.
//!     Object array values produce repeated `key=v1&key=v2`.
//!
//! `decode` / `encode` are aliases for `parse` / `stringify`; the
//! identity-equality check (`decode === parse`) is satisfied by the
//! native dispatch table routing both names to the same `runtime`
//! symbol.

use crate::common::handle::Handle;
use std::borrow::Cow;

use perry_runtime::array::{js_array_alloc, js_array_length, js_array_push_f64};
use perry_runtime::buffer::BufferHeader;
use perry_runtime::closure::{ClosureHeader, is_closure_ptr, js_closure_call1};
use perry_runtime::gc::{RuntimeHandle, RuntimeHandleScope};
use perry_runtime::{
    ArrayHeader, JSValue, ObjectHeader, StringHeader, js_object_alloc_null_proto_ordinary,
    js_object_get_field_by_name, js_object_get_own_field_or_undef, js_object_keys,
    js_object_set_field_by_name, js_string_from_bytes,
};

// Suppress unused — `Handle` is re-exported for symmetry with other modules.
fn _unused(_: Handle) {}

/// The text of a string value, or `None` for a value of any other kind.
fn nanboxed_to_string(value: f64) -> Option<String> {
    let mut short = [0u8; perry_runtime::value::SHORT_STRING_MAX_LEN];
    let (data, len) = perry_runtime::string::str_bytes_from_jsvalue(value, &mut short)?;
    if data.is_null() {
        return Some(String::new());
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    Some(String::from_utf8_lossy(bytes).into_owned())
}

/// Allocate a heap StringHeader from a Rust `&str`.
fn intern_string(s: &str) -> *mut StringHeader {
    js_string_from_bytes(s.as_ptr(), s.len() as u32)
}

/// NaN-box a `*mut StringHeader` with STRING_TAG so it returns through
/// the `f64` calling convention as a real JS string.
fn nanbox_string(ptr: *mut StringHeader) -> f64 {
    f64::from_bits(0x7FFF_0000_0000_0000u64 | ((ptr as u64) & 0x0000_FFFF_FFFF_FFFF))
}

/// Node's percent-encoder allowlist: ASCII alphanumerics plus
/// `- _ . ! ~ * ' ( )`. Everything else gets `%XX`-encoded byte by
/// byte over the UTF-8 representation.
fn is_querystring_unreserved(b: u8) -> bool {
    matches!(b,
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9'
        | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
    )
}

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if is_querystring_unreserved(b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX_UPPER[(b >> 4) as usize] as char);
            out.push(HEX_UPPER[(b & 0xF) as usize] as char);
        }
    }
    out
}

fn percent_decode_bytes(bytes: &[u8], plus_as_space: bool) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' && i + 2 < bytes.len() {
            let hi = bytes[i + 1];
            let lo = bytes[i + 2];
            let (h, l) = (hex_nibble(hi), hex_nibble(lo));
            match (h, l) {
                (Some(h), Some(l)) => {
                    out.push((h << 4) | l);
                    i += 3;
                    continue;
                }
                _ => {
                    // Malformed `%XX`: emit the literal `%` and keep
                    // scanning. Matches Node 18+'s lenient mode.
                    out.push(b'%');
                    i += 1;
                    continue;
                }
            }
        }
        if plus_as_space && b == b'+' {
            out.push(b' ');
        } else {
            out.push(b);
        }
        i += 1;
    }
    out
}

fn percent_decode(input: &str, plus_as_space: bool) -> String {
    let out = percent_decode_bytes(input.as_bytes(), plus_as_space);
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn throw_symbol_to_string_type_error() -> ! {
    let message = b"Cannot convert a Symbol value to a string";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg))
}

unsafe fn querystring_public_arg_to_string(value: f64) -> String {
    if perry_runtime::symbol::js_is_symbol(value) != 0 {
        throw_symbol_to_string_type_error();
    }
    jsvalue_to_owned_string(value)
}

/// `querystring.escape(str)` → string.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_querystring_escape(str_arg: f64) -> f64 {
    let s = querystring_public_arg_to_string(str_arg);
    nanbox_string(intern_string(&percent_encode(&s)))
}

/// `querystring.unescape(str)` → string.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_querystring_unescape(str_arg: f64) -> f64 {
    let s = querystring_public_arg_to_string(str_arg);
    nanbox_string(intern_string(&percent_decode(&s, false)))
}

unsafe fn buffer_from_bytes(bytes: &[u8]) -> *mut BufferHeader {
    perry_runtime::JSValue::from_bits(
        perry_runtime::buffer::bytes::from_slice(
            perry_runtime::buffer::bytes::Brand::Buffer,
            bytes,
        )
        .to_bits(),
    )
    .as_pointer::<perry_runtime::buffer::BufferHeader>()
    .cast_mut()
}

/// The `latin1` tag of `js_encoding_tag_from_value`.
const LATIN1: i32 = 4;

/// `querystring.unescapeBuffer(str, decodeSpaces?)` -> Buffer.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_querystring_unescape_buffer(
    str_arg: f64,
    decode_spaces_arg: f64,
) -> *mut BufferHeader {
    let argument = JSValue::from_bits(str_arg.to_bits());
    if argument.is_undefined() || argument.is_null() {
        let message = b"String.prototype.indexOf called on null or undefined";
        let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
        perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg))
    }
    let decode_spaces = perry_runtime::value::js_is_truthy(decode_spaces_arg) != 0;
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(str_arg);
    let text = querystring_public_arg_to_string(str_arg);
    let encoded = text.contains('%') || (decode_spaces && text.contains('+'));
    // One byte per UTF-16 code unit, as node writes them.
    let mut units: Vec<u8> = text.encode_utf16().map(|unit| unit as u8).collect();
    if !JSValue::from_bits(source.get_nanbox_f64().to_bits()).is_any_string() {
        let length = if encoded && argument.is_pointer() {
            let (key, value) = source.across_nanbox(|| nanbox_string(intern_string("length")));
            JSValue::from_bits(perry_runtime::proxy::js_reflect_get(value, key, value).to_bits())
        } else {
            JSValue::undefined()
        };
        if !length.is_number() {
            // node hands the value itself to `Buffer.from`, which copies an
            // array or a Buffer and rejects whatever has no bytes.
            let value = source.get_nanbox_f64();
            return perry_runtime::buffer::js_buffer_from_value(value.to_bits() as i64, LATIN1);
        }
        // Throws for a size no buffer can have, as node's allocation does.
        let length = perry_runtime::buffer::js_buffer_validate_size(length.as_number());
        units.resize(length as usize, 0);
    }
    buffer_from_bytes(&percent_decode_bytes(&units, decode_spaces))
}

/// Runtime bridge for captured native-module callables such as
/// `const f = querystring.unescapeBuffer; f(...)`.
///
/// It must cover the whole set the runtime arm that calls it advertises
/// (`nm_dispatch_querystring`): a name missing here makes every dynamic form
/// (`const e = qs.escape; e("a b")`, `qs.escape(...args)`) return `undefined`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_querystring_native_dispatch(
    method: *const u8,
    method_len: usize,
    args: *const f64,
    args_len: usize,
) -> f64 {
    let undefined = f64::from_bits(JSValue::undefined().bits());
    if method.is_null() || method_len == 0 {
        return undefined;
    }
    let name = std::str::from_utf8(std::slice::from_raw_parts(method, method_len)).unwrap_or("");
    let arg = |i: usize| -> f64 {
        if i < args_len && !args.is_null() {
            *args.add(i)
        } else {
            undefined
        }
    };
    match name {
        "unescapeBuffer" => {
            let buf = js_querystring_unescape_buffer(arg(0), arg(1));
            if buf.is_null() {
                undefined
            } else {
                f64::from_bits(JSValue::pointer(buf as *const u8).bits())
            }
        }
        "escape" => js_querystring_escape(arg(0)),
        "unescape" => js_querystring_unescape(arg(0)),
        // Node aliases `encode`→`stringify` and `decode`→`parse`.
        "stringify" | "encode" => js_querystring_stringify(arg(0), arg(1), arg(2), arg(3)),
        "parse" | "decode" => {
            let obj = js_querystring_parse(arg(0), arg(1), arg(2), arg(3));
            if obj.is_null() {
                undefined
            } else {
                f64::from_bits(JSValue::pointer(obj as *const u8).bits())
            }
        }
        _ => undefined,
    }
}

/// `querystring.parse(str, sep?, eq?, options?)` → object. Repeated keys produce
/// array values. Empty input returns an empty object.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_querystring_parse(
    str_arg: f64,
    sep_arg: f64,
    eq_arg: f64,
    options_arg: f64,
) -> *mut ObjectHeader {
    // A separator's `toString`, an option's getter and the decoder are user
    // code: every value that is used after one of them lives in a handle.
    let scope = RuntimeHandleScope::new();
    let eq_arg = scope.root_nanbox_f64(eq_arg);
    let options = scope.root_nanbox_f64(options_arg);
    let input = nanboxed_to_string(str_arg).unwrap_or_default();
    let sep = resolve_parse_separator_str(sep_arg, "&");
    let eq = resolve_parse_separator_str(eq_arg.get_nanbox_f64(), "=");
    let max_keys = resolve_max_keys(&options);
    let decode = resolve_codec_option(&scope, &options, "decodeURIComponent");
    let decode = decode.as_ref();

    // #1175: Node's `querystring.parse` returns an `Object.create(null)`
    // result so `__proto__` / `constructor` etc. are stored as own data
    // properties rather than punching through the prototype chain. Mirror
    // that here: the ordinary null-prototype birth publishes the null edge
    // in the result's shape, so `proto: null` matches Node and every key is
    // an own data property.
    let obj = js_object_alloc_null_proto_ordinary(0);
    if input.is_empty() {
        return obj;
    }
    let obj = scope.root_nanbox_f64(nanbox_object(obj));

    let pairs: Box<dyn Iterator<Item = &str>> = if sep.is_empty() {
        Box::new(std::iter::once(input.as_str()))
    } else {
        Box::new(input.split(sep.as_str()))
    };
    let mut parsed = 0usize;
    for pair in pairs {
        if let Some(limit) = max_keys
            && parsed >= limit
        {
            break;
        }
        if pair.is_empty() {
            continue;
        }
        let (key_raw, val_raw) = if eq.is_empty() {
            (pair, "")
        } else {
            match pair.find(eq.as_str()) {
                Some(p) => (&pair[..p], &pair[p + eq.len()..]),
                None => (pair, ""),
            }
        };
        let pair_scope = RuntimeHandleScope::new();
        let key_value = pair_scope.root_nanbox_f64(decode_parse_component(key_raw, decode));
        let value = pair_scope.root_nanbox_f64(decode_parse_component(val_raw, decode));
        let key = jsvalue_to_owned_string(key_value.get_nanbox_f64());
        push_parsed_pair(&obj, &key, &value);
        parsed += 1;
    }
    object_of(&obj)
}

fn nanbox_object(obj: *mut ObjectHeader) -> f64 {
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

/// The object that `handle` roots, where the collector left it.
fn object_of(handle: &RuntimeHandle<'_>) -> *mut ObjectHeader {
    JSValue::from_bits(handle.get_nanbox_f64().to_bits()).as_pointer::<ObjectHeader>()
        as *mut ObjectHeader
}

/// Look up a callable option (`decodeURIComponent` / `encodeURIComponent`).
/// Returns `Some(closure)` only when the slot holds a real ClosureHeader —
/// non-callable values (or absent options) fall back to the built-in codec.
unsafe fn resolve_codec_option<'scope>(
    scope: &'scope RuntimeHandleScope,
    options: &RuntimeHandle<'_>,
    name: &str,
) -> Option<RuntimeHandle<'scope>> {
    if !JSValue::from_bits(options.get_nanbox_f64().to_bits()).is_pointer()
        || object_of(options).is_null()
    {
        return None;
    }
    let key = intern_string(name);
    let slot = js_object_get_field_by_name(object_of(options), key);
    if slot.is_undefined() || slot.is_null() || !slot.is_pointer() {
        return None;
    }
    let ptr = slot.as_pointer::<u8>() as usize;
    if !is_closure_ptr(ptr) {
        return None;
    }
    Some(scope.root_nanbox_f64(f64::from_bits(slot.bits())))
}

/// Node's querystring parser rewrites `+` to `%20` before invoking a custom
/// decoder. The decoder is expected to receive percent-encoded input; passing
/// raw `+` would make identity/custom decoders diverge from Node.
fn normalize_decode_component_input(input: &str) -> Cow<'_, str> {
    if input.as_bytes().contains(&b'+') {
        Cow::Owned(input.replace('+', "%20"))
    } else {
        Cow::Borrowed(input)
    }
}

unsafe fn decode_parse_component(raw: &str, decode: Option<&RuntimeHandle<'_>>) -> f64 {
    let Some(callback) = decode else {
        return nanbox_string(intern_string(&percent_decode(raw, true)));
    };
    let normalized = normalize_decode_component_input(raw);
    apply_decode_codec(callback, normalized.as_ref())
        .unwrap_or_else(|| nanbox_string(intern_string(&percent_decode(raw, true))))
}

unsafe fn apply_decode_codec(callback: &RuntimeHandle<'_>, raw: &str) -> Option<f64> {
    perry_runtime::exception::catch_js_throw(|| unsafe { call_codec(callback, raw) }).ok()
}

/// Call a user-supplied codec closure with `raw` and return its JS value.
unsafe fn call_codec(callback: &RuntimeHandle<'_>, raw: &str) -> f64 {
    let arg = nanbox_string(intern_string(raw));
    let callback = JSValue::from_bits(callback.get_nanbox_f64().to_bits());
    js_closure_call1(
        callback.as_pointer::<ClosureHeader>(),
        perry_runtime::closure::plain_call_receiver(),
        arg,
    )
}

unsafe fn apply_encode_codec(callback: &RuntimeHandle<'_>, raw: &str) -> String {
    jsvalue_to_owned_string(call_codec(callback, raw))
}

unsafe fn jsvalue_to_owned_string(value: f64) -> String {
    let ptr = perry_runtime::value::js_jsvalue_to_string(value);
    if ptr.is_null() || (ptr as usize) < 0x1000 {
        return String::new();
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    String::from_utf8_lossy(bytes).into_owned()
}

fn resolve_max_keys(options: &RuntimeHandle<'_>) -> Option<usize> {
    if !JSValue::from_bits(options.get_nanbox_f64().to_bits()).is_pointer()
        || object_of(options).is_null()
    {
        return Some(1000);
    }
    let key = intern_string("maxKeys");
    let max_keys = js_object_get_field_by_name(object_of(options), key);
    if max_keys.is_undefined() || max_keys.is_null() {
        return Some(1000);
    }
    let n = if max_keys.is_number() {
        max_keys.as_number()
    } else {
        return Some(1000);
    };
    if n <= 0.0 || !n.is_finite() || n.fract() != 0.0 {
        None
    } else {
        Some(n as usize)
    }
}

/// Insert `(key, value)` into the parse result, promoting to an array
/// on repeated keys. Mirrors Node's behaviour:
///   - first occurrence stores the decoded value
///   - second occurrence promotes to a 2-element array
///   - subsequent occurrences push onto the existing array
unsafe fn push_parsed_pair(obj: &RuntimeHandle<'_>, key: &str, value: &RuntimeHandle<'_>) {
    // #1175: read the OWN-property value rather than going through
    // `js_object_get_field_by_name` (which walks the prototype chain) for
    // duplicate detection. The proto walk made keys shadowed on
    // `Object.prototype` — `constructor` / `toString` / `valueOf` /
    // `hasOwnProperty` etc., all real-world querystring keys — read back as
    // the inherited `Function`, the `existing != undefined` arm fired, the
    // [Function] pointer got misread as an `*mut ArrayHeader` in the
    // promote-to-array branch, and the actual user value never landed
    // (`Object.keys` for `parse("a=1&constructor=ctor")` shipped without
    // `constructor`). Node sidesteps this by parsing onto
    // `Object.create(null)`; Perry mirrors the observable behavior by
    // asking explicitly for own-field values.
    //
    // Important: we use `js_object_get_own_field_or_undef`, NOT
    // `js_object_has_own`. The transition-cache stamps a shape-shared
    // keys_array onto fresh objects whose first-key set hits a cached
    // null→K1 transition — so a brand-new `obj = {a: "1"}` may end up
    // with `obj.keys_array` already pointing at `["a", "b"]` (the cached
    // shape from a previous parse that also went `null → a → b`). Walking
    // keys_array alone (as `has_own` does) would return TRUE for `b` on
    // that fresh object even though `field[1]` is still `undefined`.
    // Reading the actual field slot — which is what the parse path cares
    // about — returns undefined for the bogus inherited keys but the real
    // own value for genuinely-set keys.
    let key_bytes = key.as_bytes();
    let existing =
        js_object_get_own_field_or_undef(obj.get_nanbox_f64(), key_bytes.as_ptr(), key_bytes.len());
    let existing_bits = existing.to_bits();

    if existing_bits == JSValue::undefined().bits() {
        let key_hdr = intern_string(key);
        js_object_set_field_by_name(object_of(obj), key_hdr, value.get_nanbox_f64());
        return;
    }

    let top16 = existing_bits >> 48;
    if top16 == 0x7FFD {
        let addr = (existing_bits & 0x0000_FFFF_FFFF_FFFF) as usize;
        if addr >= 0x1000 {
            // Validate it's actually an array (not a Function / Map / etc.
            // that happened to share the POINTER_TAG and pass the previous
            // truthy-pointer check). Mirrors the GC-header check in
            // `append_stringify_value` above.
            let gc_hdr = (addr as *const u8).sub(perry_runtime::gc::GC_HEADER_SIZE)
                as *const perry_runtime::gc::GcHeader;
            if perry_runtime::gc_type_is_array!((*gc_hdr).obj_type) {
                let arr = addr as *mut ArrayHeader;
                js_array_push_f64(arr, value.get_nanbox_f64());
                return;
            }
        }
    }

    // Promote: existing decoded value + new decoded value -> 2-element array.
    let scope = RuntimeHandleScope::new();
    let both = [existing, value.get_nanbox_f64()].map(|item| scope.root_nanbox_f64(item));
    let arr = js_array_alloc(2);
    let arr = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(arr as *const u8).bits()));
    for item in both {
        js_array_push_f64(object_of(&arr).cast(), item.get_nanbox_f64());
    }
    let key_hdr = intern_string(key);
    js_object_set_field_by_name(object_of(obj), key_hdr, arr.get_nanbox_f64());
}

/// `querystring.stringify(obj, sep?, eq?, options?)` → string.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_querystring_stringify(
    obj_arg: f64,
    sep_arg: f64,
    eq_arg: f64,
    options_arg: f64,
) -> f64 {
    // Default separators are the bytes Node uses; we read into UTF-8
    // strings instead of bytes since the chars are always ASCII.
    // As in `js_querystring_parse`: the encoder is user code too.
    let scope = RuntimeHandleScope::new();
    let obj_arg = scope.root_nanbox_f64(obj_arg);
    let eq_arg = scope.root_nanbox_f64(eq_arg);
    let options = scope.root_nanbox_f64(options_arg);
    let sep = resolve_stringify_separator_str(sep_arg, "&");
    let eq = resolve_stringify_separator_str(eq_arg.get_nanbox_f64(), "=");
    let encode = resolve_codec_option(&scope, &options, "encodeURIComponent");
    let encode = encode.as_ref();

    let bits = obj_arg.get_nanbox_f64().to_bits();
    let top16 = bits >> 48;
    if top16 != 0x7FFD {
        // Not a POINTER_TAG — nothing to iterate. Node returns "" for
        // null / undefined / primitives.
        return nanbox_string(intern_string(""));
    }
    let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if addr < 0x1000 {
        return nanbox_string(intern_string(""));
    }
    let keys = js_object_keys(addr as *const ObjectHeader);
    if keys.is_null() {
        return nanbox_string(intern_string(""));
    }

    let mut out = String::new();
    let n = js_array_length(keys);
    let keys = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(keys as *const u8).bits()));
    for i in 0..n {
        let key_value = perry_runtime::array::js_array_get_f64(object_of(&keys).cast(), i);
        let key = match nanboxed_to_string(key_value) {
            Some(s) => s,
            None => continue,
        };
        let key_hdr = intern_string(&key);
        let value_bits = js_object_get_field_by_name(object_of(&obj_arg), key_hdr).bits();
        append_stringify_value(&mut out, &key, value_bits, &sep, &eq, encode);
    }
    nanbox_string(intern_string(&out))
}

unsafe fn resolve_parse_separator_str(value: f64, default: &'static str) -> String {
    if perry_runtime::value::js_is_truthy(value) == 0 {
        return default.to_string();
    }
    jsvalue_to_owned_string(value)
}

unsafe fn resolve_stringify_separator_str(value: f64, default: &'static str) -> String {
    if perry_runtime::value::js_is_truthy(value) == 0 {
        return default.to_string();
    }
    if perry_runtime::symbol::js_is_symbol(value) != 0 {
        throw_symbol_to_string_type_error();
    }
    jsvalue_to_owned_string(value)
}

/// Append `key=value` (or `key=v1&key=v2` for arrays) to `out`.
unsafe fn append_stringify_value(
    out: &mut String,
    key: &str,
    value_bits: u64,
    sep: &str,
    eq: &str,
    encode: Option<&RuntimeHandle<'_>>,
) {
    let encode_with = |s: &str| -> String {
        match encode {
            Some(cb) => apply_encode_codec(cb, s),
            None => percent_encode(s),
        }
    };
    let top16 = value_bits >> 48;
    let value_f64 = f64::from_bits(value_bits);

    // Array case — repeated `key=v` joins.
    if top16 == 0x7FFD {
        let addr = (value_bits & 0x0000_FFFF_FFFF_FFFF) as usize;
        if addr >= 0x1000 {
            // Heuristic: detect array via the GC header obj_type. Falls
            // back to "treat as object → toString" if not an array.
            let gc_hdr = (addr as *const u8).sub(perry_runtime::gc::GC_HEADER_SIZE)
                as *const perry_runtime::gc::GcHeader;
            let is_array = perry_runtime::gc_type_is_array!((*gc_hdr).obj_type);
            if is_array {
                let n = js_array_length(addr as *mut ArrayHeader);
                let scope = RuntimeHandleScope::new();
                let arr = scope.root_nanbox_f64(value_f64);
                for i in 0..n {
                    let elem = perry_runtime::array::js_array_get_f64(object_of(&arr).cast(), i);
                    let elem_str = querystring_scalar_to_string(elem.to_bits());
                    if !out.is_empty() {
                        out.push_str(sep);
                    }
                    out.push_str(&encode_with(key));
                    out.push_str(eq);
                    out.push_str(&encode_with(&elem_str));
                }
                return;
            }
        }
    }

    let value_str = querystring_scalar_to_string(value_f64.to_bits());
    if !out.is_empty() {
        out.push_str(sep);
    }
    out.push_str(&encode_with(key));
    out.push_str(eq);
    out.push_str(&encode_with(&value_str));
}

fn querystring_scalar_to_string(value_bits: u64) -> String {
    let value = JSValue::from_bits(value_bits);
    if value.is_undefined() || value.is_null() {
        return String::new();
    }
    if perry_runtime::date::is_date_value(f64::from_bits(value_bits)) {
        return String::new();
    }
    if value.is_bool() {
        return value.as_bool().to_string();
    }
    if value.is_bigint() {
        let ptr = value.as_bigint_ptr();
        if ptr.is_null() {
            return String::new();
        }
        let hdr = perry_runtime::feature_hooks::bigint_to_string(ptr);
        if hdr.is_null() {
            return String::new();
        }
        return nanboxed_to_string(nanbox_string(hdr)).unwrap_or_default();
    }
    if value.is_number() {
        let n = value.as_number();
        if !n.is_finite() {
            return String::new();
        }
        if n.fract() == 0.0 {
            return (n as i64).to_string();
        }
        return n.to_string();
    }
    if value.is_any_string() {
        return nanboxed_to_string(f64::from_bits(value_bits)).unwrap_or_default();
    }
    String::new()
}
