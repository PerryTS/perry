//! Stream-lifecycle surface: the `js_ext_http2_*` session/stream
//! method+property dispatchers and the `js_node_http2_server_*` JS API.

use super::*;

use perry_ffi::{JsThis, StringHeader, alloc_string, get_handle, get_handle_mut};

use crate::server::request::handle_to_pointer_f64;
use crate::server::types::{TAG_UNDEFINED, read_string_header};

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
        if let Some(value) = emitter::dispatch(handle, &method, args) {
            return value;
        }
        let self_ref = handle_to_pointer_f64(handle);
        match method.as_str() {
            "request" => client_stream::open(handle, args),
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
                super::session::destroy_with(handle, args);
                self_ref
            }
            "ref" | "unref" => undef,
            "setLocalWindowSize" => {
                if let Some(window_size) = args.first().and_then(|v| numeric_value(*v))
                    && let Some(session) = get_handle_mut::<Http2SessionHandle>(handle)
                {
                    session.local_window_size = window_size as i64;
                }
                undef
            }
            "setTimeout" => {
                super::timeout::set(handle, args);
                self_ref
            }
            "ping" => queue_session_ping(handle, args),
            "settings" => queue_session_settings(handle, args),
            "goaway" => queue_session_goaway(handle, args),
            "origin" | "altsvc" if super::origin_frames::is_server(handle) => {
                if method == "origin" {
                    super::origin_frames::send_origin(handle, args);
                } else {
                    super::origin_frames::send_altsvc(handle, args);
                }
                undef
            }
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
            name if let Some(method) = emitter::method(handle, name) => {
                bind_handle_method(handle, method)
            }
            "close" => bind_handle_method(handle, b"close"),
            "destroy" => bind_handle_method(handle, b"destroy"),
            "ref" => bind_handle_method(handle, b"ref"),
            "unref" => bind_handle_method(handle, b"unref"),
            "setTimeout" => bind_handle_method(handle, b"setTimeout"),
            "setLocalWindowSize" => bind_handle_method(handle, b"setLocalWindowSize"),
            "ping" => bind_handle_method(handle, b"ping"),
            "settings" => bind_handle_method(handle, b"settings"),
            "goaway" => bind_handle_method(handle, b"goaway"),
            "origin" if super::origin_frames::is_server(handle) => {
                bind_handle_method(handle, b"origin")
            }
            "altsvc" if super::origin_frames::is_server(handle) => {
                bind_handle_method(handle, b"altsvc")
            }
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
            "originSet" => super::origin_frames::origin_set_value(handle),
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
                .map(|session| session_state_value(handle, session))
                .unwrap_or_else(empty_object_value),
            "socket" => session_socket(handle),
            _ => undef,
        }
    }
}

/// `session.socket`.
pub(super) fn session_socket(handle: i64) -> f64 {
    let socket = super::socket_of_session(handle);
    if perry_ext_net::native_transport::socket_link(socket).is_ok() {
        socket
    } else {
        client_socket(handle)
    }
}

/// The socket of a client session is no stream of the program's: it tells the
/// two ends of the connection and its state.
fn client_socket(handle: i64) -> f64 {
    let Some(session) = get_handle::<Http2SessionHandle>(handle) else {
        return empty_object_value();
    };
    let open = !session.connecting && !session.destroyed;
    let mut socket = serde_json::json!({
        "connecting": session.connecting,
        "destroyed": session.destroyed,
        "readable": open,
        "writable": open,
        "encrypted": session.encrypted,
    });
    if session.encrypted && session.connected {
        socket["alpnProtocol"] = session.alpn_protocol.as_str().into();
        let name = session.origins.server_name.as_deref();
        socket["servername"] = name.map_or(false.into(), Into::into);
    }
    let id = session.turnloop_conn;
    for (side, end) in [
        ("remote", perry_ffi::turnloop_net::peer_address(id)),
        ("local", perry_ffi::turnloop_net::local_address(id)),
    ] {
        if let Some(end) = end {
            socket[format!("{side}Address")] = end.address.into();
            socket[format!("{side}Port")] = end.port.into();
            socket[format!("{side}Family")] = format!("IPv{}", end.family).into();
        }
    }
    json_value(&socket)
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
        if let Some(value) = emitter::dispatch(handle, &method, args) {
            return value;
        }
        if let Some(value) = super::server_stream::dispatch(handle, &method, args) {
            return value;
        }
        let self_ref = handle_to_pointer_f64(handle);
        match method.as_str() {
            "setTimeout" | "priority" | "additionalHeaders" | "pushStream" | "sendTrailers" => {
                self_ref
            }
            _ => undef,
        }
    }
}

/// `http2SecureServer.address()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http2_server_address_json(handle: i64) -> *mut StringHeader {
    let s = get_handle::<Http2SecureServer>(handle)
        .map(|s| {
            if !s.base.listening {
                "null".to_string()
            } else if s.base.on_path {
                serde_json::json!(s.base.bound_host).to_string()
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

/// The `'close'` listener that `close(callback)` of a server that does not
/// listen leaves.
unsafe extern "C" fn refuse_close(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    // SAFETY: the one capture is the program's callback.
    let callback = scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    let error =
        super::server_stream::stream_error("Server is not running.", "ERR_SERVER_NOT_RUNNING");
    let undefined = f64::from_bits(TAG_UNDEFINED);
    // SAFETY: both values were read from live roots with no collection since.
    unsafe { perry_ffi::call_value(callback.get(), JsThis::from_f64(undefined), &[error]) }
}

/// `http2SecureServer.close(cb?)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_server_close(handle: i64, callback: i64) {
    let listens = get_handle::<Http2SecureServer>(handle).is_some_and(|it| it.base.listening);
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let callback = if callback.get() == 0 || listens {
        callback.get()
    } else {
        let refusal = perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(refuse_close, 0; with_flags(perry_ffi::FN_BUILTIN)),
            1,
        );
        // SAFETY: the closure was made just now with room for one capture.
        unsafe {
            perry_ffi::set_closure_capture_f64(refusal, 0, handle_to_pointer_f64(callback.get()));
        }
        refusal as i64
    };
    // Stop accepting first: `'close'` follows the last session's close.
    crate::server::http_server::close_server(handle, callback);
    mark_server_sessions_closed(handle);
    // `allowHTTP1` connections carry no session.
    crate::server::http_server::signal_connections_close(handle, true);
}

/// `http2SecureServer.on(event, cb)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_server_on(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    let event = read_string_header(event_name_ptr as *mut _).unwrap_or_default();
    if callback == 0 {
        super::server_stream::function_arg("listener", None);
    }
    crate::server::server_emitter::add(handle, &event, callback, false, false);
    f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
}
