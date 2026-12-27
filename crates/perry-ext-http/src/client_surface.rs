//! ClientRequest metadata and client IncomingMessage FFI surface.

use super::*;

/// `IncomingMessage.setEncoding(encoding)` for client responses. The same
/// static `IncomingMessage` class tag is used for server requests, so a client
/// registry miss is forwarded to the server-side handle implementation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_incoming_message_set_encoding(
    handle: Handle,
    encoding_ptr: *const StringHeader,
) -> Handle {
    unsafe {
        if let Some(v) = crate::server::request_payload::call(
            handle,
            b"setEncoding",
            &[crate::server::request_payload::string_arg(encoding_ptr)],
        ) {
            return (v.to_bits() & crate::server::request_payload::PTR_MASK) as i64;
        }
        let encoding = read_str(encoding_ptr).unwrap_or_else(|| "utf8".to_string());
        let mut matched = false;
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
            res.encoding = Some(encoding.clone());
            res.decoder_pending.clear();
            matched = true;
        });
        if matched {
            return handle;
        }

        unsafe extern "C" {
            fn js_ext_http_incoming_message_is_handle(handle: i64) -> i32;
            fn js_node_http_im_set_encoding(handle: i64, encoding_ptr: *const StringHeader) -> i64;
        }
        if js_ext_http_incoming_message_is_handle(handle) != 0 {
            js_node_http_im_set_encoding(handle, encoding_ptr);
        }
        handle
    }
}

/// `res.pipe(dest)` for a client `IncomingMessage`: remember the destination
/// writable so the body-delivery handlers forward each chunk to `dest.write()`
/// and finish it with `dest.end()`. Returns `dest` per Node's
/// pipe-returns-destination contract (node-fetch keeps only the return value:
/// `const body = res.pipe(new PassThrough())`). Without this the destination
/// never receives data and `response.text()` hangs forever.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_incoming_message_pipe(handle: Handle, dest: f64) -> f64 {
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        res.pipes.push(dest.to_bits());
    });
    client_incoming_read::on_pipe_added(handle);
    dest
}

/// Distinct external-client setter for stdlib fallback dispatch. The legacy
/// `js_http_incoming_message_set_encoding` symbol is shared with perry-stdlib.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http_client_incoming_message_set_encoding(
    handle: Handle,
    encoding_ptr: *const StringHeader,
) -> Handle {
    unsafe {
        let encoding = read_str(encoding_ptr).unwrap_or_else(|| "utf8".to_string());
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
            res.encoding = Some(encoding);
            res.decoder_pending.clear();
        });
        handle
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_method(handle: Handle) -> *mut StringHeader {
    let method = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| req.method.clone())
        .unwrap_or_default();
    alloc_string(&method).as_raw()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_protocol(handle: Handle) -> *mut StringHeader {
    let protocol = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
        url::Url::parse(&req.url)
            .map(|u| format!("{}:", u.scheme()))
            .unwrap_or_default()
    })
    .unwrap_or_default();
    alloc_string(&protocol).as_raw()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_host(handle: Handle) -> *mut StringHeader {
    let host = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
        url::Url::parse(&req.url)
            .ok()
            .and_then(|u| crate::request_target::bare_host(&u).map(String::from))
            .unwrap_or_default()
    })
    .unwrap_or_default();
    alloc_string(&host).as_raw()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_path(handle: Handle) -> *mut StringHeader {
    let path = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
        crate::request_target::path(req)
    })
    .unwrap_or_default();
    alloc_string(&path).as_raw()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_listener_count(
    handle: Handle,
    event_ptr: *const StringHeader,
) -> f64 {
    unsafe {
        let event = match read_str(event_ptr) {
            Some(e) => e,
            None => return 0.0,
        };
        with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            let explicit = req.listeners.get(&event).map(|v| v.len()).unwrap_or(0);
            let implicit_response = if event == "response" && req.response_callback != 0 {
                1
            } else {
                0
            };
            (explicit + implicit_response) as f64
        })
        .unwrap_or(0.0)
    }
}

// ------------------------------------------------------------------
// FFI: IncomingMessage accessors
// ------------------------------------------------------------------

/// `1` if `handle` is registered as an `IncomingMessageHandle`,
/// `0` otherwise. Used by perry-stdlib's `js_handle_property_dispatch`
/// to gate the `res.statusCode` / `res.headers` arms — keeps the
/// property-name match from accidentally returning IncomingMessage
/// fields for an unrelated handle whose id collides.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_is_incoming_message(handle: Handle) -> i32 {
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |_| ())
        .map(|_| 1)
        .unwrap_or(0)
}

/// Distinct external-client probe for stdlib fallback dispatch.
#[unsafe(no_mangle)]
pub extern "C" fn js_ext_http_client_incoming_message_is_handle(handle: Handle) -> i32 {
    js_http_is_incoming_message(handle)
}

/// `res.statusCode`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_status_code(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"statusCode") {
        return v;
    }
    let mut out = 0.0;
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        out = res.status_code as f64;
    });
    out
}

