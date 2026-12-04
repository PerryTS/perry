//! The session event-pump: the main-thread dispatch of inbound HTTP/2
//! requests and the drain that fires queued events to JS listeners.

use super::*;

use perry_ffi::{alloc_buffer, get_handle, get_handle_mut, JsClosure, RawClosureHeader};

use crate::server::request::handle_to_pointer_f64;
use crate::server::response::ResponseShape;
use crate::server::server::{finalize_or_park_request, HttpPendingRequest};
use crate::server::types::{js_promise_run_microtasks, TAG_UNDEFINED};

/// Non-blocking try_recv for HTTP/2 pending requests. Called by
/// `js_node_http_server_process_pending` in `server.rs` each tick.
pub(crate) fn try_recv_pending_h2_nonblocking(server_handle: i64) -> Option<HttpPendingRequest> {
    // The turnloop transport queues on this thread; there is no channel and no
    // thread hop, and the dispatch happens on the pump's tick.
    if let Some(pending) = crate::server::turnloop_h2::take_pending(server_handle) {
        return Some(pending);
    }
    // A connection this server accepted, negotiated `http/1.1` on, and handed to
    // the HTTP/1.1 state machine (`allowHTTP1`) queues into P5's own queue —
    // keyed by THIS handle, which is an `Http2SecureServer`. `js_node_http_server_
    // process_pending` drains that queue only for `HttpServer` handles, so
    // without this an ALPN `http/1.1` request is decoded, queued, and never
    // dispatched: `curl --http1.1` against `createSecureServer({ allowHTTP1:
    // true })` hangs forever. Measured.
    crate::server::turnloop_serve::take_pending(server_handle)
}

/// Dispatch one HTTP/2 pending request. Per the issue #604
/// architectural change, we no longer block on the handler-returned
/// Promise.
pub(crate) fn process_pending_h2(mut pending: HttpPendingRequest) {
    // The request and response are rooted for the dispatch: every callback
    // below can run a moving collection. The fresh words go back before
    // parking.
    let exchange_roots = perry_ffi::TransientRootScope::enter();
    let req_root = exchange_roots.root_nanbox(pending.request);
    let res_root = exchange_roots.root_nanbox(pending.response);
    // #6710 — clear a possibly-recycled handle id's per-handle JS side tables
    // before the handler observes req/res (see process_pending in server.rs).
    // The HTTP/2 stream handle is recycled from the same pool, so clear it too
    // (no-op when `h2_stream_handle == 0`).
    unsafe {
        crate::server::types::js_handle_clear_side_tables(pending.request_handle());
        if crate::server::response::is_legacy_response_handle(pending.response_handle()) {
            crate::server::types::js_handle_clear_side_tables(pending.response_handle());
        }
        crate::server::types::js_handle_clear_side_tables(pending.h2_stream_handle);
    }
    // #4903 — Node invokes `'request'` listeners (and the `createServer`
    // handler, which is one) with `this` bound to the server.
    let server_this = handle_to_pointer_f64(pending.server_handle);
    let (request_listeners, handler) =
        match get_handle_mut::<Http2SecureServer>(pending.server_handle) {
            Some(server) => (
                crate::server::server::take_server_event_listeners(&mut server.base, "request"),
                server.handler,
            ),
            None => (Vec::new(), 0),
        };
    let scope = perry_ffi::TransientRootScope::enter();
    let request_listeners = scope.root_addrs(&request_listeners);
    let handler = scope.root_addr(handler);
    if handler.get() != 0 {
        unsafe {
            let raw = handler.get() as *const RawClosureHeader;
            let closure = JsClosure::from_raw(raw);
            if !closure.is_null() {
                let _ = closure.call2(
                    perry_ffi::JsThis::from_f64(server_this),
                    req_root.get(),
                    res_root.get(),
                );
            }
            if request_listeners.is_empty() {
                crate::server::server::deliver_heap_body(req_root.get());
            }
            js_promise_run_microtasks();
        }
    }
    let last_listener = request_listeners.len();
    for (index, cb) in request_listeners.iter().enumerate() {
        let callback = cb.get();
        if callback == 0 {
            continue;
        }
        unsafe {
            let raw = callback as *const RawClosureHeader;
            let closure = JsClosure::from_raw(raw);
            if !closure.is_null() {
                let _ = closure.call2(
                    perry_ffi::JsThis::from_f64(server_this),
                    req_root.get(),
                    res_root.get(),
                );
            }
            if index + 1 == last_listener {
                crate::server::server::deliver_heap_body(req_root.get());
            }
            js_promise_run_microtasks();
        }
    }
    // An HTTP/1.1 (`allowHTTP1`) request's body reaches its stream after the
    // `'request'` listeners run, as on the HTTP path (`server::process_pending`).
    crate::server::server::deliver_heap_body(req_root.get());
    if pending.h2_stream_handle != 0 {
        let stream_f64 = handle_to_pointer_f64(pending.h2_stream_handle);
        let headers_f64 = pairs_to_js_object(&pending.h2_stream_headers);
        let stream_listeners = get_handle_mut::<Http2SecureServer>(pending.server_handle)
            .map(|server| {
                crate::server::server::take_server_event_listeners(&mut server.base, "stream")
            })
            .unwrap_or_default();
        let stream_listeners = scope.root_addrs(&stream_listeners);
        let headers_f64 = scope.root_nanbox(headers_f64);
        for cb in &stream_listeners {
            let callback = cb.get();
            if callback == 0 {
                continue;
            }
            unsafe {
                let raw = callback as *const RawClosureHeader;
                let closure = JsClosure::from_raw(raw);
                if !closure.is_null() {
                    let _ =
                        closure.call2(perry_ffi::JsThis::UNDEFINED, stream_f64, headers_f64.get());
                }
                js_promise_run_microtasks();
            }
        }
        synthesize_default_h2_stream_response(pending.h2_stream_handle);
    }
    if pending.skip_default_response {
        perry_ffi::drop_handle(pending.request_handle());
        crate::server::server::retire_response(pending.response_handle(), None);
    } else {
        // A compat handler may resume after `drain`, a timer, or an await.
        // Keep its handles alive and let the shared pump deliver drain events.
        pending.response = res_root.get();
        pending.request = req_root.get();
        finalize_or_park_request(&pending);
    }
}

