//! `node:http2` settings pack/unpack helpers (#3168).
//!
//! `getDefaultSettings()`, `getPackedSettings(settings)`, and
//! `getUnpackedSettings(buf)` are pure functions — no networking — but they
//! live here (the crate that owns the HTTP/2 surface) rather than in
//! `perry-runtime`, because `getPackedSettings` returns a `Buffer` and
//! `getUnpackedSettings` reads one. Buffer allocation/recognition must go
//! through the `perry-ffi` extern shims (`alloc_buffer`, `value_byte_slice`)
//! so the registry lookups resolve through the same runtime copy that the
//! program-side dispatch uses; a `perry-runtime`-internal implementation
//! hit the staticlib thread-local divergence (returned Buffers were not
//! recognized, input Buffers failed the registry check).
//!
//! HTTP/2 SETTINGS wire format: each setting is a 6-byte record of a
//! 2-byte big-endian identifier followed by a 4-byte big-endian value.
//! Packing emits records in a fixed identifier order; unpacking walks the
//! buffer in record order. Node-compatible validation throws
//! `ERR_HTTP2_INVALID_SETTING_VALUE`, `ERR_HTTP2_INVALID_PACKED_SETTINGS_LENGTH`,
//! and `ERR_INVALID_ARG_TYPE`.

use perry_ffi::{
    BufferHeader, ErrorKind, JsValue, StringHeader, TransientRootScope, TransientRootedNanbox,
    alloc_buffer, alloc_string, json_stringify, object_field_by_name, throw_with_code,
    value_byte_slice,
};
use serde_json::Value;
use std::collections::BTreeMap;

// SETTINGS identifiers (RFC 7540 §6.5.2 + RFC 8441).
const ID_HEADER_TABLE_SIZE: u16 = 0x1;
const ID_ENABLE_PUSH: u16 = 0x2;
const ID_MAX_CONCURRENT_STREAMS: u16 = 0x3;
const ID_INITIAL_WINDOW_SIZE: u16 = 0x4;
const ID_MAX_FRAME_SIZE: u16 = 0x5;
const ID_MAX_HEADER_LIST_SIZE: u16 = 0x6;
const ID_ENABLE_CONNECT_PROTOCOL: u16 = 0x8;

unsafe extern "C" {
    fn js_jsvalue_to_string(value: f64) -> *mut StringHeader;
    fn js_is_truthy(value: f64) -> i32;
    fn js_process_emit_warning(warning: f64, type_name: f64, code: f64);
}

const U32_MAX: u32 = u32::MAX;
// maxFrameSize is constrained to [2^14, 2^24 - 1].
const FRAME_MIN: u32 = 16_384;
const FRAME_MAX: u32 = 16_777_215;
const MAX_ADDITIONAL_SETTINGS: usize = 10;
/// The records with a name, in the order in which Node writes them.
const KNOWN_IDS: [u16; 7] = [
    ID_HEADER_TABLE_SIZE,
    ID_ENABLE_PUSH,
    ID_MAX_CONCURRENT_STREAMS,
    ID_INITIAL_WINDOW_SIZE,
    ID_MAX_FRAME_SIZE,
    ID_MAX_HEADER_LIST_SIZE,
    ID_ENABLE_CONNECT_PROTOCOL,
];

/// `http2.getDefaultSettings()`: Node's defaults, in Node's key order.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http2_get_default_settings() -> f64 {
    let number = |value: u32| JsValue::from_number(f64::from(value));
    let defaults = perry_ffi::alloc_null_proto_object(&[
        ("headerTableSize", number(4096)),
        ("enablePush", JsValue::from_bool(true)),
        ("initialWindowSize", number(65_535)),
        ("maxFrameSize", number(16_384)),
        ("maxConcurrentStreams", number(u32::MAX)),
        ("maxHeaderSize", number(65_535)),
        ("maxHeaderListSize", number(65_535)),
        ("enableConnectProtocol", JsValue::from_bool(false)),
    ]);
    f64::from_bits(defaults.bits())
}

