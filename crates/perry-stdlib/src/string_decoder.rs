//! StringDecoder — `node:string_decoder` real implementation.
//!
//! Issue #848. Pre-fix, `import { StringDecoder } from "node:string_decoder"`
//! plus `new StringDecoder("utf8")` flowed through the generic
//! `lower_new` placeholder (`js_object_alloc(0, 0)`) — `typeof dec === "object"`
//! held, but `typeof dec.write` was `"undefined"` because the placeholder
//! ObjectHeader had no method or property slots. This module supplies:
//!
//!   * `js_string_decoder_new(encoding_ptr)` — allocates a real
//!     `StringDecoderHandle` (incremental UTF-8 decoder with `lastNeed` /
//!     `lastTotal` / `lastChar` state) and returns the registry id.
//!     `lower_call/builtin.rs` NaN-boxes the result with `POINTER_TAG`.
//!   * `dispatch_string_decoder` (`write` / `end`) — wired into
//!     `common/dispatch.rs::js_handle_method_dispatch` so that
//!     `dec.write(buf)` / `dec.end(buf?)` on an any-typed receiver hits
//!     the runtime impl.
//!   * `dispatch_string_decoder_property` (`lastNeed` / `lastTotal` /
//!     `lastChar`) — wired into `js_handle_property_dispatch` so the
//!     state fields read as Node returns them.
//!   * `StringDecoder.prototype` shape — attached to the exported constructor
//!     and returned by `Object.getPrototypeOf(dec)` for handle-backed instances.
//!
//! Each non-UTF-8 mode has its own incremental state: `utf16le` buffers
//! the odd trailing byte so a 2-byte code unit split across writes
//! still decodes correctly; `base64` buffers up to 2 unencoded bytes
//! so a chunk that isn't a multiple of 3 carries the leftover into
//! the next write. `hex` / `latin1` / `ascii` are stateless.

use crate::common::handle::{get_handle_mut, with_handle};

use perry_runtime::string::js_string_from_wtf8_bytes;
use perry_runtime::{js_get_string_pointer_unified, js_string_from_bytes, JSValue, StringHeader};

/// Which textual encoding the StringDecoder was constructed with.
/// Determines how `write`/`end` interpret the incoming bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DecodingMode {
    Utf8,
    Utf16Le,
    Base64,
    Base64Url,
    Hex,
    Latin1,
    Ascii,
}

/// Incremental decoder state, generalised across encodings. UTF-8 uses
/// `last_*`; UTF-16LE uses `utf16_partial`; Base64 uses `base64_partial`.
/// Each mode only touches its own fields, so they don't interact.
pub struct StringDecoderHandle {
    mode: DecodingMode,
    /// UTF-8: the incremental decode core, shared with every stream that
    /// honours `setEncoding("utf8")` (#9490). It owns `lastNeed` /
    /// `lastTotal` / `lastChar`, which this module still exposes verbatim as
    /// `StringDecoder` properties.
    utf8: perry_runtime::utf8_stream_decoder::Utf8StreamDecoder,
    /// UTF-16LE: at most 1 trailing byte buffered for the next write.
    /// `Some(b)` means an odd-length write ended with `b` as the low byte
    /// of an unfinished code unit. `None` means clean state.
    utf16_partial: Option<u8>,
    /// Base64: 0..=2 buffered bytes that didn't fit into the last 3-byte
    /// chunk. Re-prefixed onto the next `write` before encoding.
    base64_partial: Vec<u8>,
    /// UTF-16LE: a high surrogate buffered across writes. JavaScript strings
    /// can contain lone surrogate code units; Rust `String` cannot, but
    /// buffering a high surrogate here lets split valid surrogate pairs
    /// decode to the same scalar value as Node.
    utf16_high_surrogate: Option<u16>,
}

impl Default for StringDecoderHandle {
    fn default() -> Self {
        Self::with_mode(DecodingMode::Utf8)
    }
}

impl StringDecoderHandle {
    pub fn new() -> Self {
        Self::with_mode(DecodingMode::Utf8)
    }

    pub fn with_mode(mode: DecodingMode) -> Self {
        StringDecoderHandle {
            mode,
            utf8: perry_runtime::utf8_stream_decoder::Utf8StreamDecoder::new(),
            utf16_partial: None,
            base64_partial: Vec::new(),
            utf16_high_surrogate: None,
        }
    }
}

/// Parse Node's encoding-name normalisation (case-insensitive, hyphens
/// optional). Returns `None` for unknown encodings so the constructor can
/// throw `ERR_UNKNOWN_ENCODING`, matching Node's `normalizeEncoding`.
fn parse_encoding(name: &str) -> Option<DecodingMode> {
    let lower = name.to_ascii_lowercase();
    Some(match lower.as_str() {
        "" | "utf8" | "utf-8" => DecodingMode::Utf8,
        "utf16le" | "utf-16le" | "ucs2" | "ucs-2" => DecodingMode::Utf16Le,
        "base64" => DecodingMode::Base64,
        "base64url" => DecodingMode::Base64Url,
        "hex" => DecodingMode::Hex,
        "latin1" | "binary" => DecodingMode::Latin1,
        "ascii" => DecodingMode::Ascii,
        _ => return None,
    })
}

fn canonical_encoding_name(mode: DecodingMode) -> &'static str {
    match mode {
        DecodingMode::Utf8 => "utf8",
        DecodingMode::Utf16Le => "utf16le",
        DecodingMode::Base64 => "base64",
        DecodingMode::Base64Url => "base64url",
        DecodingMode::Hex => "hex",
        DecodingMode::Latin1 => "latin1",
        DecodingMode::Ascii => "ascii",
    }
}

