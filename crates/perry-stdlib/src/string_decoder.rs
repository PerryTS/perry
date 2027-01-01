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
//! `utf8`, `utf16le`, `base64` and `base64url` hold back the bytes of an
//! incomplete character or group for the next write. `hex`, `latin1` and
//! `ascii` hold nothing.

use crate::common::handle::{get_handle_mut, with_handle};
use perry_runtime::buffer::{StringTooLong, decode_bytes_to_string};
use perry_runtime::utf8_stream_decoder::{Grouping, Utf8StreamDecoder};
use perry_runtime::{JSValue, StringHeader, js_get_string_pointer_unified, js_string_from_bytes};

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

/// An encoding and the bytes held back for the next write.
pub struct StringDecoderHandle {
    mode: DecodingMode,
    /// The incomplete character or group, held as every stream that honours
    /// `setEncoding("utf8")` does. Its `last_*` fields are the `lastNeed`,
    /// `lastTotal` and `lastChar` properties.
    held: Utf8StreamDecoder,
}

impl DecodingMode {
    /// How the bytes are grouped; `None` when each byte stands alone.
    fn grouping(self) -> Option<Grouping> {
        Grouping::of_encoding(self.buffer_tag())
    }

    /// The runtime's tag for this encoding (`js_buffer_to_string`).
    fn buffer_tag(self) -> i32 {
        match self {
            DecodingMode::Utf8 => 0,
            DecodingMode::Hex => 1,
            DecodingMode::Base64 => 2,
            DecodingMode::Base64Url => 3,
            DecodingMode::Latin1 => 4,
            DecodingMode::Ascii => 5,
            DecodingMode::Utf16Le => 6,
        }
    }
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
            held: Utf8StreamDecoder::new(),
        }
    }

    #[cfg(feature = "crypto")]
    pub(crate) fn mode(&self) -> DecodingMode {
        self.mode
    }

    /// `write(bytes)`: the characters `bytes` completes, as a new JS string.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> Result<*mut StringHeader, StringTooLong> {
        let complete = match self.mode.grouping() {
            Some(grouping) => self.held.take_complete(bytes, grouping),
            None => bytes.into(),
        };
        decode_bytes_to_string(&complete, self.mode.buffer_tag())
    }

    /// `end(bytes)`: `write(bytes)`, then whatever is still held back.
    pub(crate) fn end(&mut self, bytes: &[u8]) -> Result<*mut StringHeader, StringTooLong> {
        let rest = match self.mode.grouping() {
            Some(grouping) => self.held.take_all(bytes, grouping),
            None => bytes.into(),
        };
        decode_bytes_to_string(&rest, self.mode.buffer_tag())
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

pub(crate) fn canonical_encoding_name(mode: DecodingMode) -> &'static str {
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
    // An instance of a subclass holds its decoder.
    let held = js_stream_subclass_handle_get(this_value);
    let bits = if JSValue::from_bits(held.to_bits()).is_undefined() {
        this_value.to_bits()
    } else {
        held.to_bits()
    };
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
    let handle = unsafe { this_string_decoder_handle(this) };
    let undefined = JSValue::undefined().bits();
    if this.as_f64().to_bits() >> 48 == (perry_runtime::value::HANDLE_TAG >> 48)
        || buf.to_bits() == undefined
    {
        return unsafe { dispatch_string_decoder(handle, "end", &[buf]) };
    }
    // `end(buf)` is `this.write(buf)`, which a subclass can override, and then
    // what is still held.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(this.as_f64());
    let text = unsafe {
        perry_runtime::object::js_native_call_method(
            owner.get_nanbox_f64(),
            b"write".as_ptr() as *const _,
            5,
            &buf,
            1,
        )
    };
    let text = scope.root_nanbox_f64(text);
    let handle = unsafe {
        this_string_decoder_handle(perry_runtime::closure::JsThis::from_f64(
            owner.get_nanbox_f64(),
        ))
    };
    let rest = unsafe { dispatch_string_decoder(handle, "end", &[]) };
    perry_runtime::string::js_string_concat_box(text.get_nanbox_f64(), rest)
}