/// `http2.getPackedSettings(settings)`: the records of a SETTINGS frame.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http2_get_packed_settings(settings_bits: i64) -> *mut BufferHeader {
    let value = JsValue::from_bits(settings_bits as u64);
    // The codegen passes 0 for a missing argument.
    if settings_bits == 0 || value.is_undefined() {
        return alloc_buffer(b"");
    }
    super::http2_server::server_stream::assert_object("settings", f64::from_bits(value.bits()));
    let roots = TransientRootScope::enter();
    let settings = roots.root_nanbox(f64::from_bits(value.bits()));
    let mut records = custom_records(&settings);
    // The order in which Node checks, which decides the error of two bad ones.
    for (name, id, min, max) in [
        ("headerTableSize", ID_HEADER_TABLE_SIZE, 0, U32_MAX),
        // Flow-control windows end at 2^31 - 1.
        (
            "initialWindowSize",
            ID_INITIAL_WINDOW_SIZE,
            0,
            i32::MAX as u32,
        ),
        ("maxFrameSize", ID_MAX_FRAME_SIZE, FRAME_MIN, FRAME_MAX),
        (
            "maxConcurrentStreams",
            ID_MAX_CONCURRENT_STREAMS,
            0,
            U32_MAX,
        ),
        ("maxHeaderListSize", ID_MAX_HEADER_LIST_SIZE, 0, U32_MAX),
        // The alias comes second and wins.
        ("maxHeaderSize", ID_MAX_HEADER_LIST_SIZE, 0, U32_MAX),
    ] {
        let value = setting(&settings, name);
        if value.is_undefined() {
            continue;
        }
        let Some(number) = in_range(value, min, max) else {
            throw_invalid_setting(name, value, ErrorKind::RangeError)
        };
        records.insert(id, number);
    }
    for (name, id) in [
        ("enablePush", ID_ENABLE_PUSH),
        ("enableConnectProtocol", ID_ENABLE_CONNECT_PROTOCOL),
    ] {
        let value = setting(&settings, name);
        if value.is_bool() {
            records.insert(id, value.to_bool() as u32);
        } else if !value.is_undefined() {
            throw_invalid_setting(name, value, ErrorKind::TypeError);
        }
    }
    let size = setting(&settings, "maxHeaderSize");
    let list_size = setting(&settings, "maxHeaderListSize");
    if size.is_number() && !(list_size.is_number() && size.to_number() == list_size.to_number()) {
        warn_of_alias();
    }

    let mut out = Vec::new();
    for id in KNOWN_IDS {
        if let Some(value) = records.remove(&id) {
            push_record(&mut out, id, value);
        }
    }
    for (id, value) in records {
        push_record(&mut out, id, value);
    }
    alloc_buffer(&out)
}

/// The checked `settings.customSettings`. A value that is no number is left out.
fn custom_records(settings: &TransientRootedNanbox) -> BTreeMap<u16, u32> {
    let mut records = BTreeMap::new();
    let custom = setting(settings, "customSettings");
    if custom.is_undefined() {
        return records;
    }
    if !custom.is_pointer() {
        let msg = format!(
            "The \"customSettings\" argument must be an instance of Number. {}",
            describe_received(custom)
        );
        throw_with_code(&msg, "ERR_INVALID_ARG_TYPE", ErrorKind::TypeError);
    }
    let entries = json_stringify(custom).and_then(|text| serde_json::from_str(&text).ok());
    let Some(Value::Object(entries)) = entries else {
        return records;
    };
    if entries.len() > MAX_ADDITIONAL_SETTINGS {
        throw_with_code(
            "Number of custom settings exceeds MAX_ADDITIONAL_SETTINGS",
            "ERR_HTTP2_TOO_MANY_CUSTOM_SETTINGS",
            ErrorKind::Error,
        );
    }
    for (id, value) in &entries {
        let Ok(number) = id.parse::<f64>() else {
            throw_invalid("Range Error", "NaN", ErrorKind::RangeError)
        };
        if !(0.0..=65_535.0).contains(&number) {
            throw_invalid("customSettings:id", id, ErrorKind::RangeError);
        }
        let Some(value) = value.as_f64() else {
            continue;
        };
        if !(0.0..=f64::from(U32_MAX)).contains(&value) {
            let text = fmt_number(value);
            throw_invalid("customSettings:value", &text, ErrorKind::RangeError);
        }
        records.insert(number as u16, value as u32);
    }
    records
}