fn boxed_ptr(ptr: *const u8) -> f64 {
    f64::from_bits(perry_runtime::value::JSValue::pointer(ptr).bits())
}

fn string_value(s: &str) -> f64 {
    let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

unsafe fn define_data_property(
    scope: &perry_runtime::gc::RuntimeHandleScope,
    obj: &perry_runtime::gc::RuntimeHandle<'_>,
    name: &str,
    value: f64,
    writable: bool,
    enumerable: bool,
) {
    let value = scope.root_nanbox_f64(value);
    define_property_rooted(
        scope,
        obj,
        name,
        &[
            ("value", Some(&value), JSValue::undefined().bits()),
            ("writable", None, JSValue::bool(writable).bits()),
            ("enumerable", None, JSValue::bool(enumerable).bits()),
            ("configurable", None, JSValue::bool(true).bits()),
        ],
    );
}

unsafe fn define_accessor_property(
    scope: &perry_runtime::gc::RuntimeHandleScope,
    obj: &perry_runtime::gc::RuntimeHandle<'_>,
    name: &str,
    getter: f64,
    enumerable: bool,
) {
    let getter = scope.root_nanbox_f64(getter);
    define_property_rooted(
        scope,
        obj,
        name,
        &[
            ("get", Some(&getter), JSValue::undefined().bits()),
            ("enumerable", None, JSValue::bool(enumerable).bits()),
            ("configurable", None, JSValue::bool(true).bits()),
        ],
    );
}

/// One descriptor field: a rooted value, or a primitive's bits.
type DescriptorField<'a, 's> = (
    &'a str,
    Option<&'a perry_runtime::gc::RuntimeHandle<'s>>,
    u64,
);

/// Define `name` on `obj` from a descriptor whose heap values are rooted:
/// each is re-read after the allocations before its store.
unsafe fn define_property_rooted(
    scope: &perry_runtime::gc::RuntimeHandleScope,
    obj: &perry_runtime::gc::RuntimeHandle<'_>,
    name: &str,
    fields: &[DescriptorField<'_, '_>],
) {
    let descriptor = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(
        0,
        fields.len() as u32,
    ));
    for &(field, rooted, bits) in fields {
        let key = js_string_from_bytes(field.as_ptr(), field.len() as u32);
        let value = rooted.map_or(f64::from_bits(bits), |h| h.get_nanbox_f64());
        perry_runtime::object::js_object_set_field_by_name(
            descriptor.get_raw_mut_ptr::<perry_runtime::object::ObjectHeader>(),
            key,
            value,
        );
    }
    let name = scope.root_nanbox_f64(string_value(name));
    perry_runtime::object::js_object_define_property(
        boxed_ptr(obj.get_raw_mut_ptr::<u8>()),
        name.get_nanbox_f64(),
        boxed_ptr(descriptor.get_raw_mut_ptr::<u8>()),
    );
}

unsafe fn function_value(info: *const perry_runtime::closure::JsFunctionInfo, name: &str) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_mut_ptr(perry_runtime::closure::js_closure_alloc(info, 0));
    let name = scope.root_nanbox_f64(string_value(name));
    perry_runtime::closure::closure_define_dynamic_prop(
        closure.get_raw_mut_ptr::<u8>() as usize,
        "name",
        name.get_nanbox_f64(),
    );
    boxed_ptr(closure.get_raw_mut_ptr::<u8>())
}

unsafe fn string_decoder_constructor_value() -> f64 {
    let module = b"string_decoder";
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let ns = scope.root_nanbox_f64(perry_runtime::object::js_create_native_module_namespace(
        module.as_ptr(),
        module.len(),
    ));
    let key = js_string_from_bytes(b"StringDecoder".as_ptr(), b"StringDecoder".len() as u32);
    perry_runtime::object::js_object_get_field_by_name_f64(
        perry_runtime::value::js_nanbox_get_pointer(ns.get_nanbox_f64())
            as *const perry_runtime::object::ObjectHeader,
        key,
    )
}

unsafe fn this_string_decoder_handle(this: perry_runtime::closure::JsThis) -> i64 {
    let this_value = this.as_f64();
    let bits = this_value.to_bits();
    let handle = if bits >> 48 == (perry_runtime::value::HANDLE_TAG >> 48) {
        (bits & 0x0000_FFFF_FFFF_FFFF) as i64
    } else {
        0
    };
    if handle > 0 && is_string_decoder_handle(handle) {
        return handle;
    }
    perry_runtime::fs::validate::throw_type_error_with_code(
        "StringDecoder method called on incompatible receiver",
        "ERR_INVALID_THIS",
    )
}

extern "C" fn string_decoder_proto_write(
    _closure: *const perry_runtime::closure::ClosureHeader,
    this: perry_runtime::closure::JsThis,
    buf: f64,
) -> f64 {
    unsafe { dispatch_string_decoder(this_string_decoder_handle(this), "write", &[buf]) }
}

extern "C" fn string_decoder_proto_end(
    _closure: *const perry_runtime::closure::ClosureHeader,
    this: perry_runtime::closure::JsThis,
    buf: f64,
) -> f64 {
    unsafe { dispatch_string_decoder(this_string_decoder_handle(this), "end", &[buf]) }
}