fn synthesize_default_h2_stream_response(stream_handle: i64) {
    let turnloop = super::turnloop_target_of_stream(stream_handle);
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(stream_handle) {
        // "Has this stream already been answered?" A stream with no
        // connection behind it has nothing to answer on.
        let Some((conn, h2_id)) = turnloop else {
            return;
        };
        if stream.turnloop_responded {
            return;
        }
        stream.headers_sent = true;
        stream.closed = true;
        stream.destroyed = true;
        let mut headers = stream.response_headers.clone();
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        {
            headers.push(("Content-Length".to_string(), "0".to_string()));
        }
        let shape = ResponseShape {
            status: stream.response_status,
            status_message: None,
            headers,
            trailers: Vec::new(),
            body: Vec::new(),
            auto_content_length: false,
        };
        stream.turnloop_responded = true;
        crate::server::turnloop_h2::h2_send_response(conn, h2_id, shape);
    }
}

/// A session's `'close'`, from its transport's close: a server session's
/// socket `'close'`, a client session's `NET_CLOSED`, both in the
/// close-callbacks phase.
pub(crate) fn emit_session_close(session_handle: i64) {
    if session_handle == 0 {
        return;
    }
    // The events it queued before the transport closed (its errors, its
    // streams' ends) precede its `'close'`.
    process_session_h2_events(session_handle);
    emit_close_listeners(session_handle);
}

pub(super) fn emit_close_listeners(session_handle: i64) {
    let listeners = match get_handle_mut::<Http2SessionHandle>(session_handle) {
        Some(session) if !session.close_emitted => {
            session.close_emitted = true;
            session.mark_destroyed();
            session.take_close_listeners()
        }
        _ => return,
    };
    let scope = perry_ffi::TransientRootScope::enter();
    for listener in scope.root_addrs(&listeners) {
        call0(listener.get());
    }
}

pub(crate) fn has_pending_h2_events() -> bool {
    H2_PENDING_EVENTS
        .lock()
        .map(|q| !q.is_empty())
        .unwrap_or(false)
}

pub(crate) fn has_active_h2_clients() -> bool {
    if has_pending_h2_events() || crate::server::turnloop_h2::has_pending() {
        return true;
    }
    crate::server::server::activity::has_active_servers()
}

