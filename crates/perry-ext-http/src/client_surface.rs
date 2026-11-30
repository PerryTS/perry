//! ClientRequest metadata and client IncomingMessage FFI surface.

use super::*;
use perry_base64::Engine as _;
use std::fmt::Write as _;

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
            .and_then(|u| u.host_str().map(|s| s.to_string()))
            .unwrap_or_default()
    })
    .unwrap_or_default();
    alloc_string(&host).as_raw()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_path(handle: Handle) -> *mut StringHeader {
    let path = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
        url::Url::parse(&req.url)
            .map(|u| {
                let mut path = u.path().to_string();
                if path.is_empty() {
                    path.push('/');
                }
                if let Some(q) = u.query() {
                    path.push('?');
                    path.push_str(q);
                }
                path
            })
            .unwrap_or_default()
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
        out = map_to_js_object(&res.trailers);
    });
    if out.to_bits() == TAG_UNDEFINED {
        if let Some(server_out) = server_incoming_property(handle, "trailers") {
            return server_out;
        }
    }
    out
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
        if bits >> 48 == 0x7FFF || bits >> 48 == 0x7FFD {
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

pub(crate) fn body_chunk_value(body: &[u8], encoding: Option<&str>) -> f64 {
    match encoding {
        Some(encoding) => {
            let normalized = encoding.to_ascii_lowercase().replace(['-', '_'], "");
            let s = match normalized.as_str() {
                "base64" => perry_base64::engine::general_purpose::STANDARD.encode(body),
                "base64url" => perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(body),
                "hex" => {
                    let mut encoded = String::with_capacity(body.len() * 2);
                    for byte in body {
                        let _ = write!(&mut encoded, "{byte:02x}");
                    }
                    encoded
                }
                "latin1" | "binary" => body.iter().map(|byte| char::from(*byte)).collect(),
                "ascii" => body.iter().map(|byte| char::from(*byte & 0x7f)).collect(),
                "utf16le" | "ucs2" => {
                    let words = body
                        .chunks_exact(2)
                        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                        .collect::<Vec<_>>();
                    String::from_utf16_lossy(&words)
                }
                _ => String::from_utf8_lossy(body).into_owned(),
            };
            let header = alloc_string(&s);
            f64::from_bits(STRING_TAG | (header.as_raw() as u64 & PTR_MASK))
        }
        None => {
            let buf = perry_ffi::alloc_buffer(body);
            if buf.is_null() {
                f64::from_bits(TAG_UNDEFINED)
            } else {
                f64::from_bits(perry_ffi::JsValue::from_object_ptr(buf as usize as *mut u8).bits())
            }
        }
    }
}

/// Decode one streamed fragment while retaining bytes that need the next
/// fragment. `None` means the decoder intentionally has no JS chunk to emit.
pub(crate) fn streaming_body_chunk_value(
    body: &[u8],
    encoding: Option<&str>,
    pending: &mut Vec<u8>,
    end: bool,
) -> Option<f64> {
    let Some(encoding) = encoding else {
        return (!body.is_empty()).then(|| body_chunk_value(body, None));
    };
    let normalized = encoding.to_ascii_lowercase().replace(['-', '_'], "");
    if !matches!(
        normalized.as_str(),
        "base64" | "base64url" | "utf16le" | "ucs2"
    ) {
        return (!body.is_empty()).then(|| body_chunk_value(body, Some(encoding)));
    }

    pending.extend_from_slice(body);
    let mut emit_len = match normalized.as_str() {
        "base64" | "base64url" if end => pending.len(),
        "base64" | "base64url" => pending.len() / 3 * 3,
        _ => pending.len() / 2 * 2,
    };
    if !end && matches!(normalized.as_str(), "utf16le" | "ucs2") && emit_len >= 2 {
        let last = u16::from_le_bytes([pending[emit_len - 2], pending[emit_len - 1]]);
        if (0xd800..=0xdbff).contains(&last) {
            emit_len -= 2;
        }
    }
    if emit_len == 0 {
        if end {
            pending.clear();
        }
        return None;
    }
    let decoded = pending.drain(..emit_len).collect::<Vec<_>>();
    if end {
        // Node's utf16le StringDecoder ignores a final unmatched byte.
        pending.clear();
    }
    Some(body_chunk_value(&decoded, Some(encoding)))
}