extern "C" fn string_decoder_proto_text(
    _closure: *const perry_runtime::closure::ClosureHeader,
    this: perry_runtime::closure::JsThis,
    buf: f64,
    _offset: f64,
) -> f64 {
    unsafe { dispatch_string_decoder(this_string_decoder_handle(this), "write", &[buf]) }
}

extern "C" fn string_decoder_last_char_getter(
    _closure: *const perry_runtime::closure::ClosureHeader,
    this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe { dispatch_string_decoder_property(this_string_decoder_handle(this), "lastChar") }
}

extern "C" fn string_decoder_last_need_getter(
    _closure: *const perry_runtime::closure::ClosureHeader,
    this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe { dispatch_string_decoder_property(this_string_decoder_handle(this), "lastNeed") }
}

extern "C" fn string_decoder_last_total_getter(
    _closure: *const perry_runtime::closure::ClosureHeader,
    this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe { dispatch_string_decoder_property(this_string_decoder_handle(this), "lastTotal") }
}

/// `StringDecoder.prototype`, born on first use: the constructor's own
/// `prototype` once the constructor exists (R-STDLIB-BIRTH: minting the
/// constructor births it, `string_decoder_constructor_born`). Reached by an
/// instance handle's prototype read, which mints the constructor through its
/// namespace first.
pub unsafe fn string_decoder_prototype_value() -> f64 {
    let constructor = string_decoder_constructor_value();
    string_decoder_prototype_birth(constructor)
}

/// R-STDLIB-BIRTH: the runtime mints the `StringDecoder` export (whichever
/// path reads it first: a namespace, a named import, `require`) and hands it
/// here, so its `prototype` exists before any code can read the constructor.
pub unsafe fn string_decoder_constructor_born(constructor: f64) {
    string_decoder_prototype_birth(constructor);
}

