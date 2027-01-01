//! The seam between the turnloop HTTP/2 transport and the JS-visible handles.
//!
//! Everything here runs **inside the completion sink**, so none of it may call
//! JS. Each function either mutates an `Http2SessionHandle` /
//! `Http2StreamHandle` record, or pushes an `Http2PendingEvent` onto the queue
//! `process_pending_h2_events` drains on the main thread's own tick — which is
//! exactly where the `h2` task's `push_h2_event` put the same events, so the
//! event-loop phase order does not move.

use super::stream_state::Transport;
use super::*;

use perry_ffi::{get_handle, get_handle_mut, register_handle};

use crate::server::http2_session_settings::Http2SettingsState;

/// A session handle for a connection turnloop just accepted.
pub(crate) fn register_turnloop_server_session(
    server_handle: i64,
    socket: f64,
    peer_port: u16,
    encrypted: bool,
    alpn: &str,
    local_settings: Http2SettingsState,
) -> i64 {
    let session_handle = register_handle(Http2SessionHandle {
        activity_count: crate::server::http_server::activity::new_session_count(false),
        socket_value: socket,
        socket_incarnation: perry_ext_net::native_transport::snapshot(socket),
        owner_agent: perry_ffi::agent_post::current_agent(),
        server_handle,
        connection_port: peer_port,
        session_event_emitted: false,
        connect_event_emitted: false,
        session_type: 0,
        connected: true,
        encrypted,
        alpn_protocol: alpn.to_string(),
        connecting: false,
        closed: false,
        destroyed: false,
        pending_settings_ack: true,
        authority: String::new(),
        local_settings,
        remote_settings: Http2SettingsState::default(),
        object: f64::from_bits(TAG_UNDEFINED),
        close_emitted: false,
        ping_sent: Default::default(),
        settings_sent: Default::default(),
        server_timeout: false,
        closes_last: false,
        identity_callback: 0,
        turnloop_conn: 0,
        destroy_error: f64::from_bits(TAG_UNDEFINED),
        block_list: f64::from_bits(TAG_UNDEFINED),
        settings_error: f64::from_bits(TAG_UNDEFINED),
        origins: Default::default(),
        goaway: [0.0; 2],
        socket_proxy: f64::from_bits(TAG_UNDEFINED),
    });
    if !encrypted {
        announce_session(server_handle, session_handle);
    }
    session_handle
}

/// Queues the server's `'session'` and `'secureConnection'`: at once in
/// plaintext, and with TLS when the handshake is done and its client taken.
pub(crate) fn announce_session(server_handle: i64, session_handle: i64) {
    use crate::server::http_server::server_has_event_listener;
    let is_heard = get_handle::<Http2SecureServer>(server_handle).is_some_and(|server| {
        server_has_event_listener(&server.base, "session")
            || !server.plaintext && server_has_event_listener(&server.base, "secureConnection")
    });
    if is_heard {
        push_h2_event(Http2PendingEvent::Session {
            server_handle,
            session_handle,
        });
    }
}

/// Record which turnloop connection carries a session.
pub(crate) fn bind_turnloop_session(session_handle: i64, conn_id: i64) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.turnloop_conn = conn_id;
    }
}

/// A client session's local TCP port, which is how `local_server_session_event_ready`
/// pairs it with the server session of an in-process loopback connection.
pub(crate) fn bind_turnloop_client_port(session_handle: i64, port: u16) {
    if port == 0 {
        return;
    }
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.connection_port = port;
    }
}

/// The turnloop connection a session handle rides on, or `None` on the legacy
/// transport. Every control surface routes on this.
pub(crate) fn socket_of_session(session: i64) -> f64 {
    perry_ffi::get_handle::<Http2SessionHandle>(session)
        .filter(|session| session.owner_agent == perry_ffi::agent_post::current_agent())
        .map(|session| session.socket_value)
        .unwrap_or(f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()))
}