extern "C" fn string_decoder_proto_text(
    _closure: *const perry_runtime::closure::ClosureHeader,
    this: perry_runtime::closure::JsThis,
    buf: f64,
    offset: f64,
) -> f64 {
    unsafe { dispatch_string_decoder(this_string_decoder_handle(this), "text", &[buf, offset]) }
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
pub fn string_decoder_prototype_value() -> f64 {
    unsafe {
        let constructor = string_decoder_constructor_value();
        string_decoder_prototype_birth(constructor)
    }
}

/// R-STDLIB-BIRTH: the runtime mints the `StringDecoder` export (whichever
/// path reads it first: a namespace, a named import, `require`) and hands it
/// here, so its `prototype` exists before any code can read the constructor.
///
/// # Safety
/// `constructor` is a live value of the calling agent.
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

fn raw_addr_from_value(value: f64) -> usize {
    let bits = perry_runtime::value::flat_string_bits(value.to_bits());
    let js_value = JSValue::from_bits(bits);
    if js_value.is_pointer() || js_value.is_string() {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else {
        0
    }
}

/// The bytes of a Buffer, TypedArray or DataView; `write` and `end` refuse
/// any other object, an ArrayBuffer included.
unsafe fn bytes_from_write_arg(value: f64) -> Vec<u8> {
    let addr = raw_addr_from_value(value);
    if addr >= 0x1000
        && !perry_runtime::buffer::is_any_array_buffer(addr)
        && let Some(bytes) = perry_runtime::buffer::bytes::no_gc(|scope| {
            let value = f64::from_bits(JSValue::pointer(addr as *const u8).bits());
            perry_runtime::buffer::bytes::bytes(value, scope)
                .ok()
                .map(<[u8]>::to_vec)
        })
    {
        return bytes;
    }
    throw_invalid_buf_arg(value)
}

fn register_decoder(mode: DecodingMode) -> i64 {
    crate::common::register_reclaimable_handle(StringDecoderHandle::with_mode(mode))
}

/// The mode an encoding argument names. A String object names one as its text
/// does, but for the empty text.
unsafe fn mode_of(value: f64) -> DecodingMode {
    let encoding = JSValue::from_bits(value.to_bits());
    if encoding.is_undefined() || encoding.is_null() {
        return DecodingMode::Utf8;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let boxed = perry_runtime::object::js_util_types_is_string_object(value.get_nanbox_f64());
    let boxed = JSValue::from_bits(boxed.to_bits()).as_bool();
    let text = if boxed {
        let text = perry_runtime::value::js_jsvalue_to_string(value.get_nanbox_f64());
        f64::from_bits(JSValue::string_ptr(text).bits())
    } else {
        value.get_nanbox_f64()
    };
    perry_runtime::string::with_string_value_bytes(text, |name| {
        parse_encoding(&String::from_utf8_lossy(name)).filter(|_| !(boxed && name.is_empty()))
    })
    .flatten()
    .unwrap_or_else(|| perry_runtime::validators::throw_unknown_encoding(value.get_nanbox_f64()))
}

unsafe extern "C" {
    fn js_stream_subclass_handle_set(owner: f64, handle: f64) -> bool;
    fn js_stream_subclass_handle_get(owner: f64) -> f64;
}

/// `super(encoding)` of a subclass, and `StringDecoder.call(owner, encoding)`:
/// `owner` holds the decoder and has `encoding` as its own property. Gives
/// `owner`, or undefined when it can hold none.
pub(crate) unsafe fn init_subclass(owner: f64, encoding: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let mode = mode_of(encoding);
    let handle = register_decoder(mode);
    let handle = perry_runtime::value::js_nanbox_handle(handle);
    if !js_stream_subclass_handle_set(owner.get_nanbox_f64(), handle) {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let name = scope.root_nanbox_f64(string_value(canonical_encoding_name(mode)));
    let key = js_string_from_bytes(b"encoding".as_ptr(), 8);
    perry_runtime::object::js_object_set_field_by_name(
        perry_runtime::value::js_nanbox_get_pointer(owner.get_nanbox_f64())
            as *mut perry_runtime::object::ObjectHeader,
        key,
        name.get_nanbox_f64(),
    );
    owner.get_nanbox_f64()
}

/// `new StringDecoder(encoding)` — allocate a real StringDecoderHandle.
///
/// `encoding_bits` is the encoding argument's own word: its tag decides, and a
/// value that is neither a string nor absent is an unknown encoding.
/// Supported encodings are `utf8` / `utf-8`, `utf16le` / `ucs2`, `base64`,
/// `hex`, `latin1` / `binary`, and `ascii`. Unknown encodings throw
/// `ERR_UNKNOWN_ENCODING`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_string_decoder_new(encoding_bits: i64) -> i64 {
    let mode = mode_of(f64::from_bits(encoding_bits as u64));
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let name = scope.root_nanbox_f64(string_value(canonical_encoding_name(mode)));
    let handle = register_decoder(mode);
    // `encoding` is an ordinary own data property: every reflection, write and
    // delete finds it in the handle's own properties.
    perry_runtime::object::handle_expando::handle_expando_set(
        handle,
        "encoding",
        name.get_nanbox_f64(),
    );
    handle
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
pub(crate) unsafe extern "C" fn js_string_decoder_write(handle: i64, buf: f64) -> f64 {
    dispatch_string_decoder(handle, "write", &[buf])
}

/// Direct FFI for `decoder.end(buf?)`. See `js_string_decoder_write` for
/// the call shape rationale. `buf` defaults to `undefined` (NaN-boxed)
/// when the user calls `d.end()` with no args — the dispatch impl
/// interprets that as "no buffer, just flush partial state".
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_string_decoder_end(handle: i64, buf: f64) -> f64 {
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
///
/// # Safety
/// `args` holds live values of the calling agent.
pub unsafe fn dispatch_string_decoder(handle: i64, method: &str, args: &[f64]) -> f64 {
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let input = args.first().copied().unwrap_or(undefined);
    let is_string = JSValue::from_bits(input.to_bits()).is_any_string();
    // A string is text already: it comes back as it is, and the held bytes
    // keep waiting for a write of bytes.
    let decode = |bytes: &[u8], end: bool| {
        let text = get_handle_mut::<StringDecoderHandle>(handle)
            .map(|h| if end { h.end(bytes) } else { h.write(bytes) });
        text.map_or(undefined, |text| match text {
            Ok(text) => f64::from_bits(JSValue::string_ptr(text).bits()),
            Err(error) => error.throw(),
        })
    };
    match method {
        "write" if is_string => input,
        "write" => {
            let bytes = bytes_from_write_arg(input);
            decode(&bytes, false)
        }
        // `text(buf, offset)` starts over with `buf.slice(offset)`.
        "text" => {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let input = scope.root_nanbox_f64(input);
            let offset = args.get(1).copied().unwrap_or(undefined);
            let offset = perry_runtime::builtins::js_number_coerce(offset) as i32;
            if let Some(h) = get_handle_mut::<StringDecoderHandle>(handle) {
                h.held.reset();
            }
            if is_string {
                let text = js_get_string_pointer_unified(input.get_nanbox_f64());
                return perry_runtime::string::js_string_slice_value(
                    text as *const StringHeader,
                    offset,
                    i32::MAX,
                );
            }
            let bytes = bytes_from_write_arg(input.get_nanbox_f64());
            let start = if offset < 0 {
                bytes.len().saturating_sub(offset.unsigned_abs() as usize)
            } else {
                bytes.len().min(offset as usize)
            };
            decode(&bytes[start..], false)
        }
        "end" if is_string => {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let input = scope.root_nanbox_f64(input);
            let rest = decode(&[], true);
            perry_runtime::string::js_string_concat_box(input.get_nanbox_f64(), rest)
        }
        // Only an absent argument is no input; null is refused as `write` does.
        "end" if input.to_bits() == undefined.to_bits() => decode(&[], true),
        "end" => {
            let bytes = bytes_from_write_arg(input);
            decode(&bytes, true)
        }
        _ => undefined,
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
pub fn dispatch_string_decoder_property(handle: i64, property: &str) -> f64 {
    unsafe {
        let h = match get_handle_mut::<StringDecoderHandle>(handle) {
            Some(h) => h,
            None => return f64::from_bits(JSValue::undefined().bits()),
        };

        match property {
            "lastNeed" => f64::from(h.held.last_need as i32),
            "lastTotal" => f64::from(h.held.last_total as i32),
            "lastChar" => perry_runtime::buffer::bytes::from_slice(
                perry_runtime::buffer::bytes::Brand::Buffer,
                &h.held.last_char,
            ),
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
                let this_f64 = perry_runtime::value::js_nanbox_handle(handle as i64);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stored bytes of what each write returns, then of what `end` does.
    fn decode(mode: DecodingMode, writes: &[&[u8]]) -> Vec<Vec<u8>> {
        let mut decoder = StringDecoderHandle::with_mode(mode);
        let stored = |text: Result<*mut StringHeader, StringTooLong>| {
            let text = JSValue::string_ptr(text.ok().expect("a short string"));
            perry_runtime::string::with_string_value_bytes(
                f64::from_bits(text.bits()),
                <[u8]>::to_vec,
            )
            .expect("a string has bytes")
        };
        let mut calls: Vec<_> = writes.iter().map(|b| stored(decoder.write(b))).collect();
        calls.push(stored(decoder.end(&[])));
        calls
    }

    /// U+D83D alone, as WTF-8.
    const LONE_HIGH: &[u8] = &[0xED, 0xA0, 0xBD];

    /// The runtime asks after a call gave `undefined`: only a name the
    /// decoder does not have is a missing method (#17631).
    #[test]
    fn a_missing_method_is_told_from_one_that_returns_undefined() {
        let missing = |handle: i64, name: &str| unsafe {
            crate::common::dispatch::js_handle_method_missing(handle, name.as_ptr(), name.len())
        };
        crate::common::js_stdlib_init_dispatch();
        let decoder = unsafe { js_string_decoder_new(JSValue::undefined().bits() as i64) };
        assert_eq!(missing(decoder, "nope"), 1);
        assert_eq!(missing(decoder, "write"), 0);
        assert_eq!(missing(decoder, "end"), 0);
        // A handle of no listed kind answers nothing.
        assert_eq!(missing(i64::MAX, "nope"), 0);
    }

    /// Expected values are Node 26.12.1's.
    #[test]
    fn a_string_is_not_decoded_and_leaves_the_held_bytes() {
        let text = |value: f64| {
            perry_runtime::string::with_string_value_bytes(value, |bytes| {
                String::from_utf8_lossy(bytes).into_owned()
            })
            .expect("a string")
        };
        let bytes = |bytes: &[u8]| {
            use perry_runtime::buffer::bytes::{Brand, from_slice};
            from_slice(Brand::Buffer, bytes)
        };
        unsafe {
            crate::common::js_stdlib_init_dispatch();
            let decoder = js_string_decoder_new(string_value("base64").to_bits() as i64);
            let call = |method, args: &[f64]| text(dispatch_string_decoder(decoder, method, args));
            assert_eq!(call("write", &[bytes(&[0xE2])]), "");
            assert_eq!(
                call("write", &[string_value("a longer text")]),
                "a longer text"
            );
            assert_eq!(call("end", &[string_value("xyz")]), "xyz4g==");
            assert_eq!(call("write", &[bytes(&[0xE2])]), "");
            assert_eq!(call("text", &[bytes(b"abcde"), 2.0]), "Y2Rl");
            assert_eq!(call("text", &[string_value("abcde"), -2.0]), "de");
        }
    }

    #[test]
    fn utf16le_holds_a_high_surrogate_for_the_next_unit() {
        let calls = |writes: &[&[u8]]| decode(DecodingMode::Utf16Le, writes);
        let thumbs_up = "\u{1F44D}".as_bytes();
        assert_eq!(
            calls(&[&[0x3D, 0xD8], &[0x4D, 0xDC]]),
            [b"", thumbs_up, b""]
        );
        assert_eq!(calls(&[&[0x3D, 0xD8]]), [b"", LONE_HIGH]);
        assert_eq!(
            calls(&[&[0x3D, 0xD8, 0x61, 0x00]]),
            [&[LONE_HIGH, b"a"].concat()[..], b""]
        );
    }

    #[test]
    fn utf16le_returns_a_high_surrogate_whose_first_byte_was_held() {
        // Node 26.12.1 holds one group at a time: the odd byte, not the unit.
        assert_eq!(
            decode(DecodingMode::Utf16Le, &[&[0x3D], &[0xD8], &[0x61, 0x00]]),
            [b"", LONE_HIGH, b"a", b""]
        );
    }

    #[test]
    fn base64_modes_use_their_own_alphabet_and_padding_across_writes() {
        for (mode, middle, tail) in [
            (DecodingMode::Base64, "+//+", "/+8="),
            (DecodingMode::Base64Url, "-__-", "_-8"),
        ] {
            assert_eq!(
                decode(mode, &[&[251, 255], &[254, 255, 239]]),
                [b"", middle.as_bytes(), tail.as_bytes()]
            );
        }
    }
}