pub(crate) fn process_pending_h2_events() -> i32 {
    // Drain into the SCANNED thread-local (super::H2_DRAINED_EVENTS), not a
    // bare local: every event dispatched below can run arbitrary JS and
    // collect, and the callbacks of the not-yet-dispatched events must stay
    // visible to scan_h2_pending_event_roots until their turn.
    let count = {
        let drained: Vec<Http2PendingEvent> = match H2_PENDING_EVENTS.lock() {
            Ok(mut q) => q.drain(..).collect(),
            Err(_) => return 0,
        };
        let n = drained.len() as i32;
        super::H2_DRAINED_EVENTS.with(|d| d.borrow_mut().extend(drained));
        n
    };
    while let Some(event) = super::H2_DRAINED_EVENTS.with(|d| d.borrow_mut().pop_front()) {
        dispatch_h2_event(event);
    }
    count
}

/// Dispatch the events queued for `session_handle`, ahead of every other
/// session's, which keep their place in the queue.
fn process_session_h2_events(session_handle: i64) {
    let events: Vec<Http2PendingEvent> = match H2_PENDING_EVENTS.lock() {
        Ok(mut q) => q
            .extract_if(.., |event| event_session(event) == Some(session_handle))
            .collect(),
        Err(_) => return,
    };
    let count = events.len();
    // In the scanned queue's front for the same reason as above.
    super::H2_DRAINED_EVENTS.with(|d| {
        let mut d = d.borrow_mut();
        for event in events.into_iter().rev() {
            d.push_front(event);
        }
    });
    for _ in 0..count {
        let Some(event) = super::H2_DRAINED_EVENTS.with(|d| d.borrow_mut().pop_front()) else {
            break;
        };
        dispatch_h2_event(event);
    }
}

/// The session an event belongs to.
fn event_session(event: &Http2PendingEvent) -> Option<i64> {
    let stream_session =
        |stream: i64| get_handle::<Http2StreamHandle>(stream).map(|s| s.session_handle);
    match event {
        Http2PendingEvent::Session { session_handle, .. }
        | Http2PendingEvent::ClientConnect { session_handle }
        | Http2PendingEvent::ClientClose { session_handle }
        | Http2PendingEvent::SessionSettingsEvent { session_handle, .. }
        | Http2PendingEvent::SessionSettingsCallback { session_handle, .. }
        | Http2PendingEvent::SessionPingCallback { session_handle, .. }
        | Http2PendingEvent::SessionGoaway { session_handle, .. }
        | Http2PendingEvent::SessionSocketError { session_handle, .. } => Some(*session_handle),
        // A stream's error or its session's.
        Http2PendingEvent::ClientError { handle, .. } => stream_session(*handle).or(Some(*handle)),
        Http2PendingEvent::ClientResponse { stream_handle, .. }
        | Http2PendingEvent::ClientData { stream_handle, .. }
        | Http2PendingEvent::ClientEnd { stream_handle }
        | Http2PendingEvent::ClientStreamClose { stream_handle } => stream_session(*stream_handle),
    }
}