fn warn_of_alias() {
    let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
    let text = alloc_string("settings.maxHeaderSize overwrite settings.maxHeaderListSize");
    let text = f64::from_bits(JsValue::from_string_ptr(text.as_raw()).bits());
    // SAFETY: a live string, and no type or code.
    unsafe { js_process_emit_warning(text, undefined, undefined) };
}

/// `http2.getUnpackedSettings(buf)` — decode a packed SETTINGS Buffer into
/// an object. Throws `ERR_INVALID_ARG_TYPE` for non-Buffer/TypedArray
/// input and `ERR_HTTP2_INVALID_PACKED_SETTINGS_LENGTH` when the byte
/// length is not a multiple of six.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http2_get_unpacked_settings(
    buf_bits: i64,
    options_bits: i64,
) -> *mut StringHeader {
    let value = JsValue::from_bits(buf_bits as u64);
    let len = perry_ffi::bytes::no_gc(|scope| value_byte_slice(value, scope).map(<[u8]>::len));
    let Some(len) = len else {
        throw_not_buffer(value)
    };
    if len % 6 != 0 {
        throw_with_code(
            "Packed settings length must be a multiple of six",
            "ERR_HTTP2_INVALID_PACKED_SETTINGS_LENGTH",
            ErrorKind::RangeError,
        );
    }
    let (json, window, frame) = perry_ffi::bytes::no_gc(|scope| {
        let bytes = value_byte_slice(value, scope).expect("validated byte value");
        let (mut window, mut frame) = (None, None);
        let mut parts: Vec<String> = Vec::new();
        let mut custom_settings = BTreeMap::new();
        let mut custom_position = None;
        let mut i = 0;
        while i + 6 <= bytes.len() {
            let id = u16::from_be_bytes([bytes[i], bytes[i + 1]]);
            let val = u32::from_be_bytes([bytes[i + 2], bytes[i + 3], bytes[i + 4], bytes[i + 5]]);
            match id {
                ID_HEADER_TABLE_SIZE => parts.push(format!("\"headerTableSize\":{val}")),
                ID_ENABLE_PUSH => parts.push(format!("\"enablePush\":{}", val != 0)),
                ID_MAX_CONCURRENT_STREAMS => parts.push(format!("\"maxConcurrentStreams\":{val}")),
                ID_INITIAL_WINDOW_SIZE => {
                    window = Some(val);
                    parts.push(format!("\"initialWindowSize\":{val}"));
                }
                ID_MAX_FRAME_SIZE => {
                    frame = Some(val);
                    parts.push(format!("\"maxFrameSize\":{val}"));
                }
                ID_MAX_HEADER_LIST_SIZE => {
                    // Node populates both aliases from identifier 6.
                    parts.push(format!("\"maxHeaderSize\":{val}"));
                    parts.push(format!("\"maxHeaderListSize\":{val}"));
                }
                ID_ENABLE_CONNECT_PROTOCOL => {
                    parts.push(format!("\"enableConnectProtocol\":{}", val != 0))
                }
                _ => {
                    // Node exposes unknown IDs, with the container inserted at
                    // the first unknown record and duplicate IDs last-wins.
                    if custom_position.is_none() {
                        custom_position = Some(parts.len());
                        parts.push(String::new());
                    }
                    custom_settings.insert(id, val);
                }
            }
            i += 6;
        }
        if let Some(position) = custom_position {
            // All u16 IDs are JS array-index keys, so enumerate them numerically.
            let custom_parts: Vec<String> = custom_settings
                .iter()
                .map(|(id, val)| format!("\"{id}\":{val}"))
                .collect();
            parts[position] = format!("\"customSettings\":{{{}}}", custom_parts.join(","));
        }
        (format!("{{{}}}", parts.join(",")), window, frame)
    });
    let options = JsValue::from_bits(options_bits as u64);
    if options.is_pointer() && truthy(object_field_by_name(options, "validate")) {
        // The only two that a u32 can break.
        let window = window.filter(|&size| size > i32::MAX as u32);
        let frame = frame.filter(|size| !(FRAME_MIN..=FRAME_MAX).contains(size));
        for (name, bad) in [("initialWindowSize", window), ("maxFrameSize", frame)] {
            if let Some(value) = bad {
                throw_invalid(name, &value.to_string(), ErrorKind::RangeError);
            }
        }
    }
    alloc_string(&json).as_raw()
}