pub(crate) fn turnloop_conn_of_session(
    session_handle: i64,
) -> Option<crate::server::turnloop_h2::target::Target> {
    use crate::server::turnloop_h2::target::Target;
    let session = get_handle::<Http2SessionHandle>(session_handle)?;
    if session.owner_agent != perry_ffi::agent_post::current_agent() {
        return None;
    }
    if perry_ext_net::native_transport::socket_link(session.socket_value).is_ok() {
        Some(Target::Session(session_handle))
    } else if session.turnloop_conn != 0 {
        Some(Target::Client(session.turnloop_conn))
    } else {
        None
    }
}

pub(crate) fn turnloop_target_of_stream(
    stream_handle: i64,
) -> Option<(crate::server::turnloop_h2::target::Target, u32)> {
    let stream = get_handle::<Http2StreamHandle>(stream_handle)?;
    if stream.id <= 0 {
        return None;
    }
    Some((
        turnloop_conn_of_session(stream.session_handle)?,
        stream.id as u32,
    ))
}

pub(crate) fn mark_turnloop_client_connected(session_handle: i64, protocol: &str) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.connected = true;
        session.connecting = false;
        session.pending_settings_ack = true;
        session.encrypted = protocol == "h2";
        session.alpn_protocol = protocol.to_string();
    }
    push_h2_event(Http2PendingEvent::ClientConnect { session_handle });
}

/// The session's protocol is done and its transport is ending. It is
/// destroyed, and emits `'close'`, only when the transport has closed
/// ([`emit_session_close`]).
pub(crate) fn mark_turnloop_session_closed(session_handle: i64) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.connecting = false;
    }
}

/// A transport failure destroys the session before its `'error'`, as Node's
/// `destroy(err)` does; its `'close'` still waits for the transport's close.
fn mark_failed(session_handle: i64) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.mark_destroyed();
    }
}

/// The peer ended the connection: Node closes the session, so `closed` holds
/// at its `'close'`.
pub(crate) fn mark_turnloop_session_ended(session_handle: i64) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.closed = true;
    }
}

/// An `allowHTTP1` handoff gave the session's socket to the HTTP/1 server.
/// The session no longer resolves to it, so `server.close()` (which destroys
/// its server's sessions) or `session.destroy()` cannot cut off the HTTP/1
/// connection; Node creates no HTTP/2 session for such a connection at all.
/// The session's `'close'` still follows the socket's.
pub(crate) fn release_turnloop_session_socket(session_handle: i64) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.socket_value = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
        session.socket_incarnation = None;
    }
}

/// The session's transport is gone: no frame reaches a wire again.
pub(crate) fn detach_turnloop_session(session_handle: i64) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.turnloop_conn = 0;
    }
}

/// A server session failed. Its streams end with the error; the socket has it
/// next, and `'sessionError'` and the session's `'error'` precede its
/// `'close'`. A session has one error, also when that was the peer's goodbye.
pub(crate) fn fail_server_session(session_handle: i64, error: impl FnOnce() -> f64) {
    let session = get_handle::<Http2SessionHandle>(session_handle);
    if session.is_none_or(|it| it.destroyed || it.destroy_error.to_bits() != TAG_UNDEFINED) {
        return;
    }
    let error = error();
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.mark_destroyed();
        session.destroy_error = error;
    }
    push_h2_event(Http2PendingEvent::SessionFailed { session_handle });
}

/// The socket of a server session has an error that did not come from the
/// transport: as in Node, that destroys the session at once.
pub(crate) fn fail_socket_session(session_handle: i64, error: f64) {
    let is_open = get_handle::<Http2SessionHandle>(session_handle).is_some_and(|it| !it.destroyed);
    if is_open {
        fail_server_session(session_handle, || error);
        super::session::destroy_streams(session_handle, Some(error), Some(2), true);
    }
}

