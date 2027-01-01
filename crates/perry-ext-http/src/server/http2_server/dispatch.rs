//! What the members of the prototypes of `node:http2` run, by their names.

use super::*;

use perry_ffi::{JsThis, StringHeader, alloc_string, get_handle, get_handle_mut};

use crate::server::request::handle_to_pointer_f64;
use crate::server::types::TAG_UNDEFINED;

/// Run `method` of a session.
pub(super) fn session_method(handle: i64, method: &str, args: &[f64]) -> f64 {
    let undef = f64::from_bits(TAG_UNDEFINED);
    let self_ref = object::value(handle);
    match method {
        "request" => client_stream::open(handle, args),
        // Both only start the end: the session is destroyed, and emits
        // `'close'`, when its transport has closed.
        "close" => {
            let scope = perry_ffi::TransientRootScope::enter();
            let callback = scope.root_addr(closure_arg(args.first().copied()));
            let turnloop = super::turnloop_conn_of_session(handle);
            let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) else {
                return undef;
            };
            if session.closed || session.destroyed {
                return undef;
            }
            session.closed = true;
            if callback.get() != 0 {
                emitter::add(handle, "close", callback.get(), true, false);
            }
            // Node's graceful close: GOAWAY(NO_ERROR, last_remote), then the
            // transport ends once every live stream has finished.
            match turnloop {
                Some(conn) => crate::server::turnloop_h2::control::session_close(conn),
                None => push_h2_event(Http2PendingEvent::ClientClose {
                    session_handle: handle,
                }),
            }
            undef
        }
        "destroy" => {
            super::session::destroy_with(handle, args);
            undef
        }
        "ref" | "unref" => undef,
        "setLocalWindowSize" => {
            super::controls::set_local_window_size(handle, args);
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

/// A member of a session that tells of its state.
pub(super) fn session_property(handle: i64, name: &str) -> f64 {
    let undef = f64::from_bits(TAG_UNDEFINED);
    match name {
        "server" => get_handle::<Http2SessionHandle>(handle)
            .filter(|session| session.server_handle != 0)
            .map_or(undef, |session| object::value(session.server_handle)),
        "goawayCode" | "goawayLastStreamID" => {
            let [code, last] =
                get_handle::<Http2SessionHandle>(handle).map_or([0.0; 2], |session| session.goaway);
            if name == "goawayCode" { code } else { last }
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
            .filter(|s| !s.connecting)
            .map(|s| match is_told(handle) {
                true => settings_value(&s.local_settings),
                false => settings_value(&Http2SettingsState {
                    custom: s.local_settings.custom.clone(),
                    ..Default::default()
                }),
            })
            .unwrap_or_else(empty_object_value),
        "remoteSettings" => get_handle::<Http2SessionHandle>(handle)
            .filter(|s| !s.connecting)
            .map(|s| settings_value(&s.remote_settings))
            .unwrap_or_else(empty_object_value),
        "state" => get_handle::<Http2SessionHandle>(handle)
            .filter(|session| !session.connecting && !session.destroyed)
            .map(|session| session_state_value(handle, session))
            .unwrap_or_else(empty_object_value),
        "socket" => super::socket_proxy::of_session(handle),
        _ => undef,
    }
}

/// Whether the peer acknowledged the first SETTINGS of this side, which has the
/// values of the protocol until then.
fn is_told(handle: i64) -> bool {
    turnloop_conn_of_session(handle)
        .and_then(|conn| crate::server::turnloop_h2::conn::peek(conn, |c| c.core_settings_acked))
        .unwrap_or(true)
}

/// What a client tells of its connection: the two ends and the state.
pub(super) fn client_connection(handle: i64) -> f64 {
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
    let traffic = crate::server::turnloop_h2::conn::peek(id, |conn| conn.traffic);
    let [read, written] = traffic.unwrap_or_default();
    socket["bytesRead"] = read.into();
    socket["bytesWritten"] = written.into();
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

/// Run `method` of a stream.
///
/// # Safety
/// The arguments are live.
pub(super) unsafe fn stream_method(handle: i64, method: &str, args: &[f64]) -> f64 {
    // SAFETY: the caller's.
    if let Some(value) = unsafe { super::server_stream::dispatch(handle, method, args) } {
        return value;
    }
    match method {
        "setTimeout" | "priority" | "additionalHeaders" | "pushStream" | "sendTrailers" => {
            object::value(handle)
        }
        _ => f64::from_bits(TAG_UNDEFINED),
    }
}

/// `server.address()`, as JSON.
pub(crate) fn server_address(handle: i64) -> *mut StringHeader {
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

/// `server.close([callback])`.
/// `server.updateSettings(settings)`, for the connections from now on.
pub(crate) fn update_settings(handle: i64, given: f64) {
    server_stream::assert_object("settings", given);
    let Some(mut settings) =
        get_handle::<Http2SecureServer>(handle).map(|server| server.settings.clone())
    else {
        return;
    };
    settings.apply_value(given);
    if let Some(server) = get_handle_mut::<Http2SecureServer>(handle) {
        server.settings = settings;
    }
}

pub(crate) fn close_server(handle: i64, callback: i64) {
    let listens = get_handle::<Http2SecureServer>(handle).is_some_and(|it| it.base.listening);
    if callback != 0 {
        let scope = perry_ffi::TransientRootScope::enter();
        let callback = scope.root_addr(callback);
        let server = scope.root_nanbox(object::value(handle));
        let listener = match listens {
            true => callback.get(),
            false => {
                let refusal = perry_ffi::alloc_closure(
                    perry_ffi::js_function_info!(refuse_close, 0; with_flags(perry_ffi::FN_BUILTIN)),
                    1,
                );
                let callback = handle_to_pointer_f64(callback.get());
                // SAFETY: the closure was made just now with room for one capture.
                unsafe { perry_ffi::set_closure_capture_f64(refusal, 0, callback) };
                refusal as i64
            }
        };
        object::listen(server.get(), "close", listener, true);
    }
    // Stop accepting first: `'close'` follows the last session's close.
    crate::server::http_server::close_server(handle, 0);
    mark_server_sessions_closed(handle);
    // `allowHTTP1` connections carry no session.
    crate::server::http_server::signal_connections_close(handle, true);
}