// ── helpers ──────────────────────────────────────────────────────────

fn push_record(out: &mut Vec<u8>, id: u16, value: u32) {
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&value.to_be_bytes());
}

fn setting(settings: &TransientRootedNanbox, name: &str) -> JsValue {
    object_field_by_name(JsValue::from_bits(settings.get().to_bits()), name)
}

fn truthy(value: JsValue) -> bool {
    // SAFETY: a plain call on a live value.
    unsafe { js_is_truthy(f64::from_bits(value.bits())) != 0 }
}

/// A number whose raw value lies in `[min, max]`, truncated like Node's uint32
/// packing (`1.5` packs as `1`, `-0.5` is out of range). NaN fails neither
/// comparison, so it packs as `0` as in Node.
fn in_range(value: JsValue, min: u32, max: u32) -> Option<u32> {
    if !value.is_number() {
        return None;
    }
    let number = value.to_number();
    (!(number < f64::from(min) || number > f64::from(max))).then_some(number as u32)
}

fn throw_invalid_setting(name: &str, value: JsValue, kind: ErrorKind) -> ! {
    // SAFETY: a live value; the result is a live string.
    let text = unsafe { js_jsvalue_to_string(f64::from_bits(value.bits())) };
    throw_invalid(name, &read_js_string(JsValue::from_string_ptr(text)), kind)
}

fn throw_invalid(name: &str, value: &str, kind: ErrorKind) -> ! {
    let msg = format!("Invalid value for setting \"{name}\": {value}");
    throw_with_code(&msg, "ERR_HTTP2_INVALID_SETTING_VALUE", kind);
}

fn throw_not_buffer(value: JsValue) -> ! {
    let msg = format!(
        "The \"buf\" argument must be an instance of Buffer or TypedArray. {}",
        describe_received(value)
    );
    throw_with_code(&msg, "ERR_INVALID_ARG_TYPE", ErrorKind::TypeError);
}

/// Node's `validateBuffer`: the bytes of a Buffer, TypedArray or DataView.
pub(crate) fn checked_buffer(name: &str, value: JsValue) -> Vec<u8> {
    let bytes = perry_ffi::bytes::no_gc(|scope| value_byte_slice(value, scope).map(<[u8]>::to_vec));
    bytes.unwrap_or_else(|| {
        let msg = format!(
            "The \"{name}\" argument must be an instance of Buffer, TypedArray, or DataView. {}",
            describe_received(value)
        );
        throw_with_code(&msg, "ERR_INVALID_ARG_TYPE", ErrorKind::TypeError);
    })
}

/// `session.ping(payload)`'s payload, exactly eight bytes. Throws what Node
/// throws otherwise.
pub(crate) fn checked_ping_payload(value: JsValue) -> Vec<u8> {
    let bytes = checked_buffer("payload", value);
    if bytes.len() != 8 {
        throw_with_code(
            "HTTP2 ping payload must be 8 bytes",
            "ERR_HTTP2_PING_LENGTH",
            ErrorKind::RangeError,
        );
    }
    bytes
}

/// `session.ping()` without a function to call back.
pub(crate) fn throw_ping_callback(value: JsValue) -> ! {
    let msg = format!(
        "The \"callback\" argument must be of type function. {}",
        describe_received(value)
    );
    throw_with_code(&msg, "ERR_INVALID_ARG_TYPE", ErrorKind::TypeError);
}

/// The "Received ..." clause Node appends to `ERR_INVALID_ARG_TYPE`.
fn describe_received(value: JsValue) -> String {
    if value.is_null() {
        "Received null".to_string()
    } else if value.is_undefined() {
        "Received undefined".to_string()
    } else if value.is_bool() {
        format!("Received type boolean ({})", value.to_bool())
    } else if value.is_number() {
        format!("Received type number ({})", fmt_number(value.to_number()))
    } else if value.is_short_string() {
        format!(
            "Received type string ('{}')",
            value.to_owned_string().unwrap_or_default()
        )
    } else if value.is_string() {
        format!("Received type string ('{}')", read_js_string(value))
    } else {
        "Received an instance of Object".to_string()
    }
}