/// What the socket of a failed session is destroyed with.
pub(crate) fn error_of_session(session_handle: i64) -> Option<f64> {
    let error = get_handle::<Http2SessionHandle>(session_handle)?.destroy_error;
    perry_ffi::JsValue::from_bits(error.to_bits())
        .is_pointer()
        .then_some(error)
}

/// Node's `NghttpError` for a session that failed with `code`.
pub(crate) fn codec_error(code: &str) -> f64 {
    use crate::server::turnloop_h2::conn::{FLOODED, TOO_MANY_INVALID};
    match code {
        "FLOW_CONTROL_ERROR" => nghttp_error("Flow control error", -524.0),
        FLOODED => nghttp_error(
            "Flooding was detected in this HTTP/2 session, and it must be closed",
            -904.0,
        ),
        TOO_MANY_INVALID => error_with_errno(
            "Too many invalid HTTP/2 frames",
            "ERR_HTTP2_TOO_MANY_INVALID_FRAMES",
            -902.0,
        ),
        _ => nghttp_error("Protocol error", -505.0),
    }
}

/// Node's `NghttpError` for what a peer did.
pub(crate) fn nghttp_error(message: &str, errno: f64) -> f64 {
    error_with_errno(message, "ERR_HTTP2_ERROR", errno)
}

fn error_with_errno(message: &str, code: &str, errno: f64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let error = scope.root_nanbox(server_stream::stream_error(message, code));
    // SAFETY: the rooted error is a live object.
    unsafe { perry_ffi::runtime_set(error.get(), b"errno", errno) };
    error.get()
}

/// The session's socket failed. `target` is the peer a failed `connect` was
/// attempting; Node names it in the message and on the error.
pub(crate) fn queue_turnloop_session_error(
    session_handle: i64,
    syscall: &str,
    code: &str,
    target: Option<perry_ffi::turnloop_net::Endpoint>,
) {
    let session = get_handle::<Http2SessionHandle>(session_handle);
    if session.is_none_or(|session| session.destroyed) {
        return;
    }
    mark_failed(session_handle);
    push_h2_event(Http2PendingEvent::SessionSocketError {
        session_handle,
        syscall: syscall.to_string(),
        code: code.to_string(),
        target,
    });
}

/// Each address of the peer's name failed.
pub(crate) fn queue_turnloop_session_unreachable(
    session_handle: i64,
    attempts: Vec<(String, perry_ffi::turnloop_net::Endpoint)>,
) {
    mark_failed(session_handle);
    push_h2_event(Http2PendingEvent::SessionUnreachable {
        session_handle,
        attempts,
    });
}

/// The `blockList` of the client session refused its connect.
pub(crate) fn queue_turnloop_session_blocked(session_handle: i64, message: String) {
    mark_failed(session_handle);
    push_h2_event(Http2PendingEvent::ClientError {
        session_handle,
        message,
        code: Some("ERR_IP_BLOCKED".to_string()),
        other_host: None,
    });
}

/// The client session's TLS handshake failed. Node's `'error'` is an `Error`
/// whose `.code` is the cause, e.g. `DEPTH_ZERO_SELF_SIGNED_CERT`; `failure` is
/// the session's `"CODE: text"` failure.
pub(crate) fn queue_turnloop_session_tls_error(
    session_handle: i64,
    failure: &str,
    other_host: Option<perry_ext_net::turnloop_tls::OtherHost>,
) {
    if session_handle == 0 {
        return;
    }
    mark_failed(session_handle);
    let (code, message) = perry_ext_net::turnloop_tls::node_failure(failure);
    push_h2_event(Http2PendingEvent::ClientError {
        session_handle,
        message,
        code: Some(code.to_string()),
        other_host,
    });
}

/// The client's `checkServerIdentity` has to accept `peer` before the session
/// uses the connection.
pub(crate) fn queue_turnloop_identity(
    session_handle: i64,
    peer: perry_ext_net::turnloop_tls::PeerToJudge,
) {
    push_h2_event(Http2PendingEvent::ClientIdentity {
        session_handle,
        peer,
    });
}

