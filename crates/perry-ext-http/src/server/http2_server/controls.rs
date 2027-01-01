//! Session SETTINGS / PING / GOAWAY controls.
//!
//! # Two transports, and only one of them reaches a wire
//!
//! On turnloop these encode a frame (`turnloop_h2::control`) and the peer's
//! acknowledgement is what fires the callback. Off it they are a **loopback
//! simulation**: they enumerate `Http2SessionHandle`s with
//! `iter_handle_ids_of`, pick the ones whose `session_type` is the opposite of
//! the caller's, and push a synthetic event into their queues. No frame is
//! encoded, which is why `tests/parity/node-suite/http2/` passes today — every
//! case in it is a Perry client talking to a Perry server in one process.
//!
//! Which sessions are still off turnloop is narrower than it was. The `h2`
//! CLIENT is gone entirely — `http2.connect`, TLS included, is turnloop or it
//! is an `'error'` — and every SERVER session is a turnloop connection, so
//! what routes here is a declined client for the moment before it is
//! destroyed. The simulation is not extended to turnloop
//! sessions: a real SETTINGS frame and a synthetic `'remoteSettings'` on some
//! unrelated in-process peer would fire the event twice on a loopback pair.

use super::*;

use perry_ffi::{JsValue, get_handle, get_handle_mut, iter_handle_ids_of};

use crate::server::types::TAG_UNDEFINED;

pub(crate) fn numeric_value(value: f64) -> Option<f64> {
    let v = JsValue::from_bits(value.to_bits());
    if v.is_number() {
        Some(v.to_number())
    } else {
        None
    }
}

/// Whether this session's frames reach a wire, and which connection carries
/// them.
fn turnloop_of(handle: i64) -> Option<crate::server::turnloop_h2::target::Target> {
    super::turnloop_conn_of_session(handle)
}

pub(super) fn is_nullish(value: f64) -> bool {
    let v = JsValue::from_bits(value.to_bits());
    v.is_undefined() || v.is_null()
}

pub(crate) fn queue_session_ping(handle: i64, args: &[f64]) -> f64 {
    throw_if_destroyed(handle);
    let first_callback = args
        .first()
        .copied()
        .map(|v| closure_arg(Some(v)))
        .unwrap_or(0);
    let second_callback = args
        .get(1)
        .copied()
        .map(|v| closure_arg(Some(v)))
        .unwrap_or(0);
    // Node: `ping([payload, ]callback)`. A payload is checked before the
    // callback is.
    let (callback, payload_value) = if first_callback != 0 {
        (first_callback, None)
    } else {
        (
            second_callback,
            args.first().copied().filter(|v| !is_nullish(*v)),
        )
    };
    let payload = match payload_value {
        Some(value) => {
            crate::server::http2_settings::checked_ping_payload(JsValue::from_bits(value.to_bits()))
        }
        // No payload: eight random bytes, which the acknowledgement echoes.
        None => {
            use std::hash::{BuildHasher, Hasher};
            std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish()
                .to_be_bytes()
                .to_vec()
        }
    };
    if callback == 0 {
        let received = args
            .get(if first_callback != 0 { 0 } else { 1 })
            .copied()
            .unwrap_or(f64::from_bits(TAG_UNDEFINED));
        crate::server::http2_settings::throw_ping_callback(JsValue::from_bits(received.to_bits()));
    }
    if let Some(conn) = turnloop_of(handle) {
        let mut data = [0u8; 8];
        data.copy_from_slice(&payload[..8]);
        if !crate::server::turnloop_h2::control::send_ping(conn, data) {
            return bool_value(false);
        }
        // `scan_http_server_roots` visits the callback, and
        // `complete_turnloop_ping` fires it from `Event::Ping { ack: true }`.
        if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
            session
                .ping_sent
                .push_back((std::time::Instant::now(), callback));
            // Node sends it when the session is connected.
            if session.connecting {
                return f64::from_bits(TAG_UNDEFINED);
            }
        }
        return bool_value(true);
    }
    push_h2_event(Http2PendingEvent::SessionPingCallback {
        session_handle: handle,
        callback,
        payload,
        duration: 0.0,
    });
    bool_value(true)
}

