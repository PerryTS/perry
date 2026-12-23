//! Stream-lifecycle surface: the `js_ext_http2_*` session/stream
//! method+property dispatchers and the `js_node_http2_server_*` JS API.

use super::*;

use perry_ffi::{alloc_string, get_handle, get_handle_mut, register_handle, StringHeader};
use std::collections::HashMap;

use crate::server::request::handle_to_pointer_f64;
use crate::server::response::ResponseShape;
use crate::server::types::{
    jsvalue_to_body_bytes, jsvalue_to_owned_string, read_string_header, TAG_UNDEFINED,
};

#[unsafe(no_mangle)]
pub extern "C" fn js_ext_http2_session_is_handle(handle: i64) -> i32 {
    if get_handle::<Http2SessionHandle>(handle).is_some() {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ext_http2_stream_is_handle(handle: i64) -> i32 {
    if get_handle::<Http2StreamHandle>(handle).is_some() {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http2_session_dispatch_method(
    handle: i64,
    method_ptr: *const u8,
    method_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    unsafe {
        let undef = f64::from_bits(TAG_UNDEFINED);
        let method = String::from_utf8_lossy(std::slice::from_raw_parts(method_ptr, method_len))
            .into_owned();
        let args = if args_len > 0 && !args_ptr.is_null() {
            std::slice::from_raw_parts(args_ptr, args_len)
        } else {
            &[]
        };
        let self_ref = handle_to_pointer_f64(handle);
        match method.as_str() {
            "request" => {
                let headers = args.first().copied().unwrap_or(undef);
                let request_headers = parse_headers_object(headers);
                let end_stream = client_request_ends_stream(
                    &request_headers,
                    args.get(1).copied().unwrap_or(undef),
                );
                let stream_handle = register_handle(Http2StreamHandle {
                    session_handle: handle,
                    id: next_stream_id(),
                    pending: false,
                    closed: false,
                    destroyed: false,
                    aborted: false,
                    rst_code: 0,
                    headers_sent: false,
                    sent_headers: Vec::new(),
                    request_headers,
                    listeners: HashMap::new(),
                    encoding: None,
                    response_status: 200,
                    response_headers: Vec::new(),
                    turnloop_conn: 0,
                    turnloop_responded: false,
                    request_started: false,
                    close_queued: false,
                });
                if end_stream {
                    start_client_request(stream_handle, Vec::new());
                }
                handle_to_pointer_f64(stream_handle)
            }
            "on" | "addListener" if args.len() >= 2 => {
                if let Some(event) = raw_event_name(args[0]) {
                    if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
                        session
                            .listeners
                            .entry(event)
                            .or_default()
                            .push(closure_arg(Some(args[1])));
                    }
                }
                self_ref
            }
            // Both only start the end: the session is destroyed, and emits
            // `'close'`, when its transport has closed.
            "close" => {
                let callback = closure_arg(args.first().copied());
                let turnloop = super::turnloop_conn_of_session(handle);
                let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) else {
                    return self_ref;
                };
                if session.closed || session.destroyed {
                    return self_ref;
                }
                session.closed = true;
                if callback != 0 {
                    // A `'close'` listener, in registration order;
                    // `close_callbacks` marks it one-shot.
                    session.close_callbacks.push(callback);
                    session
                        .listeners
                        .entry("close".into())
                        .or_default()
                        .push(callback);
                }
                // Node's graceful close: GOAWAY(NO_ERROR, last_remote), then the
                // transport ends once every live stream has finished.
                match turnloop {
                    Some(conn) => crate::server::turnloop_h2::control::session_close(conn),
                    None => push_h2_event(Http2PendingEvent::ClientClose {
                        session_handle: handle,
                    }),
                }
                self_ref
            }
            "destroy" => {
                let turnloop = super::turnloop_conn_of_session(handle);
                let live = get_handle_mut::<Http2SessionHandle>(handle).is_some_and(|session| {
                    let live = !session.destroyed;
                    session.mark_destroyed();
                    live
                });
                // `destroy()` is the abrupt one: no GOAWAY, no drain.
                match turnloop {
                    Some(conn) => crate::server::turnloop_h2::control::session_destroy(conn),
                    None if live => push_h2_event(Http2PendingEvent::ClientClose {
                        session_handle: handle,
                    }),
                    None => {}
                }
                self_ref
            }
            "ref" | "unref" => undef,
            "setLocalWindowSize" => {
                if let Some(window_size) = args.first().and_then(|v| numeric_value(*v)) {
                    if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
                        session.local_window_size = window_size as i64;
                    }
                }
                undef
            }
            "setTimeout" => {
                let callback = args
                    .get(1)
                    .copied()
                    .map(|v| closure_arg(Some(v)))
                    .unwrap_or(0);
                if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
                    session.timeout_callback = callback;
                }
                self_ref
            }
            "ping" => queue_session_ping(handle, args),
            "settings" => queue_session_settings(handle, args),
            "goaway" => queue_session_goaway(handle, args),
            _ => undef,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http2_session_dispatch_property(
    handle: i64,
    property_ptr: *const u8,
    property_len: usize,
) -> f64 {
    unsafe {
        let undef = f64::from_bits(TAG_UNDEFINED);
        let property =
            String::from_utf8_lossy(std::slice::from_raw_parts(property_ptr, property_len))
                .into_owned();
        match property.as_str() {
            "request" => bind_handle_method(handle, b"request"),
            "on" => bind_handle_method(handle, b"on"),
            "addListener" => bind_handle_method(handle, b"addListener"),
            "close" => bind_handle_method(handle, b"close"),
            "destroy" => bind_handle_method(handle, b"destroy"),
            "ref" => bind_handle_method(handle, b"ref"),
            "unref" => bind_handle_method(handle, b"unref"),
            "setTimeout" => bind_handle_method(handle, b"setTimeout"),
            "setLocalWindowSize" => bind_handle_method(handle, b"setLocalWindowSize"),
            "ping" => bind_handle_method(handle, b"ping"),
            "settings" => bind_handle_method(handle, b"settings"),
            "goaway" => bind_handle_method(handle, b"goaway"),
            "type" => get_handle::<Http2SessionHandle>(handle)
                .map(|s| s.session_type as f64)
                .unwrap_or(0.0),
            "encrypted" => get_handle::<Http2SessionHandle>(handle)
                .map(|s| {
                    if s.connected {
                        bool_value(s.encrypted)
                    } else {
                        undef
                    }
                })
                .unwrap_or(undef),
            "connecting" => bool_value(
                get_handle::<Http2SessionHandle>(handle)
                    .map(|s| s.connecting)
                    .unwrap_or(false),
            ),
            "closed" => bool_value(
                get_handle::<Http2SessionHandle>(handle)
                    .map(|s| s.closed)
                    .unwrap_or(false),
            ),
            "destroyed" => bool_value(
                get_handle::<Http2SessionHandle>(handle)
                    .map(|s| s.destroyed)
                    .unwrap_or(false),
            ),
            "alpnProtocol" => get_handle::<Http2SessionHandle>(handle)
                .map(|s| {
                    if s.connected {
                        string_value(&s.alpn_protocol)
                    } else {
                        undef
                    }
                })
                .unwrap_or(undef),
            "pendingSettingsAck" => bool_value(
                get_handle::<Http2SessionHandle>(handle)
                    .map(|s| s.pending_settings_ack)
                    .unwrap_or(false),
            ),
            "localSettings" => get_handle::<Http2SessionHandle>(handle)
                .map(|s| settings_value(&s.local_settings))
                .unwrap_or_else(empty_object_value),
            "remoteSettings" => get_handle::<Http2SessionHandle>(handle)
                .map(|s| settings_value(&s.remote_settings))
                .unwrap_or_else(empty_object_value),
            "state" => get_handle::<Http2SessionHandle>(handle)
                .map(session_state_value)
                .unwrap_or_else(empty_object_value),
            "socket" => {
                let socket = super::socket_of_session(handle);
                if perry_ext_net::native_transport::socket_link(socket).is_ok() {
                    socket
                } else {
                    empty_object_value()
                }
            }
            _ => undef,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http2_stream_dispatch_method(
    handle: i64,
    method_ptr: *const u8,
    method_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    unsafe {
        let undef = f64::from_bits(TAG_UNDEFINED);
        let method = String::from_utf8_lossy(std::slice::from_raw_parts(method_ptr, method_len))
            .into_owned();
        let args = if args_len > 0 && !args_ptr.is_null() {
            std::slice::from_raw_parts(args_ptr, args_len)
        } else {
            &[]
        };
        let self_ref = handle_to_pointer_f64(handle);
        match method.as_str() {
            "on" | "addListener" if args.len() >= 2 => {
                if let Some(event) = raw_event_name(args[0]) {
                    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
                        stream
                            .listeners
                            .entry(event)
                            .or_default()
                            .push(closure_arg(Some(args[1])));
                    }
                }
                self_ref
            }
            "setEncoding" if !args.is_empty() => {
                if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
                    stream.encoding = jsvalue_to_owned_string(args[0]);
                }
                self_ref
            }
            "respond" if !args.is_empty() => {
                unsafe extern "C" {
                    fn js_is_truthy(value: f64) -> i32;
                }
                // Reading the option allocates, which can move the headers.
                let scope = perry_ffi::TransientRootScope::enter();
                let headers = scope.root_nanbox(args[0]);
                let end_stream = args.get(1).is_some_and(|options| {
                    let options = perry_ffi::JsValue::from_bits(options.to_bits());
                    let flag = perry_ffi::object_field_by_name(options, "endStream");
                    js_is_truthy(f64::from_bits(flag.bits())) != 0
                });
                let headers = parse_headers_object(headers.get());
                let mut bodyless = false;
                if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
                    stream.headers_sent = true;
                    stream.sent_headers = headers
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect();
                    stream.response_status = headers
                        .get(":status")
                        .and_then(|status| status.parse::<u16>().ok())
                        .unwrap_or(200);
                    stream.response_headers = headers
                        .iter()
                        .filter(|(name, _)| !name.starts_with(':'))
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect();
                    bodyless = matches!(stream.response_status, 204 | 205 | 304)
                        || stream.request_headers.get(":method").map(String::as_str)
                            == Some("HEAD");
                }
                // Node ends the stream itself when the response has no body.
                if end_stream || bodyless {
                    end_server_h2_stream(handle, Vec::new());
                }
                self_ref
            }
            "end" => {
                let body = args
                    .first()
                    .copied()
                    .and_then(jsvalue_to_body_bytes)
                    .unwrap_or_default();
                let is_server_stream = get_handle::<Http2StreamHandle>(handle)
                    .and_then(|stream| {
                        get_handle::<Http2SessionHandle>(stream.session_handle)
                            .map(|session| session.session_type == 0)
                    })
                    .unwrap_or(false);
                if is_server_stream {
                    end_server_h2_stream(handle, body);
                } else {
                    start_client_request(handle, body);
                }
                self_ref
            }
            "close" => {
                let code = args
                    .first()
                    .and_then(|v| numeric_value(*v))
                    .filter(|n| n.is_finite() && *n >= 0.0)
                    .map(|n| n as u32);
                let turnloop = super::turnloop_target_of_stream(handle);
                if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
                    stream.closed = true;
                    stream.destroyed = true;
                    stream.turnloop_responded = true;
                }
                // Node's `stream.close([code])` emits RST_STREAM with NO_ERROR by
                // default. The legacy transport had no way to send one at all.
                if let Some((conn, h2_id)) = turnloop {
                    crate::server::turnloop_h2::destroy_stream(conn, h2_id, code.unwrap_or(0));
                }
                self_ref
            }
            // Not implemented: answers without the file, so the client is not left waiting.
            "respondWithFD" | "respondWithFile" => {
                end_server_h2_stream(handle, Vec::new());
                self_ref
            }
            "setTimeout" | "priority" | "additionalHeaders" | "pushStream" | "sendTrailers" => {
                self_ref
            }
            _ => undef,
        }
    }
}

/// `stream.end([body])` on a server-side `Http2Stream`.
///
/// The frames are encoded and submitted on this thread.
fn end_server_h2_stream(handle: i64, body: Vec<u8>) {
    let turnloop = super::turnloop_target_of_stream(handle);
    let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) else {
        return;
    };
    if stream.turnloop_responded {
        return;
    }
    stream.closed = true;
    stream.destroyed = true;
    stream.headers_sent = true;
    let status = stream.response_status;
    // RFC 9113 §8.1.1: these carry no body, so they carry no length either.
    // Nothing drops the header on the way to a frame, so it is not added in
    // the first place.
    let bodyless = matches!(status, 204 | 304) || (100..200).contains(&status);
    let mut headers = stream.response_headers.clone();
    if !bodyless
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
    {
        headers.push(("Content-Length".to_string(), body.len().to_string()));
    }
    let shape = ResponseShape {
        status,
        status_message: None,
        headers,
        trailers: Vec::new(),
        body,
        auto_content_length: false,
    };
    if let Some((conn, h2_id)) = turnloop {
        stream.turnloop_responded = true;
        crate::server::turnloop_h2::h2_send_response(conn, h2_id, shape);
    }
}

/// `http2SecureServer.address()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http2_server_address_json(handle: i64) -> *mut StringHeader {
    let s = get_handle::<Http2SecureServer>(handle)
        .map(|s| {
            if !s.base.listening {
                "null".to_string()
            } else {
                let family = if s.base.bound_host.contains(':') {
                    "IPv6"
                } else {
                    "IPv4"
                };
                serde_json::json!({
                    "port": s.base.bound_port,
                    "address": s.base.bound_host,
                    "family": family,
                })
                .to_string()
            }
        })
        .unwrap_or_else(|| "null".to_string());
    alloc_string(&s).as_raw()
}

/// `http2SecureServer.close(cb?)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_server_close(handle: i64, callback: i64) {
    // Stop accepting first: `'close'` follows the last session's close.
    crate::server::server::close_server(handle, callback);
    mark_server_sessions_closed(handle);
    // `allowHTTP1` connections carry no session.
    crate::server::server::signal_connections_close(handle, true);
}

/// `http2SecureServer.on(event, cb)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_server_on(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    let event = read_string_header(event_name_ptr as *mut _).unwrap_or_default();
    if let Some(s) = get_handle_mut::<Http2SecureServer>(handle) {
        s.base.listeners.entry(event).or_default().push(callback);
    }
    f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
}