/// `res.statusMessage`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_status_message(handle: Handle) -> *mut StringHeader {
    if let Some(s) = crate::server::request_payload::get_str(handle, b"statusMessage") {
        return s;
    }
    let mut out: *mut StringHeader = std::ptr::null_mut();
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        out = alloc_string(&res.status_message).as_raw();
    });
    if out.is_null() {
        alloc_string("").as_raw()
    } else {
        out
    }
}

/// `res.headers` — returns a NaN-boxed object (bits returned as f64).
/// The receiving codegen-side `f64`-typed slot stores the bits, so
/// the user's TS code sees an Object as expected.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_response_headers(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"headers") {
        return v;
    }
    let mut out = f64::from_bits(TAG_UNDEFINED);
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        out = build_response_headers_object(&res.headers);
    });
    if out.to_bits() == TAG_UNDEFINED {
        if let Some(server_out) = server_incoming_property(handle, "headers") {
            return server_out;
        }
    }
    out
}

/// `res.trailers` — HTTP trailers populated after the body completes.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_response_trailers(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"trailers") {
        return v;
    }
    let mut out = f64::from_bits(TAG_UNDEFINED);
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        out = build_response_headers_object(&res.trailers);
    });
    if out.to_bits() == TAG_UNDEFINED {
        if let Some(server_out) = server_incoming_property(handle, "trailers") {
            return server_out;
        }
    }
    out
}

/// `res.rawTrailers`: `[name, value, ...]`, the names as they came.
pub(crate) fn raw_trailers(handle: Handle) -> f64 {
    let trailers =
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| res.trailers.clone());
    crate::response_headers::build_raw_headers_array(&trailers.unwrap_or_default())
}

/// `res.trailersDistinct`: every value of each name.
pub(crate) fn trailers_distinct(handle: Handle) -> f64 {
    let mut distinct: Vec<(String, Vec<String>)> = Vec::new();
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        for (name, value) in &res.trailers {
            let name = name.to_ascii_lowercase();
            match distinct.iter_mut().find(|(known, _)| *known == name) {
                Some((_, values)) => values.push(value.clone()),
                None => distinct.push((name, vec![value.clone()])),
            }
        }
    });
    let fields: Vec<String> = distinct
        .iter()
        .map(|(name, values)| format!("{}:{}", serde_json::json!(name), serde_json::json!(values)))
        .collect();
    crate::server::http2_server::json_text(&format!("{{{}}}", fields.join(",")))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_incoming_message_socket(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"socket") {
        return v;
    }
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |response| {
        if response.socket_handle == 0 {
            f64::from_bits(TAG_UNDEFINED)
        } else {
            f64::from_bits(
                perry_ffi::JsValue::from_object_ptr(response.socket_handle as usize as *mut u8)
                    .bits(),
            )
        }
    })
    .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
}

/// `res.rawHeaders` (#10467) — see `build_raw_headers_array` for the
/// header-casing caveat on the pooled reqwest path.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_response_raw_headers(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"rawHeaders") {
        return v;
    }
    let mut out = f64::from_bits(TAG_UNDEFINED);
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        out = crate::response_headers::build_raw_headers_array(&res.headers);
    });
    if out.to_bits() == TAG_UNDEFINED {
        if let Some(server_out) = server_incoming_property(handle, "rawHeaders") {
            return server_out;
        }
    }
    out
}

/// `res.httpVersion` — `"{major}.{minor}"` (#10467). The codegen native
/// table routes both client responses and server `IncomingMessage`s
/// through this entry (shared `class_filter`), so a registry miss here
/// falls back to the server accessor rather than defaulting blindly —
/// otherwise every server-side `req.httpVersion` would read back "1.1"
/// regardless of the real negotiated version.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_response_http_version(handle: Handle) -> *mut StringHeader {
    if let Some(s) = crate::server::request_payload::get_str(handle, b"httpVersion") {
        return s;
    }
    let mut out: Option<String> = None;
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        out = Some(format!("{}.{}", res.http_version.0, res.http_version.1));
    });
    if let Some(s) = out {
        return alloc_string(&s).as_raw();
    }
    if let Some(server_out) = server_incoming_property(handle, "httpVersion") {
        let bits = server_out.to_bits();
        if JsValue::from_bits(bits).is_string() || JsValue::from_bits(bits).is_pointer() {
            return (bits & PTR_MASK) as *mut StringHeader;
        }
    }
    alloc_string("1.1").as_raw()
}

/// `res.httpVersionMajor` (#10467). Same shared-`class_filter` fallback as
/// `js_http_response_http_version` — a server `req.httpVersionMajor` must
/// still resolve through the server accessor.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_response_http_version_major(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"httpVersionMajor") {
        return v;
    }
    if let Some(v) =
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| res.http_version.0 as f64)
    {
        return v;
    }
    server_incoming_property(handle, "httpVersionMajor").unwrap_or(1.0)
}

/// `res.httpVersionMinor` (#10467). Same shared-`class_filter` fallback as
/// `js_http_response_http_version`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_response_http_version_minor(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"httpVersionMinor") {
        return v;
    }
    if let Some(v) =
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| res.http_version.1 as f64)
    {
        return v;
    }
    server_incoming_property(handle, "httpVersionMinor").unwrap_or(1.0)
}