/// The peer broke the protocol: Node's `NghttpError`.
pub(crate) fn queue_turnloop_protocol_error(session_handle: i64, code: &str) {
    if session_handle != 0 {
        refuse_turnloop_session(session_handle, || super::codec_error(code));
    }
}

/// A client session ends with the error of `reason`.
pub(crate) fn refuse_turnloop_session(session_handle: i64, reason: impl FnOnce() -> f64) {
    mark_failed(session_handle);
    let reason = reason();
    push_h2_event(Http2PendingEvent::ClientRefused {
        session_handle,
        reason,
    });
}

/// The peer's SETTINGS arrived; Node emits `'remoteSettings'`.
pub(crate) fn queue_turnloop_remote_settings(session_handle: i64, settings: Http2SettingsState) {
    if session_handle == 0 {
        return;
    }
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.remote_settings = settings.clone();
    }
    push_h2_event(Http2PendingEvent::SessionSettingsEvent {
        session_handle,
        event: "remoteSettings",
        settings,
    });
}

pub(crate) fn server_has_stream_listener(server_handle: i64) -> bool {
    get_handle::<Http2SecureServer>(server_handle)
        .map(|server| crate::server::http_server::server_has_event_listener(&server.base, "stream"))
        .unwrap_or(false)
}

/// A server-side `Http2Stream` object for the `'stream'` event, carrying the
/// **real** RFC 9113 stream id.
pub(crate) fn register_turnloop_stream_handle(
    session_handle: i64,
    conn_id: i64,
    h2_id: i64,
) -> i64 {
    register_stream(session_handle, Some((conn_id, h2_id)))
}

pub(super) fn register_stream(session_handle: i64, peer: Option<(i64, i64)>) -> i64 {
    use super::stream_state::StreamState;
    let client = peer.is_none();
    let (conn_id, h2_id) = peer.unwrap_or_default();
    register_handle(Http2StreamHandle {
        owner_agent: perry_ffi::agent_post::current_agent(),
        session_handle,
        id: h2_id,
        pending: client,
        closed: false,
        destroyed: false,
        aborted: false,
        rst_code: 0,
        headers_sent: client,
        sent_headers: f64::from_bits(TAG_UNDEFINED),
        sent_entries: None,
        sent_trailers: f64::from_bits(TAG_UNDEFINED),
        sent_info_headers: f64::from_bits(TAG_UNDEFINED),
        object: f64::from_bits(TAG_UNDEFINED),
        turnloop_conn: conn_id,
        exchange: None,
        state: Some(if client {
            StreamState::client()
        } else {
            StreamState::new()
        }),
        close_queued: false,
    })
}

/// A peer RST_STREAM on one stream. Its siblings are untouched: this pushes an
/// event for exactly one handle and nothing else.
pub(crate) fn queue_turnloop_stream_reset(stream_handle: i64, code: u32, in_order: bool) {
    report(stream_handle, Transport::Reset(code), in_order);
}

/// The session's transport is gone, or going.
pub(crate) fn queue_turnloop_stream_error(stream_handle: i64, in_order: bool) {
    report(stream_handle, Transport::Lost, in_order);
}

/// A stream whose data comes as events hears of it `in_order`, after them.
fn report(stream_handle: i64, how: Transport, in_order: bool) {
    let stream = get_handle_mut::<Http2StreamHandle>(stream_handle);
    let Some(state) = stream.and_then(|stream| stream.state.as_mut()) else {
        return;
    };
    if in_order {
        push_h2_event(Http2PendingEvent::ClientStreamOver { stream_handle, how });
    } else {
        state.report(how);
    }
}