fn dispatch_h2_event(event: Http2PendingEvent) {
    match event {
        Http2PendingEvent::Session {
            server_handle,
            session_handle,
        } => {
            if !local_server_session_event_ready(session_handle) {
                push_h2_event(Http2PendingEvent::Session {
                    server_handle,
                    session_handle,
                });
                return;
            }
            let listeners = get_handle_mut::<Http2SecureServer>(server_handle)
                .map(|server| {
                    crate::server::server::take_server_event_listeners(&mut server.base, "session")
                })
                .unwrap_or_default();
            let scope = perry_ffi::TransientRootScope::enter();
            let listeners = scope.root_addrs(&listeners);
            let arg = handle_to_pointer_f64(session_handle);
            if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
                session.session_event_emitted = true;
            }
            for cb in listeners {
                call1(cb.get(), arg);
                unsafe {
                    js_promise_run_microtasks();
                }
            }
        }
        Http2PendingEvent::ClientConnect { session_handle } => {
            // A session that closed first never connects.
            if get_handle::<Http2SessionHandle>(session_handle)
                .is_some_and(|session| session.close_emitted || session.destroyed)
            {
                return;
            }
            if !local_client_connect_ready(session_handle) {
                push_h2_event(Http2PendingEvent::ClientConnect { session_handle });
                return;
            }
            let listeners = get_handle::<Http2SessionHandle>(session_handle)
                .and_then(|s| s.listeners.get("connect").cloned())
                .unwrap_or_default();
            for cb in listeners {
                call0(cb);
                unsafe {
                    js_promise_run_microtasks();
                }
            }
            if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
                session.connect_event_emitted = true;
            }
        }
        Http2PendingEvent::ClientResponse {
            stream_handle,
            headers,
        } => {
            let listeners = get_handle::<Http2StreamHandle>(stream_handle)
                .and_then(|s| s.listeners.get("response").cloned())
                .unwrap_or_default();
            let arg = map_to_js_object(&headers);
            for cb in listeners {
                call1(cb, arg);
                unsafe {
                    js_promise_run_microtasks();
                }
            }
        }
        Http2PendingEvent::ClientData {
            stream_handle,
            body,
        } => {
            let (listeners, encoding) = get_handle::<Http2StreamHandle>(stream_handle)
                .map(|s| {
                    (
                        s.listeners.get("data").cloned().unwrap_or_default(),
                        s.encoding.clone(),
                    )
                })
                .unwrap_or_default();
            if !listeners.is_empty() && !body.is_empty() {
                let arg = match encoding.as_deref() {
                    Some(_) => string_value(&String::from_utf8_lossy(&body)),
                    None => {
                        let buf = alloc_buffer(&body);
                        if buf.is_null() {
                            f64::from_bits(TAG_UNDEFINED)
                        } else {
                            f64::from_bits(
                                perry_ffi::JsValue::from_object_ptr(buf as usize as *mut u8).bits(),
                            )
                        }
                    }
                };
                if arg.to_bits() != TAG_UNDEFINED {
                    for cb in listeners {
                        call1(cb, arg);
                        unsafe {
                            js_promise_run_microtasks();
                        }
                    }
                }
            }
        }
        Http2PendingEvent::ClientEnd { stream_handle } => {
            let listeners = get_handle::<Http2StreamHandle>(stream_handle)
                .and_then(|s| s.listeners.get("end").cloned())
                .unwrap_or_default();
            for cb in listeners {
                call0(cb);
                unsafe {
                    js_promise_run_microtasks();
                }
            }
        }
        Http2PendingEvent::ClientStreamClose { stream_handle } => {
            let listeners = get_handle::<Http2StreamHandle>(stream_handle)
                .and_then(|s| s.listeners.get("close").cloned())
                .unwrap_or_default();
            let scope = perry_ffi::TransientRootScope::enter();
            for cb in scope.root_addrs(&listeners) {
                call0(cb.get());
                unsafe {
                    js_promise_run_microtasks();
                }
            }
        }
        Http2PendingEvent::ClientClose { session_handle } => {
            emit_close_listeners(session_handle);
            unsafe {
                js_promise_run_microtasks();
            }
        }
        Http2PendingEvent::SessionSettingsEvent {
            session_handle,
            event,
            settings,
        } => {
            let listeners = get_handle::<Http2SessionHandle>(session_handle)
                .and_then(|s| s.listeners.get(event).cloned())
                .unwrap_or_default();
            let arg = settings_value(&settings);
            for cb in listeners {
                call1(cb, arg);
                unsafe {
                    js_promise_run_microtasks();
                }
            }
        }
        Http2PendingEvent::SessionSettingsCallback {
            session_handle,
            callback,
            settings,
            duration,
        } => {
            // `settings_value` allocates the JS settings object and can
            // collect; keep the callback in the scanned stack across it.
            super::H2_ACTIVE_CALLBACKS.with(|a| a.borrow_mut().push(callback));
            let err = null_value();
            let settings_arg = settings_value(&settings);
            let callback = super::H2_ACTIVE_CALLBACKS.with(|a| a.borrow_mut().pop().unwrap_or(0));
            call3(callback, err, settings_arg, duration);
            if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
                session.pending_callbacks.retain(|cb| *cb != callback);
                session.pending_settings_ack = false;
            }
            unsafe {
                js_promise_run_microtasks();
            }
        }
        Http2PendingEvent::SessionPingCallback {
            session_handle,
            callback,
            payload,
            duration,
        } => {
            // `buffer_value_from_bytes` allocates; same custody dance as
            // the settings callback above.
            super::H2_ACTIVE_CALLBACKS.with(|a| a.borrow_mut().push(callback));
            let err = null_value();
            let payload_arg = buffer_value_from_bytes(&payload);
            let callback = super::H2_ACTIVE_CALLBACKS.with(|a| a.borrow_mut().pop().unwrap_or(0));
            call3(callback, err, duration, payload_arg);
            if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
                session.pending_callbacks.retain(|cb| *cb != callback);
            }
            unsafe {
                js_promise_run_microtasks();
            }
        }
        Http2PendingEvent::SessionGoaway {
            session_handle,
            code,
            last_stream_id,
            opaque_data,
        } => {
            let listeners = get_handle::<Http2SessionHandle>(session_handle)
                .and_then(|s| s.listeners.get("goaway").cloned())
                .unwrap_or_default();
            let opaque = buffer_value_from_bytes(&opaque_data);
            for cb in listeners {
                call3(cb, code, last_stream_id, opaque);
                unsafe {
                    js_promise_run_microtasks();
                }
            }
            // Node closes the session after a NO_ERROR GOAWAY's listeners ran.
            if code == 0.0 {
                super::mark_turnloop_session_ended(session_handle);
            }
        }
        Http2PendingEvent::ClientError {
            handle,
            message,
            code,
        } => {
            let listeners = get_handle::<Http2SessionHandle>(handle)
                .and_then(|s| s.listeners.get("error").cloned())
                .or_else(|| {
                    get_handle::<Http2StreamHandle>(handle)
                        .and_then(|s| s.listeners.get("error").cloned())
                })
                .unwrap_or_default();
            let scope = perry_ffi::TransientRootScope::enter();
            let listeners = scope.root_addrs(&listeners);
            let arg = scope.root_nanbox(match code {
                Some(code) => f64::from_bits(
                    perry_ffi::error_value_with_code(&message, &code, perry_ffi::ErrorKind::Error)
                        .bits(),
                ),
                None => string_value(&message),
            });
            for cb in listeners {
                call1(cb.get(), arg.get());
                unsafe {
                    js_promise_run_microtasks();
                }
            }
        }
        Http2PendingEvent::SessionSocketError {
            session_handle,
            syscall,
            code,
            target,
        } => {
            let listeners = get_handle::<Http2SessionHandle>(session_handle)
                .and_then(|s| s.listeners.get("error").cloned())
                .unwrap_or_default();
            let scope = perry_ffi::TransientRootScope::enter();
            let listeners = scope.root_addrs(&listeners);
            let arg = scope.root_nanbox(perry_ext_net::socket_error_value(
                &syscall,
                &code,
                target.as_ref(),
            ));
            for cb in listeners {
                call1(cb.get(), arg.get());
                unsafe {
                    js_promise_run_microtasks();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn test_session(
        server_handle: i64,
        session_type: i32,
        connection_port: u16,
        connect_event_emitted: bool,
    ) -> Http2SessionHandle {
        Http2SessionHandle {
            activity_count: crate::server::server::activity::new_session_count(session_type == 1),
            socket_value: f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
            socket_incarnation: None,
            owner_agent: perry_ffi::agent_post::current_agent(),
            server_handle,
            connection_port,
            session_event_emitted: false,
            connect_event_emitted,
            session_type,
            connected: true,
            encrypted: false,
            alpn_protocol: "h2c".to_string(),
            connecting: false,
            closed: false,
            destroyed: false,
            pending_settings_ack: false,
            authority: String::new(),
            local_settings: Http2SettingsState::default(),
            remote_settings: Http2SettingsState::default(),
            local_window_size: 65_535,
            listeners: HashMap::new(),
            close_callbacks: Vec::new(),
            close_emitted: false,
            pending_callbacks: Vec::new(),
            ping_sent: Default::default(),
            settings_sent: Default::default(),
            timeout_callback: 0,
            turnloop_conn: 0,
        }
    }

    #[test]
    fn loopback_session_waits_only_for_its_paired_client() {
        let server_handle = i64::MAX - 6786;
        let client_a = register_handle(test_session(server_handle, 1, 41_001, true));
        let client_b = register_handle(test_session(server_handle, 1, 41_002, false));
        let server_a = register_handle(test_session(server_handle, 0, 41_001, false));
        let server_b = register_handle(test_session(server_handle, 0, 41_002, false));

        assert!(
            local_server_session_event_ready(server_a),
            "client B must not delay client A's paired server session"
        );
        assert!(
            !local_server_session_event_ready(server_b),
            "a server session must wait for its own client connect callback"
        );

        get_handle_mut::<Http2SessionHandle>(client_b)
            .unwrap()
            .connect_event_emitted = true;
        assert!(local_server_session_event_ready(server_b));

        // Keep the handles visibly used so future cleanup instrumentation
        // cannot optimize this into a single-pair test.
        assert_ne!(client_a, client_b);
    }
}