fn fmt_number(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn read_js_string(value: JsValue) -> String {
    let ptr = value.as_string_ptr();
    if ptr.is_null() {
        return String::new();
    }
    // SAFETY: `ptr` is a STRING_TAG-tagged StringHeader; bytes follow the
    // header and are bounded by `byte_len`.
    unsafe {
        let header = &*ptr;
        let len = header.byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(records: &[(u16, u32)]) -> String {
        let mut bytes = Vec::new();
        for &(id, value) in records {
            push_record(&mut bytes, id, value);
        }
        let buffer = alloc_buffer(&bytes);
        let result =
            js_node_http2_get_unpacked_settings(JsValue::from_object_ptr(buffer).bits() as i64, 0);
        read_js_string(JsValue::from_string_ptr(result))
    }

    fn pack(name: &str, value: impl std::fmt::Display) -> Result<Vec<u8>, f64> {
        let json = alloc_string(&format!("{{\"{name}\":{value}}}"));
        // SAFETY: the allocated JSON string is live for the parse call.
        let settings = unsafe { perry_runtime::json::js_json_parse(json.as_raw().cast()) };
        pack_object(JsValue::from_bits(settings.bits()))
    }

    fn pack_object(settings: JsValue) -> Result<Vec<u8>, f64> {
        perry_runtime::exception::catch_js_throw(|| {
            let buffer = js_node_http2_get_packed_settings(settings.bits() as i64);
            perry_ffi::bytes::no_gc(|scope| {
                value_byte_slice(JsValue::from_object_ptr(buffer), scope)
                    .expect("packed settings must be a Buffer")
                    .to_vec()
            })
        })
    }

    fn error_field(error: f64, name: &str) -> String {
        let key = alloc_string(name);
        let value = perry_runtime::object::js_object_get_field_by_name(
            error.to_bits() as *const perry_runtime::ObjectHeader,
            key.as_raw().cast(),
        );
        read_js_string(JsValue::from_bits(value.bits()))
    }

    #[test]
    fn packed_initial_window_size_boundaries() {
        crate::test_runtime::initialize();
        for value in [0, i32::MAX as u32] {
            let mut expected = Vec::new();
            push_record(&mut expected, ID_INITIAL_WINDOW_SIZE, value);
            assert_eq!(pack("initialWindowSize", value).unwrap(), expected);
        }
        for (name, id) in [
            ("headerTableSize", ID_HEADER_TABLE_SIZE),
            ("maxConcurrentStreams", ID_MAX_CONCURRENT_STREAMS),
            ("maxHeaderListSize", ID_MAX_HEADER_LIST_SIZE),
            ("maxHeaderSize", ID_MAX_HEADER_LIST_SIZE),
        ] {
            let mut expected = Vec::new();
            push_record(&mut expected, id, u32::MAX);
            assert_eq!(pack(name, u32::MAX).unwrap(), expected, "{name}");
        }
        for value in [1_u32 << 31, u32::MAX] {
            let error = pack("initialWindowSize", value)
                .expect_err("initialWindowSize must reject values at or above 2^31");
            assert_eq!(error_field(error, "name"), "RangeError");
            assert_eq!(
                error_field(error, "code"),
                "ERR_HTTP2_INVALID_SETTING_VALUE"
            );
            assert_eq!(
                error_field(error, "message"),
                format!("Invalid value for setting \"initialWindowSize\": {value}")
            );
        }
    }

    #[test]
    fn packed_fractional_values_range_check_raw_then_truncate() {
        crate::test_runtime::initialize();
        for (name, id, value, packed) in [
            ("headerTableSize", ID_HEADER_TABLE_SIZE, 1.5, 1),
            ("maxConcurrentStreams", ID_MAX_CONCURRENT_STREAMS, 7.25, 7),
            (
                "initialWindowSize",
                ID_INITIAL_WINDOW_SIZE,
                2147483646.9,
                i32::MAX as u32 - 1,
            ),
            ("maxFrameSize", ID_MAX_FRAME_SIZE, 16384.5, 16384),
            ("maxHeaderListSize", ID_MAX_HEADER_LIST_SIZE, 0.9, 0),
        ] {
            let mut expected = Vec::new();
            push_record(&mut expected, id, packed);
            assert_eq!(pack(name, value).unwrap(), expected, "{name} {value}");
        }
        for (name, value) in [
            ("headerTableSize", -0.5),
            ("headerTableSize", 4294967295.5),
            ("initialWindowSize", 2147483647.5),
            ("maxFrameSize", 16383.5),
            ("maxFrameSize", 16777215.5),
        ] {
            let error = pack(name, value).expect_err("raw value is out of range");
            assert_eq!(error_field(error, "name"), "RangeError");
            assert_eq!(
                error_field(error, "message"),
                format!("Invalid value for setting \"{name}\": {value}")
            );
        }
    }

    #[test]
    fn packed_nonfinite_values_pack_nan_as_zero_and_reject_infinity() {
        crate::test_runtime::initialize();
        // JSON.parse cannot produce NaN/Infinity, so build the object directly.
        for (name, id) in [
            ("headerTableSize", ID_HEADER_TABLE_SIZE),
            ("maxConcurrentStreams", ID_MAX_CONCURRENT_STREAMS),
            ("initialWindowSize", ID_INITIAL_WINDOW_SIZE),
            ("maxHeaderListSize", ID_MAX_HEADER_LIST_SIZE),
        ] {
            let settings =
                perry_ffi::alloc_null_proto_object(&[(name, JsValue::from_number(f64::NAN))]);
            let mut expected = Vec::new();
            push_record(&mut expected, id, 0);
            assert_eq!(pack_object(settings).unwrap(), expected, "{name} NaN");
            for (value, text) in [
                (f64::INFINITY, "Infinity"),
                (f64::NEG_INFINITY, "-Infinity"),
            ] {
                let settings =
                    perry_ffi::alloc_null_proto_object(&[(name, JsValue::from_number(value))]);
                let error = pack_object(settings).expect_err("infinite settings are out of range");
                assert_eq!(error_field(error, "name"), "RangeError");
                assert_eq!(
                    error_field(error, "code"),
                    "ERR_HTTP2_INVALID_SETTING_VALUE"
                );
                assert_eq!(
                    error_field(error, "message"),
                    format!("Invalid value for setting \"{name}\": {text}")
                );
            }
        }
    }

    #[test]
    fn unpacked_custom_settings_preserve_wire_position_and_numeric_order() {
        assert_eq!(
            unpack(&[
                (1, 42),
                (9999, 301),
                (8, 1),
                (65535, u32::MAX),
                (9, 10),
                (7, 1),
                (0, 2),
                (9999, 3),
                (65535, 0),
                (6, u32::MAX)
            ]),
            concat!(
                "{\"headerTableSize\":42,",
                "\"customSettings\":{\"0\":2,\"7\":1,\"9\":10,\"9999\":3,\"65535\":0},",
                "\"enableConnectProtocol\":true,",
                "\"maxHeaderSize\":4294967295,\"maxHeaderListSize\":4294967295}"
            )
        );
    }

    #[test]
    fn unpacked_custom_settings_unknown_only_and_first_record() {
        assert_eq!(
            unpack(&[(9999, 301)]),
            "{\"customSettings\":{\"9999\":301}}"
        );
        assert_eq!(
            unpack(&[(65535, u32::MAX), (1, 42), (7, 0)]),
            "{\"customSettings\":{\"7\":0,\"65535\":4294967295},\"headerTableSize\":42}"
        );
    }

    #[test]
    fn unpacked_custom_settings_omitted_for_known_records() {
        assert_eq!(unpack(&[]), "{}");
        assert_eq!(
            unpack(&[
                (1, 4096),
                (2, 2),
                (3, u32::MAX),
                (4, 65535),
                (5, 1),
                (6, 42),
                (8, 2)
            ]),
            concat!(
                "{\"headerTableSize\":4096,\"enablePush\":true,",
                "\"maxConcurrentStreams\":4294967295,\"initialWindowSize\":65535,",
                "\"maxFrameSize\":1,\"maxHeaderSize\":42,\"maxHeaderListSize\":42,",
                "\"enableConnectProtocol\":true}"
            )
        );
    }
}