/// The prototype of `constructor`, born now unless the constructor already
/// holds it. Every value is rooted across the allocations that follow it.
unsafe fn string_decoder_prototype_birth(constructor: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(constructor);
    let constructor_ptr =
        || perry_runtime::value::js_nanbox_get_pointer(constructor.get_nanbox_f64()) as usize;
    if constructor_ptr() != 0 {
        let existing =
            perry_runtime::closure::closure_get_dynamic_prop(constructor_ptr(), "prototype");
        if existing.to_bits() != JSValue::undefined().bits() {
            return existing;
        }
    }

    let proto = scope.root_raw_mut_ptr(perry_runtime::realm_decl! { birth perry_runtime::object::js_object_alloc(0, 7); realm { "node:string_decoder.StringDecoder.prototype", members = { constructor; write, attrs = writable | enumerable | configurable; end, attrs = writable | enumerable | configurable; text, attrs = writable | enumerable | configurable; lastChar = accessor(get = "node:string_decoder.StringDecoder.prototype.lastChar.<get>"), attrs = enumerable | configurable; lastNeed = accessor(get = "node:string_decoder.StringDecoder.prototype.lastNeed.<get>"), attrs = enumerable | configurable; lastTotal = accessor(get = "node:string_decoder.StringDecoder.prototype.lastTotal.<get>"), attrs = enumerable | configurable; }; } });
    define_data_property(
        &scope,
        &proto,
        "constructor",
        constructor.get_nanbox_f64(),
        true,
        false,
    );
    let write = scope.root_nanbox_f64(function_value(
        perry_runtime::fn_info!(#[realm("node:string_decoder.StringDecoder.prototype.write", constructible = true)] export crate::string_decoder::string_decoder_proto_write, 1; with_declared(1)),
        "write",
    ));
    define_data_property(&scope, &proto, "write", write.get_nanbox_f64(), true, true);
    let end = scope.root_nanbox_f64(function_value(
        perry_runtime::fn_info!(#[realm("node:string_decoder.StringDecoder.prototype.end", constructible = true)] export crate::string_decoder::string_decoder_proto_end, 1; with_declared(1)),
        "end",
    ));
    define_data_property(&scope, &proto, "end", end.get_nanbox_f64(), true, true);
    let text = scope.root_nanbox_f64(function_value(
        perry_runtime::fn_info!(#[realm("node:string_decoder.StringDecoder.prototype.text", constructible = true)] export crate::string_decoder::string_decoder_proto_text, 2; with_declared(2)),
        "text",
    ));
    define_data_property(&scope, &proto, "text", text.get_nanbox_f64(), true, true);
    let last_char = scope.root_nanbox_f64(function_value(
        perry_runtime::fn_info!(#[realm("node:string_decoder.StringDecoder.prototype.lastChar.<get>", effects = { returns(fresh(Buffer.prototype)) })] export crate::string_decoder::string_decoder_last_char_getter, 0; with_declared(0), with_flags(perry_runtime::closure::FN_NON_CONSTRUCTOR)),
        "get",
    ));
    define_accessor_property(&scope, &proto, "lastChar", last_char.get_nanbox_f64(), true);
    let last_need = scope.root_nanbox_f64(function_value(
        perry_runtime::fn_info!(#[realm("node:string_decoder.StringDecoder.prototype.lastNeed.<get>", effects = { returns(prim(num)) })] export crate::string_decoder::string_decoder_last_need_getter, 0; with_declared(0), with_flags(perry_runtime::closure::FN_NON_CONSTRUCTOR)),
        "get",
    ));
    define_accessor_property(&scope, &proto, "lastNeed", last_need.get_nanbox_f64(), true);
    let last_total = scope.root_nanbox_f64(function_value(
        perry_runtime::fn_info!(#[realm("node:string_decoder.StringDecoder.prototype.lastTotal.<get>", effects = { returns(prim(num)) })] export crate::string_decoder::string_decoder_last_total_getter, 0; with_declared(0), with_flags(perry_runtime::closure::FN_NON_CONSTRUCTOR)),
        "get",
    ));
    define_accessor_property(
        &scope,
        &proto,
        "lastTotal",
        last_total.get_nanbox_f64(),
        true,
    );

    let proto_value = boxed_ptr(proto.get_raw_mut_ptr::<u8>());
    if constructor_ptr() != 0 {
        perry_runtime::closure::closure_set_dynamic_prop(
            constructor_ptr(),
            "prototype",
            proto_value,
        );
    }
    proto_value
}

pub unsafe fn string_decoder_own_property_names(handle: i64) -> f64 {
    if !is_string_decoder_handle(handle) {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let result = perry_runtime::array::js_array_alloc(1);
    let key = js_string_from_bytes(b"encoding".as_ptr(), b"encoding".len() as u32);
    perry_runtime::array::js_array_push(result, JSValue::string_ptr(key));
    boxed_ptr(result as *const u8)
}

/// Extract the encoding name from the NaN-boxed argument passed by
/// codegen. Codegen sends the raw bits as i64 (via `unbox_to_i64`) so we
/// reconstruct the string pointer from the low 48 bits. STRING_TAG and
/// POINTER_TAG both keep the address there; SHORT_STRING_TAG can be
/// detected from the top 16 bits.
unsafe fn encoding_name_from_bits(bits: i64) -> Option<String> {
    let u = bits as u64;
    // A NaN-boxed string, heap or inline SSO (#11519). The inline arm here used
    // to decode tag 0x7FFA -- BIGINT_TAG -- with a made-up layout, so a real SSO
    // encoding name (SHORT_STRING_TAG 0x7FF9) fell through to the pointer read
    // below and dereferenced its characters.
    if JSValue::from_bits(u).is_any_string() {
        return perry_runtime::string::with_string_value_bytes(f64::from_bits(u), |b| {
            (b.len() <= 32).then(|| String::from_utf8_lossy(b).into_owned())
        })
        .flatten();
    }
    // STRING_TAG / POINTER_TAG / raw pointer — all keep the heap address
    // in the low 48 bits.
    let addr = (u & 0x0000_FFFF_FFFF_FFFF) as usize;
    if addr < 0x1000 {
        return None;
    }
    let hdr = addr as *const StringHeader;
    let len = (*hdr).byte_len as usize;
    if len == 0 {
        return Some(String::new());
    }
    if len > 32 {
        return None;
    }
    let data = (hdr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn throw_type_error_with_code(message: &str, code: &'static str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::node_submodules::register_error_code_pub(msg, code);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg))
}

fn describe_buf_received(value: f64) -> String {
    let addr = raw_addr_from_value(value);
    if addr != 0 {
        if perry_runtime::buffer::is_data_view(addr) {
            return "an instance of DataView".to_string();
        }
        if perry_runtime::buffer::is_array_buffer(addr) {
            return "an instance of ArrayBuffer".to_string();
        }
        if perry_runtime::buffer::is_shared_array_buffer(addr) {
            return "an instance of SharedArrayBuffer".to_string();
        }
    }
    perry_runtime::fs::validate::describe_received(value)
}

fn throw_invalid_buf_arg(value: f64) -> ! {
    let message = format!(
        "The \"buf\" argument must be an instance of Buffer, TypedArray, or DataView. Received {}",
        describe_buf_received(value)
    );
    throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn throw_unknown_encoding(name: &str) -> ! {
    throw_type_error_with_code(
        &format!("Unknown encoding: {}", name),
        "ERR_UNKNOWN_ENCODING",
    )
}

unsafe fn string_from_nanboxed_for_error(bits: i64) -> String {
    let u = bits as u64;
    if u == JSValue::undefined().bits() {
        return "undefined".to_string();
    }
    if u == JSValue::null().bits() {
        return "null".to_string();
    }
    if u < 0x1000 {
        return format!("{}", bits);
    }
    let raw_pointer_like = (0x1000..0x0001_0000_0000_0000).contains(&u);
    if JSValue::from_bits(u).is_any_string() || raw_pointer_like {
        if let Some(s) = encoding_name_from_bits(bits) {
            return s;
        }
    }
    let f = f64::from_bits(u);
    if f.is_finite() && f.fract() == 0.0 {
        return format!("{}", f as i64);
    }
    if f.is_finite() {
        return format!("{}", f);
    }
    "unknown".to_string()
}

/// UTF-16LE write: pair bytes as little-endian u16 code units. The last
/// odd byte (if any) is buffered into `utf16_partial`.
/// Encode a UTF-16 surrogate code unit (U+D800..=U+DFFF) as 3 WTF-8 bytes.
/// This is the same 3-byte form regular UTF-8 would use for a BMP codepoint
/// in that range — invalid as strict UTF-8, valid as WTF-8. Perry's runtime
/// understands the encoding (`STRING_FLAG_HAS_LONE_SURROGATES`,
/// `isWellFormed`/`toWellFormed`, JSON.stringify escape).
fn push_wtf8_surrogate(out: &mut Vec<u8>, unit: u16) {
    let cp = unit as u32;
    out.push(0xE0 | ((cp >> 12) as u8 & 0x0F));
    out.push(0x80 | ((cp >> 6) as u8 & 0x3F));
    out.push(0x80 | (cp as u8 & 0x3F));
}

/// Encode any BMP code unit (or astral codepoint via surrogate pair input
/// path) into UTF-8 / WTF-8. For surrogates routes to `push_wtf8_surrogate`.
fn push_unit_wtf8(out: &mut Vec<u8>, unit: u16) {
    match unit {
        0xD800..=0xDFFF => push_wtf8_surrogate(out, unit),
        _ => {
            // Safe: non-surrogate BMP always has a char form.
            let c = unsafe { char::from_u32_unchecked(unit as u32) };
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            out.extend_from_slice(s.as_bytes());
        }
    }
}

fn write_utf16le(state: &mut StringDecoderHandle, bytes: &[u8]) -> Vec<u8> {
    let mut combined: Vec<u8> =
        Vec::with_capacity(bytes.len() + if state.utf16_partial.is_some() { 1 } else { 0 });
    if let Some(b) = state.utf16_partial.take() {
        combined.push(b);
    }
    combined.extend_from_slice(bytes);
    // Even number of bytes → consume all; odd → carry the last byte.
    let take = combined.len() & !1; // round down to even
    let trail = combined.len() - take;
    if trail == 1 {
        state.utf16_partial = Some(combined[take]);
    }
    let head = &combined[..take];
    let mut out: Vec<u8> = Vec::with_capacity(take);
    let mut iter = head.chunks_exact(2);
    for pair in iter.by_ref() {
        let unit = u16::from_le_bytes([pair[0], pair[1]]);
        if let Some(h) = state.utf16_high_surrogate.take() {
            // Expecting a low surrogate to pair with the buffered high.
            if (0xDC00..=0xDFFF).contains(&unit) {
                let cp = 0x10000 + (((h - 0xD800) as u32) << 10) + ((unit - 0xDC00) as u32);
                if let Some(c) = char::from_u32(cp) {
                    let mut buf = [0u8; 4];
                    let s = c.encode_utf8(&mut buf);
                    out.extend_from_slice(s.as_bytes());
                } else {
                    push_unit_wtf8(&mut out, 0xFFFD);
                }
            } else {
                // Lone high → emit the buffered high as WTF-8, then reprocess
                // this unit (which may itself be a high surrogate, BMP char,
                // or another lone low surrogate).
                push_wtf8_surrogate(&mut out, h);
                process_utf16_unit(&mut out, &mut state.utf16_high_surrogate, unit);
            }
        } else {
            process_utf16_unit(&mut out, &mut state.utf16_high_surrogate, unit);
        }
    }
    out
}

fn process_utf16_unit(out: &mut Vec<u8>, high: &mut Option<u16>, unit: u16) {
    match unit {
        0xD800..=0xDBFF => *high = Some(unit),
        0xDC00..=0xDFFF => push_wtf8_surrogate(out, unit),
        _ => push_unit_wtf8(out, unit),
    }
}

fn end_utf16le(state: &mut StringDecoderHandle, bytes: Option<&[u8]>) -> Vec<u8> {
    let mut out = match bytes {
        Some(b) => write_utf16le(state, b),
        None => Vec::new(),
    };
    // Any leftover lone byte at end is dropped (matches Node — the trailing
    // odd byte produces no character).
    state.utf16_partial = None;
    // Node returns a JS string containing the lone high surrogate code unit
    // here (e.g. `"\ud83d"` when only the first half of a surrogate pair was
    // ever fed in). Issue #1182: preserve it as WTF-8 so consumers like
    // JSON.stringify can re-emit the `\uXXXX` escape Node produces.
    if let Some(h) = state.utf16_high_surrogate.take() {
        push_wtf8_surrogate(&mut out, h);
    }
    out
}

/// Build a StringHeader from utf16le-decoded bytes, picking the WTF-8
/// constructor (which sets `STRING_FLAG_HAS_LONE_SURROGATES`) only when the
/// payload actually contains a lone surrogate triple. Strings with no
/// surrogates stay strictly UTF-8 so `isWellFormed()` keeps reporting true.
unsafe fn string_from_wtf8_bytes_if_needed(bytes: &[u8]) -> *mut StringHeader {
    if contains_wtf8_surrogate(bytes) {
        js_string_from_wtf8_bytes(bytes.as_ptr(), bytes.len() as u32)
    } else {
        js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
    }
}

/// Returns true if `bytes` contains at least one WTF-8 lone-surrogate
/// 3-byte sequence (0xED, 0xA0..=0xBF, 0x80..=0xBF).
fn contains_wtf8_surrogate(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == 0xED
            && (0xA0..=0xBF).contains(&bytes[i + 1])
            && (0x80..=0xBF).contains(&bytes[i + 2])
        {
            return true;
        }
        i += 1;
    }
    false
}

/// Base64 alphabet for `STANDARD` (RFC 4648), matching Node's
/// `base64` (not `base64url`).
const B64_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64_chunk(triplet: &[u8], out: &mut String) {
    // Encodes exactly 3 bytes into 4 base64 chars (full chunk).
    let b0 = triplet[0];
    let b1 = triplet[1];
    let b2 = triplet[2];
    out.push(B64_ALPHABET[(b0 >> 2) as usize] as char);
    out.push(B64_ALPHABET[(((b0 & 0x3) << 4) | (b1 >> 4)) as usize] as char);
    out.push(B64_ALPHABET[(((b1 & 0xF) << 2) | (b2 >> 6)) as usize] as char);
    out.push(B64_ALPHABET[(b2 & 0x3F) as usize] as char);
}

fn encode_base64_tail(tail: &[u8], out: &mut String, padded: bool) {
    // Final 1 or 2 bytes — produces 2 or 3 base64 chars + `=` padding to 4.
    match tail.len() {
        1 => {
            let b0 = tail[0];
            out.push(B64_ALPHABET[(b0 >> 2) as usize] as char);
            out.push(B64_ALPHABET[((b0 & 0x3) << 4) as usize] as char);
            if padded {
                out.push('=');
                out.push('=');
            }
        }
        2 => {
            let b0 = tail[0];
            let b1 = tail[1];
            out.push(B64_ALPHABET[(b0 >> 2) as usize] as char);
            out.push(B64_ALPHABET[(((b0 & 0x3) << 4) | (b1 >> 4)) as usize] as char);
            out.push(B64_ALPHABET[((b1 & 0xF) << 2) as usize] as char);
            if padded {
                out.push('=');
            }
        }
        _ => {}
    }
}

/// Base64 write: encode the bytes as base64 (this is the *encode*
/// direction — Node's `StringDecoder('base64')` turns binary input into
/// base64 text). Buffer 0..2 bytes if the running total isn't a multiple
/// of 3 so the next `write` can resume encoding cleanly.
fn write_base64(state: &mut StringDecoderHandle, bytes: &[u8]) -> String {
    let mut combined: Vec<u8> = Vec::with_capacity(state.base64_partial.len() + bytes.len());
    combined.extend_from_slice(&state.base64_partial);
    combined.extend_from_slice(bytes);
    state.base64_partial.clear();

    let take = (combined.len() / 3) * 3;
    let trail = &combined[take..];
    state.base64_partial.extend_from_slice(trail);

    let mut out = String::with_capacity((take / 3) * 4);
    for chunk in combined[..take].chunks_exact(3) {
        encode_base64_chunk(chunk, &mut out);
    }
    out
}

fn end_base64(state: &mut StringDecoderHandle, bytes: Option<&[u8]>, padded: bool) -> String {
    let mut out = match bytes {
        Some(b) => write_base64(state, b),
        None => String::new(),
    };
    if !state.base64_partial.is_empty() {
        encode_base64_tail(&state.base64_partial, &mut out, padded);
        state.base64_partial.clear();
    }
    out
}

/// Hex encoding: each byte → two lowercase hex chars. Stateless.
fn write_hex(_state: &mut StringDecoderHandle, bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(char::from_digit((b >> 4) as u32, 16).unwrap());
        out.push(char::from_digit((b & 0xF) as u32, 16).unwrap());
    }
    out
}

/// Latin-1 / binary: each byte maps 1:1 to a Unicode codepoint in
/// 0..=255. UTF-8 encode each char individually so the resulting String
/// is valid UTF-8.
fn write_latin1(_state: &mut StringDecoderHandle, bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        out.push(b as char);
    }
    out
}

/// ASCII: each byte masked to 7 bits, then mapped to a char. Anything
/// above 0x7F gets stripped to 0..=0x7F per Node's behaviour.
fn write_ascii(_state: &mut StringDecoderHandle, bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        out.push((b & 0x7F) as char);
    }
    out
}

fn raw_addr_from_value(value: f64) -> usize {
    let bits = value.to_bits();
    let js_value = JSValue::from_bits(bits);
    if js_value.is_pointer() || js_value.is_string() {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if !value.is_nan() && bits >= 0x1000 && bits < 0x0001_0000_0000_0000 {
        bits as usize
    } else {
        0
    }
}

/// Extract bytes from a Node-accepted StringDecoder input. Node accepts
/// strings directly plus Buffer/TypedArray/DataView byte views; ArrayBuffer
/// itself and arbitrary objects are invalid for `write`/`end`.
unsafe fn bytes_from_write_arg(value: f64) -> Vec<u8> {
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_any_string() {
        let ptr = js_get_string_pointer_unified(value) as *const StringHeader;
        if ptr.is_null() {
            throw_invalid_buf_arg(value);
        }
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        return std::slice::from_raw_parts(data, len).to_vec();
    }

    let addr = raw_addr_from_value(value);
    if addr >= 0x1000 && !perry_runtime::buffer::is_any_array_buffer(addr) {
        if let Some(bytes) = perry_runtime::buffer::bytes::no_gc(|scope| {
            let value = f64::from_bits(JSValue::pointer(addr as *const u8).bits());
            perry_runtime::buffer::bytes::bytes(value, scope)
                .ok()
                .map(<[u8]>::to_vec)
        }) {
            return bytes;
        }
    }
    throw_invalid_buf_arg(value)
}

/// `new StringDecoder(encoding)` — allocate a real StringDecoderHandle.
///
/// `encoding_bits` arrives as `i64` carrying the raw bits of the NaN-boxed
/// encoding argument (the codegen unboxed-to-i64 via `unbox_to_i64`).
/// Supported encodings are `utf8` / `utf-8`, `utf16le` / `ucs2`, `base64`,
/// `hex`, `latin1` / `binary`, and `ascii`. Unknown encodings throw
/// `ERR_UNKNOWN_ENCODING`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_string_decoder_new(encoding_bits: i64) -> i64 {
    let mode = if encoding_bits == 0
        || encoding_bits == 1
        || (encoding_bits as u64) == JSValue::undefined().bits()
        || (encoding_bits as u64) == JSValue::null().bits()
    {
        DecodingMode::Utf8
    } else {
        let name = string_from_nanboxed_for_error(encoding_bits);
        match parse_encoding(&name) {
            Some(mode) => mode,
            None => throw_unknown_encoding(&name),
        }
    };
    crate::common::register_reclaimable_handle(StringDecoderHandle::with_mode(mode))
}

/// Direct FFI for `decoder.write(buf)`. Used by the static
/// NATIVE_MODULE_TABLE dispatch arm (typed receiver path:
/// `const d = new StringDecoder("utf8"); d.write(buf)` where the HIR
/// captured `d`'s native-instance class). Receives a NaN-unboxed handle
/// (i64) for the receiver and a NaN-boxed (f64) buffer argument; the
/// return is a NaN-boxed (f64) string. Matches the
/// `(NA_F64) → NR_STR` shape declared in `NATIVE_MODULE_TABLE` — except
/// we return a String via STRING_TAG-NaN-boxed bits, which is what
/// `NR_F64` expects (NR_STR would do its own NaN-box on a raw pointer
/// and we'd double-box).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_string_decoder_write(handle: i64, buf: f64) -> f64 {
    dispatch_string_decoder(handle, "write", &[buf])
}

/// Direct FFI for `decoder.end(buf?)`. See `js_string_decoder_write` for
/// the call shape rationale. `buf` defaults to `undefined` (NaN-boxed)
/// when the user calls `d.end()` with no args — the dispatch impl
/// interprets that as "no buffer, just flush partial state".
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_string_decoder_end(handle: i64, buf: f64) -> f64 {
    let bits = buf.to_bits();
    if bits == JSValue::undefined().bits() {
        dispatch_string_decoder(handle, "end", &[])
    } else {
        dispatch_string_decoder(handle, "end", &[buf])
    }
}

/// Detect whether `handle` belongs to the StringDecoder registry. Used by
/// `common/dispatch.rs` to gate the dispatch arms — the global HANDLES
/// space is shared across stdlib classes and we don't want to claim a
/// foreign handle id whose method name happens to overlap.
pub fn is_string_decoder_handle(handle: i64) -> bool {
    with_handle::<StringDecoderHandle, bool, _>(handle, |_| true).unwrap_or(false)
}

/// Dispatch `write` / `end` method calls. Called from
/// `common/dispatch.rs::js_handle_method_dispatch` after the handle is
/// confirmed to live in the StringDecoder registry.
///
/// Returns NaN-boxed string values (STRING_TAG); `end()` with no args
/// flushes any partial-codepoint state as U+FFFD per Node semantics.
pub unsafe fn dispatch_string_decoder(handle: i64, method: &str, args: &[f64]) -> f64 {
    let h = match get_handle_mut::<StringDecoderHandle>(handle) {
        Some(h) => h,
        // undefined — caller already gated on is_string_decoder_handle,
        // so this is a defensive return for race conditions.
        None => return f64::from_bits(JSValue::undefined().bits()),
    };

    match method {
        "write" | "text" => {
            let bytes = if args.is_empty() {
                throw_invalid_buf_arg(f64::from_bits(JSValue::undefined().bits()))
            } else {
                bytes_from_write_arg(args[0])
            };
            let sh = match h.mode {
                DecodingMode::Utf16Le => {
                    let v = write_utf16le(h, &bytes);
                    string_from_wtf8_bytes_if_needed(&v)
                }
                _ => {
                    let s = match h.mode {
                        DecodingMode::Utf8 => h.utf8.write(&bytes),
                        DecodingMode::Base64 | DecodingMode::Base64Url => write_base64(h, &bytes),
                        DecodingMode::Hex => write_hex(h, &bytes),
                        DecodingMode::Latin1 => write_latin1(h, &bytes),
                        DecodingMode::Ascii => write_ascii(h, &bytes),
                        DecodingMode::Utf16Le => unreachable!(),
                    };
                    js_string_from_bytes(s.as_ptr(), s.len() as u32)
                }
            };
            f64::from_bits(0x7FFF_0000_0000_0000u64 | ((sh as u64) & 0x0000_FFFF_FFFF_FFFF))
        }
        "end" => {
            let bytes_opt = if args.is_empty() {
                None
            } else {
                let bits = args[0].to_bits();
                // undefined means no buffer, just flush. Null is a provided
                // value and must be validated through the write path.
                if bits == JSValue::undefined().bits() {
                    None
                } else {
                    Some(bytes_from_write_arg(args[0]))
                }
            };
            let bytes_ref = bytes_opt.as_deref();
            let sh = match h.mode {
                DecodingMode::Utf16Le => {
                    let v = end_utf16le(h, bytes_ref);
                    string_from_wtf8_bytes_if_needed(&v)
                }
                _ => {
                    let s = match h.mode {
                        DecodingMode::Utf8 => h.utf8.end(bytes_ref),
                        DecodingMode::Base64 => end_base64(h, bytes_ref, true),
                        DecodingMode::Base64Url => end_base64(h, bytes_ref, false),
                        // Hex / Latin1 / Ascii have no carry-over state — `end`
                        // is just a `write` with no trailing flush.
                        DecodingMode::Hex => match bytes_ref {
                            Some(b) => write_hex(h, b),
                            None => String::new(),
                        },
                        DecodingMode::Latin1 => match bytes_ref {
                            Some(b) => write_latin1(h, b),
                            None => String::new(),
                        },
                        DecodingMode::Ascii => match bytes_ref {
                            Some(b) => write_ascii(h, b),
                            None => String::new(),
                        },
                        DecodingMode::Utf16Le => unreachable!(),
                    };
                    js_string_from_bytes(s.as_ptr(), s.len() as u32)
                }
            };
            f64::from_bits(0x7FFF_0000_0000_0000u64 | ((sh as u64) & 0x0000_FFFF_FFFF_FFFF))
        }
        _ => f64::from_bits(JSValue::undefined().bits()),
    }
}

/// Dispatch property access for `write` / `end` (returns a bound-method
/// closure so `typeof dec.write === "function"`) and the state getters
/// `lastNeed` / `lastTotal` / `lastChar`. Called from
/// `common/dispatch.rs::js_handle_property_dispatch` after the handle is
/// confirmed to live in the StringDecoder registry.
///
/// `lastChar` returns a `Buffer` (BufferHeader pointer) holding the four
/// bytes of partial-codepoint storage, matching Node — its `last_char_len`
/// bytes are valid; the rest are zero. We always return a 4-byte buffer
/// so user code can index it without bounds checks, same as Node.
///
/// `write` / `end` reads return a bound-method closure built by
/// `js_class_method_bind`. When invoked the closure routes through
/// `js_native_call_method`, which strips the POINTER_TAG, sees a small
/// handle, and dispatches back to `dispatch_string_decoder` via
/// `HANDLE_METHOD_DISPATCH` — the exact path `dec.write(buf)` takes
/// when called inline. So `const w = dec.write; w(buf)` works too.
pub unsafe fn dispatch_string_decoder_property(handle: i64, property: &str) -> f64 {
    let h = match get_handle_mut::<StringDecoderHandle>(handle) {
        Some(h) => h,
        None => return f64::from_bits(JSValue::undefined().bits()),
    };

    match property {
        "lastNeed" => f64::from(h.utf8.last_need as i32),
        "lastTotal" => f64::from(h.utf8.last_total as i32),
        "lastChar" => perry_runtime::buffer::bytes::from_slice(
            perry_runtime::buffer::bytes::Brand::Buffer,
            &h.utf8.last_char,
        ),
        "encoding" => {
            let s = canonical_encoding_name(h.mode);
            let sh = js_string_from_bytes(s.as_ptr(), s.len() as u32);
            f64::from_bits(0x7FFF_0000_0000_0000u64 | ((sh as u64) & 0x0000_FFFF_FFFF_FFFF))
        }
        "constructor" => string_decoder_constructor_value(),
        "write" | "end" | "text" => {
            // Build a bound-method closure whose `this` is the
            // POINTER_TAG-NaN-boxed handle. The closure captures the
            // method-name byte pointer + length verbatim — we leak a
            // small static so the pointer stays valid for the closure's
            // lifetime. Three names total (`write`, `end`, `text`) so the
            // leak is bounded.
            let name_bytes: &'static [u8] = match property {
                "write" => b"write",
                "end" => b"end",
                _ => b"text",
            };
            let this_f64 = f64::from_bits(
                perry_runtime::value::HANDLE_TAG | ((handle as u64) & 0x0000_FFFF_FFFF_FFFF),
            );
            unsafe extern "C" {
                fn js_class_method_bind(
                    instance: f64,
                    method_name_ptr: *const u8,
                    method_name_len: usize,
                ) -> f64;
            }
            js_class_method_bind(this_f64, name_bytes.as_ptr(), name_bytes.len())
        }
        _ => f64::from_bits(JSValue::undefined().bits()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16le_end_emits_lone_high_surrogate_as_wtf8() {
        // Issue #1182: a high surrogate fed in with no matching low must be
        // returned verbatim by .end() — Node yields a JS string whose single
        // code unit is 0xD83D. We carry it across in WTF-8 (0xED 0xA0 0xBD).
        let mut s = StringDecoderHandle::with_mode(DecodingMode::Utf16Le);
        assert!(write_utf16le(&mut s, &[0x3D, 0xD8]).is_empty());
        assert_eq!(s.utf16_high_surrogate, Some(0xD83D));
        let tail = end_utf16le(&mut s, None);
        assert_eq!(tail, vec![0xED, 0xA0, 0xBD]);
        assert!(contains_wtf8_surrogate(&tail));
    }

    #[test]
    fn utf16le_lone_high_then_bmp_emits_wtf8_then_char() {
        // Buffered high surrogate followed by a non-low unit: Node emits the
        // lone high *and* the trailing BMP char (it does not collapse to
        // U+FFFD as the pre-#1182 behaviour did).
        let mut s = StringDecoderHandle::with_mode(DecodingMode::Utf16Le);
        // 0x3DD8 (high surrogate) + 0x6100 ('a' in UTF-16LE).
        let out = write_utf16le(&mut s, &[0x3D, 0xD8, 0x61, 0x00]);
        assert_eq!(out, vec![0xED, 0xA0, 0xBD, b'a']);
    }

    #[test]
    fn utf16le_valid_pair_still_decodes_to_astral() {
        // The fix must NOT regress the well-formed split-surrogate case.
        // 0x3DD8 0x4DDC is the UTF-16LE encoding of U+1F44D 👍.
        let mut s = StringDecoderHandle::with_mode(DecodingMode::Utf16Le);
        assert!(write_utf16le(&mut s, &[0x3D, 0xD8]).is_empty());
        let out = write_utf16le(&mut s, &[0x4D, 0xDC]);
        assert_eq!(out, "\u{1F44D}".as_bytes());
        assert!(!contains_wtf8_surrogate(&out));
    }
}