pub(crate) fn queue_session_settings(handle: i64, args: &[f64]) -> f64 {
    throw_if_destroyed(handle);
    let settings_value_arg = args
        .first()
        .copied()
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    let callback = args
        .get(1)
        .copied()
        .map(|v| closure_arg(Some(v)))
        .unwrap_or(0);
    // A frame already in flight is what this one builds on: the peer will see
    // them in order.
    let mut settings = get_handle::<Http2SessionHandle>(handle)
        .map(|session| match session.settings_sent.back() {
            Some((_, pending, _)) => pending.clone(),
            None => session.local_settings.clone(),
        })
        .unwrap_or_default();
    // The frame has only what this call names.
    settings.start_frame();
    settings.apply_value(settings_value_arg);
    if let Some(conn) = turnloop_of(handle) {
        // A real SETTINGS frame, clamped to what the core can honour; the
        // acknowledgement fires `'localSettings'` and the callback.
        let Some(effective) = crate::server::turnloop_h2::control::send_settings(conn, &settings)
        else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
            session
                .settings_sent
                .push_back((std::time::Instant::now(), effective, callback));
            session.pending_settings_ack = true;
        }
        return f64::from_bits(TAG_UNDEFINED);
    }
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
        session.local_settings = settings.clone();
        session.pending_settings_ack = true;
    }

    let caller_type = get_handle::<Http2SessionHandle>(handle)
        .map(|session| session.session_type)
        .unwrap_or(1);
    let peer_type = if caller_type == 1 { 0 } else { 1 };
    let local_server_handle = if caller_type == 1 {
        local_server_handle_for_client(handle)
    } else {
        None
    };
    let mut peer_ids = Vec::new();
    iter_handle_ids_of::<Http2SessionHandle, _>(|peer_id| {
        if get_handle::<Http2SessionHandle>(peer_id)
            .map(|session| {
                session.session_type == peer_type
                    && !session.closed
                    && !session.destroyed
                    && local_server_handle
                        .map(|server_handle| session.server_handle == server_handle)
                        .unwrap_or(true)
            })
            .unwrap_or(false)
        {
            peer_ids.push(peer_id);
        }
    });
    for peer_id in peer_ids {
        if let Some(session) = get_handle_mut::<Http2SessionHandle>(peer_id) {
            session.remote_settings = settings.clone();
            push_h2_event(Http2PendingEvent::SessionSettingsEvent {
                session_handle: peer_id,
                event: "remoteSettings",
                settings: settings.clone(),
            });
        }
    }
    push_h2_event(if callback != 0 {
        Http2PendingEvent::SessionSettingsCallback {
            session_handle: handle,
            callback,
            settings,
            duration: 0.0,
        }
    } else {
        Http2PendingEvent::SessionSettingsEvent {
            session_handle: handle,
            event: "localSettings",
            settings,
        }
    });
    f64::from_bits(TAG_UNDEFINED)
}

fn throw_if_destroyed(handle: i64) {
    if get_handle::<Http2SessionHandle>(handle).is_none_or(|session| session.destroyed) {
        perry_ffi::throw_with_code(
            "The session has been destroyed",
            "ERR_HTTP2_INVALID_SESSION",
            perry_ffi::ErrorKind::Error,
        );
    }
}

/// `session.setLocalWindowSize(windowSize)`. Before the session is connected it
/// has no window, and Node throws what the read of a missing object throws.
pub(super) fn set_local_window_size(handle: i64, args: &[f64]) {
    use crate::server::turnloop_h2::{conn, window};
    unsafe extern "C-unwind" {
        fn js_throw_type_error_property_access(null: u32, name: *const u8, len: usize) -> !;
    }
    throw_if_destroyed(handle);
    let size = args.first().copied();
    let size = size.unwrap_or(f64::from_bits(TAG_UNDEFINED));
    let size = super::server_stream::integer("windowSize", size, i32::MAX as u32);
    let Some(target) = turnloop_of(handle) else {
        return;
    };
    let is_connected = conn::with_owned(target, |conn| {
        let is_connected = conn::transport_ready(conn);
        if is_connected {
            window::resize(conn, size);
        }
        is_connected
    });
    if is_connected == Some(false) {
        let name = b"setLocalWindowSize";
        // SAFETY: the name is static, and no borrow is held.
        unsafe { js_throw_type_error_property_access(0, name.as_ptr(), name.len()) };
    }
}

pub(crate) fn queue_session_goaway(handle: i64, args: &[f64]) -> f64 {
    throw_if_destroyed(handle);
    let given = |at: usize| {
        args.get(at)
            .copied()
            .filter(|v| v.to_bits() != TAG_UNDEFINED)
    };
    let opaque_data = given(2).map(|data| {
        let data = JsValue::from_bits(data.to_bits());
        crate::server::http2_settings::checked_buffer("opaqueData", data)
    });
    let opaque_data = opaque_data.unwrap_or_default();
    let number = |at, name| {
        given(at).map_or(0.0, |value| {
            numeric_value(value).unwrap_or_else(|| {
                super::server_stream::throw_invalid_type(name, "of type number", value)
            })
        })
    };
    let code = number(0, "code");
    let last_stream_id = number(1, "lastStreamID");
    if let Some(conn) = turnloop_of(handle) {
        crate::server::turnloop_h2::control::send_goaway(
            conn,
            code as u32,
            last_stream_id as u32,
            &opaque_data,
        );
        return f64::from_bits(TAG_UNDEFINED);
    }
    let caller_type = get_handle::<Http2SessionHandle>(handle)
        .map(|session| session.session_type)
        .unwrap_or(1);
    let peer_type = if caller_type == 1 { 0 } else { 1 };
    let local_server_handle = if caller_type == 1 {
        local_server_handle_for_client(handle)
    } else {
        None
    };
    let mut peer_ids = Vec::new();
    iter_handle_ids_of::<Http2SessionHandle, _>(|peer_id| {
        if get_handle::<Http2SessionHandle>(peer_id)
            .map(|session| {
                session.session_type == peer_type
                    && !session.closed
                    && !session.destroyed
                    && local_server_handle
                        .map(|server_handle| session.server_handle == server_handle)
                        .unwrap_or(true)
            })
            .unwrap_or(false)
        {
            peer_ids.push(peer_id);
        }
    });
    for peer_id in peer_ids {
        push_h2_event(Http2PendingEvent::SessionGoaway {
            session_handle: peer_id,
            code,
            last_stream_id,
            opaque_data: opaque_data.clone(),
        });
    }
    f64::from_bits(TAG_UNDEFINED)
}