/// The transport let go of the stream. The stream decides then what is left to
/// do (`server_stream::settle`).
pub(crate) fn mark_turnloop_stream_closed(stream_handle: i64, in_order: bool) {
    let first = get_handle_mut::<Http2StreamHandle>(stream_handle).is_some_and(|stream| {
        if let Some(state) = stream.state.as_mut().filter(|_| !in_order) {
            state.report(Transport::Done);
        }
        stream.turnloop_conn = 0;
        !std::mem::replace(&mut stream.close_queued, true)
    });
    if first {
        push_h2_event(Http2PendingEvent::ClientStreamClose { stream_handle });
    }
}

pub(crate) fn queue_turnloop_goaway(
    session_handle: i64,
    code: u32,
    last_stream: u32,
    opaque: Vec<u8>,
) {
    if session_handle == 0 {
        return;
    }
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        // A code is the error of the session, whatever its socket reports next.
        if !matches!(session.goaway_code(), None | Some(0.0)) {
            return;
        }
        if !session.destroyed {
            session.destroy_error = f64::from(code);
        }
    }
    push_h2_event(Http2PendingEvent::SessionGoaway {
        session_handle,
        code: code as f64,
        last_stream_id: last_stream as f64,
        opaque_data: opaque,
    });
}

/// A PING acknowledgement: fire the `session.ping(cb)` callback that is waiting.
pub(crate) fn complete_turnloop_ping(session_handle: i64, data: [u8; 8]) {
    let Some((sent, callback)) = get_handle_mut::<Http2SessionHandle>(session_handle)
        .and_then(|session| session.ping_sent.pop_front())
    else {
        return;
    };
    if callback == 0 {
        return;
    }
    push_h2_event(Http2PendingEvent::SessionPingCallback {
        session_handle,
        callback,
        payload: data.to_vec(),
        duration: sent.elapsed().as_secs_f64() * 1000.0,
    });
}

/// The peer sent a PING. Nothing waits for a program that does not listen.
pub(crate) fn queue_turnloop_ping(session_handle: i64, payload: [u8; 8]) {
    if !emitter::listeners_of(session_handle, "ping").is_empty() {
        push_h2_event(Http2PendingEvent::SessionPing {
            session_handle,
            payload,
        });
    }
}

/// The peer acknowledged the SETTINGS the core sent at construction.
///
/// This is not `complete_turnloop_settings`: there is no user callback behind
/// the handshake's own SETTINGS. Node still emits `'localSettings'` for it, with
/// what the session was created with, and `session.pendingSettingsAck` goes
/// false.
pub(crate) fn mark_turnloop_settings_acked(session_handle: i64) {
    if session_handle == 0 {
        return;
    }
    let settings = match get_handle_mut::<Http2SessionHandle>(session_handle) {
        Some(session) => {
            session.pending_settings_ack = false;
            session.local_settings.clone()
        }
        None => return,
    };
    push_h2_event(Http2PendingEvent::SessionSettingsEvent {
        session_handle,
        event: "localSettings",
        settings,
    });
}

/// The SETTINGS acknowledgement arrived: Node fires `session.settings(obj, cb)`'s
/// callback and emits `'localSettings'`.
pub(crate) fn complete_turnloop_settings(session_handle: i64) {
    if session_handle == 0 {
        return;
    }
    let (callback, settings, duration) = match get_handle_mut::<Http2SessionHandle>(session_handle)
    {
        Some(session) => {
            // The oldest frame in flight is the one acknowledged.
            let (duration, callback) = match session.settings_sent.pop_front() {
                Some((sent, acked, callback)) => {
                    session.local_settings = acked;
                    (sent.elapsed().as_secs_f64() * 1000.0, callback)
                }
                None => (0.0, 0),
            };
            session.pending_settings_ack = !session.settings_sent.is_empty();
            (callback, session.local_settings.clone(), duration)
        }
        None => return,
    };
    push_h2_event(if callback != 0 {
        Http2PendingEvent::SessionSettingsCallback {
            session_handle,
            callback,
            settings,
            duration,
        }
    } else {
        Http2PendingEvent::SessionSettingsEvent {
            session_handle,
            event: "localSettings",
            settings,
        }
    });
}