/// `res.complete` (#10467) — `true` once the body has been fully received
/// (Node's aborted-download check). Same shared-`class_filter` fallback as
/// `js_http_response_http_version` — a server `req.complete` must still
/// resolve through the server accessor (`js_node_http_im_complete`, via
/// the dynamic dispatcher, which already returns a boxed JS boolean here).
#[unsafe(no_mangle)]
pub extern "C" fn js_http_response_complete(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"complete") {
        return v;
    }
    if let Some(v) = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |res| {
        if res.complete {
            TAG_TRUE
        } else {
            TAG_FALSE
        }
    }) {
        return f64::from_bits(v);
    }
    if let Some(server_out) = server_incoming_property(handle, "complete") {
        return server_out;
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `res.req` — the ClientRequest paired with a client IncomingMessage.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_incoming_message_req(handle: Handle) -> f64 {
    if let Some(v) = crate::server::request_payload::get(handle, b"req") {
        return v;
    }
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |response| {
        if response.request_handle == 0 {
            f64::from_bits(TAG_UNDEFINED)
        } else {
            f64::from_bits(
                perry_ffi::JsValue::from_object_ptr(response.request_handle as usize as *mut u8)
                    .bits(),
            )
        }
    })
    .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
}

fn server_incoming_property(handle: Handle, property_name: &str) -> Option<f64> {
    unsafe extern "C" {
        fn js_ext_http_incoming_message_is_handle(handle: i64) -> i32;
        fn js_ext_http_incoming_message_dispatch_property(
            handle: i64,
            property_ptr: *const u8,
            property_len: usize,
        ) -> f64;
    }
    unsafe {
        if js_ext_http_incoming_message_is_handle(handle) == 0 {
            return None;
        }
        Some(js_ext_http_incoming_message_dispatch_property(
            handle,
            property_name.as_ptr(),
            property_name.len(),
        ))
    }
}

/// The runtime's Buffer encoding tag; an unknown name decodes as utf8.
fn encoding_tag(name: &str) -> i32 {
    let normalized = name.to_ascii_lowercase().replace(['-', '_'], "");
    match normalized.as_str() {
        "hex" => 1,
        "base64" => 2,
        "base64url" => 3,
        "latin1" | "binary" => 4,
        "ascii" => 5,
        "utf16le" | "ucs2" => 6,
        _ => 0,
    }
}

/// How many leading bytes decode to `units` characters, a partial character or
/// group counting whole; more than there are when the bytes fall short.
pub(crate) fn bytes_of_text(bytes: &[u8], encoding: &str, units: usize) -> usize {
    match encoding_tag(encoding) {
        0 => {
            let (mut at, mut seen) = (0, 0);
            for chunk in bytes.utf8_chunks() {
                for c in chunk.valid().chars() {
                    if seen >= units {
                        return at;
                    }
                    at += c.len_utf8();
                    seen += c.len_utf16();
                }
                if seen >= units {
                    return at;
                }
                let invalid = chunk.invalid();
                let unfinished = at + invalid.len() == bytes.len()
                    && std::str::from_utf8(invalid).is_err_and(|e| e.error_len().is_none());
                if !invalid.is_empty() && !unfinished {
                    at += invalid.len();
                    seen += 1;
                }
            }
            if seen >= units {
                at
            } else {
                bytes.len() + 1
            }
        }
        1 => units.div_ceil(2),
        2 | 3 => units.div_ceil(4).saturating_mul(3),
        6 => units.saturating_mul(2),
        _ => units,
    }
}

/// [`perry_ffi::take_decodable`] by encoding name.
pub(crate) fn take_decodable<'a>(
    pending: &mut Vec<u8>,
    chunk: &'a [u8],
    encoding: &str,
    end: bool,
) -> std::borrow::Cow<'a, [u8]> {
    perry_ffi::take_decodable(pending, chunk, encoding_tag(encoding), end)
}

pub(crate) fn body_chunk_value(body: &[u8], encoding: Option<&str>) -> f64 {
    let value = match encoding {
        Some(encoding) => perry_ffi::decode_bytes(body, encoding_tag(encoding)),
        None => {
            let buf = perry_ffi::alloc_buffer(body);
            if buf.is_null() {
                perry_ffi::JsValue::UNDEFINED
            } else {
                perry_ffi::JsValue::from_object_ptr(buf)
            }
        }
    };
    f64::from_bits(value.bits())
}

/// Decode one streamed fragment while retaining bytes that need the next
/// fragment. `None` means the decoder intentionally has no JS chunk to emit.
pub(crate) fn streaming_body_chunk_value(
    body: &[u8],
    encoding: Option<&str>,
    pending: &mut Vec<u8>,
    end: bool,
) -> Option<f64> {
    let ready = match encoding {
        Some(name) => take_decodable(pending, body, name, end),
        None => body.into(),
    };
    (!ready.is_empty()).then(|| body_chunk_value(&ready, encoding))
}
