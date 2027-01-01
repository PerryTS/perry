//! The session event-pump: the main-thread dispatch of inbound HTTP/2
//! requests and the drain that fires queued events to JS listeners.

use super::*;

use std::collections::VecDeque;

use perry_ffi::{get_handle, get_handle_mut};

use crate::server::http_server::{
    Expect, HttpPendingRequest, finalize_or_park_request, finalize_request_handles,
};
use crate::server::request::{IncomingMessage, handle_to_pointer_f64};
use crate::server::turnloop_h2::target::Target;
use crate::server::turnloop_serve as serve;
use crate::server::types::js_promise_run_microtasks_await_loop;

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

/// Dispatch one HTTP/2 pending request, without blocking on the
/// handler-returned Promise (#604).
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
    // The pair of an HTTP/1.1 request are heap objects, which a callback can
    // move: `pending` names them only until the first one. HTTP/2 has ids.
    let is_h2 = !crate::server::request_payload::is_request(pending.request_handle());
    let connection = crate::server::http_server::connection_of(req_root.get());
    if let Some(id) = &connection {
        let route = crate::server::response::response_state(pending.response_handle())
            .and_then(|state| state.turnloop);
        if route.is_some_and(|(_, seq)| serve::discard_after_throw(id, seq)) {
            return;
        }
    }
    if is_h2
        && let Some((target, id)) = h2_target(pending.response_handle())
        && crate::server::turnloop_h2::stream::refuse_overfull(target, id)
    {
        finalize_request_handles(req_root.get(), res_root.get(), false);
        return;
    }
    let dropped = connection.as_ref().is_some_and(serve::past_limit);
    let event = match pending.expect {
        _ if dropped => "dropRequest",
        Expect::Other => "checkExpectation",
        _ => "request",
    };
    let mut request_listeners = Vec::new();
    if let Some(server) = get_handle_mut::<Http2SecureServer>(pending.server_handle) {
        // The `createServer` handler is the first `'request'` listener.
        if server.handler != 0 && event == "request" {
            request_listeners.push(server.handler);
        }
        request_listeners.extend(crate::server::http_server::take_server_event_listeners(
            &mut server.base,
            event,
        ));
    }
    // A `once` listener has left its list: the exchange holds it.
    let request_listeners = exchange_roots.root_addrs(&request_listeners);
    // An HTTP/2 answer given before the body arrived ends after it.
    if is_h2 {
        crate::server::response_end::hold_tail(pending.response_handle());
        if let Some(im) = get_handle_mut::<IncomingMessage>(pending.request_handle()) {
            im.h2_response = pending.response_handle();
        }
    }
    let attached = |response: i64| {
        crate::server::response::response_state(response).map_or(0, |state| state.h2_stream)
    };
    let announces = pending.h2_stream_handle != 0;
    // The rest of the body comes as events of the stream, which then exists
    // before the program can ask for it.
    let body_open = get_handle::<IncomingMessage>(pending.request_handle())
        .is_some_and(|im| is_h2 && im.body_open);
    if body_open {
        if pending.h2_stream_handle == 0 || !request_listeners.is_empty() {
            super::server_stream::of_compat(pending.response_handle());
            pending.h2_stream_handle = attached(pending.response_handle());
        }
        if let Some((target, id)) = turnloop_target_of_stream(pending.h2_stream_handle) {
            crate::server::turnloop_h2::stream::hand_out(target, id);
        }
    }
    // Node emits `'request'` from the compat layer's own `'stream'` listener,
    // so a throw out of it also skips the server's other `'stream'` listeners.
    let request_listeners: Vec<i64> = request_listeners.iter().map(|it| it.get()).collect();
    let mut thrown = emit_catching(server_this, &request_listeners, || {
        let socket = connection.as_ref().filter(|_| dropped);
        let second = socket.map_or_else(|| res_root.get(), |socket| socket.value());
        [req_root.get(), second]
    });
    let refusal = match event {
        "dropRequest" => Some(503.0),
        "checkExpectation" if request_listeners.is_empty() => Some(417.0),
        _ => None,
    };
    if let Some(status) = refusal.filter(|_| thrown.is_none()) {
        // SAFETY: the rooted response is a live object. The program can have
        // replaced its methods.
        let refused = unsafe {
            crate::server::bun_server::call_catching(|| {
                perry_ffi::runtime_call(res_root.get(), b"writeHead", &[status]);
                perry_ffi::runtime_call(res_root.get(), b"end", &[])
            })
        };
        thrown = refused.thrown;
    }
    if let Some(error) = thrown {
        let error = exchange_roots.root_nanbox(error);
        // An HTTP/1.1 (`allowHTTP1`) connection's parser stops before the
        // program hears of the throw, as in `server::dispatch_exchange`.
        if let Some(id) = &connection {
            serve::callback_threw(id, serve::HEAD_THREW);
        }
        perry_ext_net::native_transport::uncaught(error.get());
    } else {
        // An HTTP/1.1 request's body reaches its stream after the `'request'`
        // callbacks run, as on the HTTP path (`server::process_pending`).
        crate::server::http_server::deliver_heap_body(req_root.get(), connection.as_ref());
        let of_session = own_stream_listeners(pending.response_handle());
        let of_session = exchange_roots.root_addrs(&of_session);
        if !of_session.is_empty() && pending.h2_stream_handle == 0 {
            super::server_stream::of_compat(pending.response_handle());
            pending.h2_stream_handle = attached(pending.response_handle());
        }
        if announces || !of_session.is_empty() {
            let block = &pending.h2_stream_headers;
            let headers = exchange_roots.root_nanbox(headers::headers_object(block));
            let raw = exchange_roots.root_nanbox(headers::raw_headers(block));
            let stream_listeners = get_handle_mut::<Http2SecureServer>(pending.server_handle)
                .filter(|_| announces)
                .map(|server| {
                    crate::server::http_server::take_server_event_listeners(
                        &mut server.base,
                        "stream",
                    )
                })
                .unwrap_or_default();
            let stream_listeners = exchange_roots.root_addrs(&stream_listeners);
            // Unless the listener asked for the stream already.
            if attached(pending.response_handle()) == 0 {
                super::server_stream::attach_exchange(
                    pending.h2_stream_handle,
                    pending.request_handle(),
                    pending.response_handle(),
                    !request_listeners.is_empty(),
                );
            }
            let ended = get_handle::<IncomingMessage>(pending.request_handle())
                .is_some_and(|im| im.bodyless);
            // END_HEADERS, and END_STREAM.
            let flags = f64::from(4 | u32::from(ended));
            let stream = handle_to_pointer_f64(pending.h2_stream_handle);
            let stream_listeners: Vec<i64> = stream_listeners.iter().map(|it| it.get()).collect();
            emit(server_this, &stream_listeners, || {
                [stream, headers.get(), flags, raw.get()]
            });
            let of_session: Vec<i64> = of_session.iter().map(|it| it.get()).collect();
            let session = get_handle::<Http2StreamHandle>(pending.h2_stream_handle)
                .map_or(0, |stream| stream.session_handle);
            emit(handle_to_pointer_f64(session), &of_session, || {
                [stream, headers.get(), flags, raw.get()]
            });
        }
    }
    if is_h2 {
        // `req.stream` of a server without a `'stream'` listener.
        pending.h2_stream_handle = attached(pending.response_handle());
        // In Node the body and its end are the next two events of the same
        // read: each comes after the ticks and microtasks of the one before,
        // and ahead of timers and immediates.
        let next_event = |deliver: fn(i64)| {
            unsafe { js_promise_run_microtasks_await_loop() };
            // The compat request of a stream gets its body from the stream.
            let own = super::server_stream::own_request(pending.h2_stream_handle);
            deliver(own.unwrap_or(pending.request_handle()));
        };
        next_event(crate::server::request::arrive_body);
        if !body_open {
            let request = get_handle_mut::<IncomingMessage>(pending.request_handle());
            let trailers = request.map(|im| std::mem::take(&mut im.raw_trailers));
            if let Some(trailers) = trailers.filter(|trailers| !trailers.is_empty()) {
                let own = super::server_stream::own_request(pending.h2_stream_handle);
                crate::server::request::set_trailers(
                    own.unwrap_or(pending.request_handle()),
                    &trailers,
                );
                let flags = crate::server::turnloop_h2::stream::TRAILER_FLAGS;
                client_stream::on_headers(pending.h2_stream_handle, "trailers", &trailers, flags);
            }
            next_event(crate::server::request::arrive_end);
        }
        unsafe { js_promise_run_microtasks_await_loop() };
        crate::server::response_end::run_held_tail(pending.response_handle());
        super::server_stream::settle(pending.h2_stream_handle);
    }
    unsafe { js_promise_run_microtasks_await_loop() };
    // A listener may resume after `drain`, a timer, or an await. Keep the
    // handles alive and let the shared pump deliver drain events.
    pending.response = res_root.get();
    pending.request = req_root.get();
    finalize_or_park_request(&pending);
}

/// The HTTP/2 stream that `response` answers.
fn h2_target(response: i64) -> Option<(Target, u32)> {
    use crate::server::turnloop_route::ResponseConnection::H2Session;
    match crate::server::response::response_state(response)?.turnloop? {
        (H2Session(session), id) => Some((Target::Session(session), id as u32)),
        _ => None,
    }
}

/// The `'stream'` listeners of the session that `response` answers on, which
/// hear of a request after those of its server.
fn own_stream_listeners(response: i64) -> Vec<i64> {
    use crate::server::turnloop_route::ResponseConnection::H2Session;
    let route = crate::server::response::response_state(response).and_then(|it| it.turnloop);
    let Some((H2Session(session), _)) = route else {
        return Vec::new();
    };
    let listens = get_handle::<Http2SessionHandle>(session)
        .is_some_and(|session| session.listeners.contains_key("stream"));
    if !listens {
        return Vec::new();
    }
    super::emitter::listeners_of(session, "stream")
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
    // A stream whose body was left unread is still open.
    super::session::destroy_streams(session_handle, None, None, true);
    emit_close_listeners(session_handle);
}

pub(super) fn emit_close_listeners(session_handle: i64) {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let error = match get_handle_mut::<Http2SessionHandle>(session_handle) {
        Some(session) if !session.close_emitted => {
            session.close_emitted = true;
            session.mark_destroyed();
            let said_goodbye = session.goaway_code() == Some(0.0);
            let error = std::mem::replace(&mut session.destroy_error, undefined);
            if said_goodbye { undefined } else { error }
        }
        _ => return,
    };
    let uncaught = error.to_bits() != TAG_UNDEFINED && emit_destroy_error(session_handle, error);
    // Read after `'error'`, whose listener can add one.
    let listeners = super::emitter::listeners_of(session_handle, "close");
    if !uncaught {
        emit(handle_to_pointer_f64(session_handle), &listeners, || []);
    }
    parked::park(session_handle);
}

/// Emit the error a session was destroyed with, and return whether it was an
/// uncaught exception. The server of a session hears of it too, and that
/// counts as a listener.
fn emit_destroy_error(session_handle: i64, error: f64) -> bool {
    let scope = perry_ffi::TransientRootScope::enter();
    let error = scope.root_nanbox(error);
    let session = handle_to_pointer_f64(session_handle);
    let Some(record) = get_handle::<Http2SessionHandle>(session_handle) else {
        return false;
    };
    let server = (record.session_type == 0).then_some(record.server_handle);
    let server_record = server.and_then(get_handle_mut::<Http2SecureServer>);
    let of_server = server_record.map(|server| {
        crate::server::http_server::take_server_event_listeners(&mut server.base, "sessionError")
    });
    let of_server = of_server.unwrap_or_default();
    let mut thrown = emit_catching(
        handle_to_pointer_f64(server.unwrap_or(0)),
        &of_server,
        || [error.get(), session],
    );
    if thrown.is_none() {
        let listeners = get_handle::<Http2SessionHandle>(session_handle)
            .and_then(|session| session.listeners.get("error").cloned())
            .unwrap_or_default();
        thrown = match listeners.is_empty() {
            true => server.is_none().then(|| error.get()),
            false => emit_catching(session, &listeners, || [error.get()]),
        };
    }
    if let Some(error) = thrown {
        perry_ext_net::native_transport::uncaught(error);
    }
    thrown.is_some()
}

pub(crate) fn has_pending_h2_events() -> bool {
    let agent = perry_ffi::agent_post::current_agent();
    H2_PENDING_EVENTS
        .lock()
        .map(|q| q.iter().any(|(owner, _)| *owner == agent))
        .unwrap_or(false)
}

pub(crate) fn has_active_h2_clients() -> bool {
    if has_pending_h2_events() || crate::server::turnloop_h2::has_pending() {
        return true;
    }
    crate::server::http_server::activity::has_active_servers()
}

/// Take this agent's events that `select` picks out of the shared queue.
fn own_events(
    pending: &mut Vec<(u64, Http2PendingEvent)>,
    mut select: impl FnMut(&Http2PendingEvent) -> bool,
) -> impl Iterator<Item = Http2PendingEvent> {
    let agent = perry_ffi::agent_post::current_agent();
    pending
        .extract_if(.., move |(owner, event)| *owner == agent && select(event))
        .map(|(_, event)| event)
}

pub(crate) fn process_pending_h2_events() -> i32 {
    // Drain into the SCANNED thread-local (super::H2_DRAINED_EVENTS), not a
    // bare local: every event dispatched below can run arbitrary JS and
    // collect, and the callbacks of the not-yet-dispatched events must stay
    // visible to scan_h2_pending_event_roots until their turn.
    let count = {
        let drained: Vec<Http2PendingEvent> = match H2_PENDING_EVENTS.lock() {
            Ok(mut q) => own_events(&mut q, |_| true).collect(),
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
    let count = match H2_PENDING_EVENTS.lock() {
        Ok(mut pending) => session_events_first(session_handle, &mut pending),
        Err(_) => return,
    };
    for _ in 0..count {
        let Some(event) = super::H2_DRAINED_EVENTS.with(|d| d.borrow_mut().pop_front()) else {
            break;
        };
        dispatch_h2_event(event);
    }
}

/// Move the events of `session_handle` to the front of the scanned queue and
/// count them. A listener the pump called can close the session while its later
/// events wait there, ahead of those still pending.
fn session_events_first(session_handle: i64, pending: &mut Vec<(u64, Http2PendingEvent)>) -> usize {
    let own = |event: &Http2PendingEvent| event_session(event) == Some(session_handle);
    super::H2_DRAINED_EVENTS.with(|d| {
        let mut d = d.borrow_mut();
        let (mut first, rest): (VecDeque<_>, VecDeque<_>) = d.drain(..).partition(own);
        first.extend(own_events(pending, own));
        let count = first.len();
        first.extend(rest);
        *d = first;
        count
    })
}

/// The session an event belongs to.
fn event_session(event: &Http2PendingEvent) -> Option<i64> {
    let (session, stream) = event_handles(event);
    session.or_else(|| get_handle::<Http2StreamHandle>(stream?).map(|s| s.session_handle))
}

/// The session or the stream an event names.
pub(super) fn event_handles(event: &Http2PendingEvent) -> (Option<i64>, Option<i64>) {
    match event {
        Http2PendingEvent::Session { session_handle, .. }
        | Http2PendingEvent::ClientConnect { session_handle }
        | Http2PendingEvent::ClientClose { session_handle }
        | Http2PendingEvent::SessionSettingsEvent { session_handle, .. }
        | Http2PendingEvent::SessionSettingsCallback { session_handle, .. }
        | Http2PendingEvent::SessionPing { session_handle, .. }
        | Http2PendingEvent::SessionPingCallback { session_handle, .. }
        | Http2PendingEvent::SessionExtension { session_handle, .. }
        | Http2PendingEvent::SessionGoaway { session_handle, .. }
        | Http2PendingEvent::ClientError { session_handle, .. }
        | Http2PendingEvent::ClientIdentity { session_handle, .. }
        | Http2PendingEvent::ClientRefused { session_handle, .. }
        | Http2PendingEvent::SessionFailed { session_handle }
        | Http2PendingEvent::SessionSocketError { session_handle, .. }
        | Http2PendingEvent::SessionUnreachable { session_handle, .. } => {
            (Some(*session_handle), None)
        }
        Http2PendingEvent::StreamHeaders { stream_handle, .. }
        | Http2PendingEvent::StreamData { stream_handle, .. }
        | Http2PendingEvent::StreamEnd { stream_handle, .. }
        | Http2PendingEvent::ClientReady { stream_handle }
        | Http2PendingEvent::ClientDrain { stream_handle }
        | Http2PendingEvent::StreamWritten { stream_handle }
        | Http2PendingEvent::StreamSent { stream_handle }
        | Http2PendingEvent::StreamWantsTrailers { stream_handle, .. }
        | Http2PendingEvent::ClientStreamOver { stream_handle, .. }
        | Http2PendingEvent::ClientStreamCancel { stream_handle, .. }
        | Http2PendingEvent::ClientStreamClose { stream_handle } => (None, Some(*stream_handle)),
    }
}

/// A client session that failed: its streams end with the error first.
fn fail_session(session_handle: i64, error: impl FnOnce() -> f64) {
    let scope = perry_ffi::TransientRootScope::enter();
    let error = scope.root_nanbox(error());
    super::session::destroy_streams(session_handle, Some(error.get()), None, true);
    unsafe { js_promise_run_microtasks_await_loop() };
    let listeners = get_handle::<Http2SessionHandle>(session_handle)
        .and_then(|session| session.listeners.get("error").cloned())
        .unwrap_or_default();
    emit(handle_to_pointer_f64(session_handle), &listeners, || {
        [error.get()]
    });
}

/// Ask the program about the server of a session. As in Node any truthy answer
/// refuses it, which only `rejectUnauthorized: false` survives; what the
/// callback throws is uncaught, and the connection is not used.
fn judge_identity(session_handle: i64, peer: &perry_ext_net::turnloop_tls::PeerToJudge) {
    use crate::server::turnloop_h2::conn;
    unsafe extern "C" {
        fn js_is_truthy(value: f64) -> i32;
    }
    let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) else {
        return;
    };
    let id = session.turnloop_conn;
    let callback = std::mem::take(&mut session.identity_callback);
    if session.destroyed || id == 0 {
        return;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let answer = peer.ask(handle_to_pointer_f64(callback));
    let threw = answer.is_err();
    let answer = scope.root_nanbox(answer.unwrap_or_else(|thrown| thrown));
    if threw {
        conn::cancel_requests(id, None);
        conn::destroy_connection(id);
        perry_ext_net::native_transport::uncaught(answer.get());
        return;
    }
    // SAFETY: the answer is a live value.
    if !peer.rejects || unsafe { js_is_truthy(answer.get()) } == 0 {
        conn::accept_server(id);
        return;
    }
    let message = super::session::message_of(answer.get());
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.mark_destroyed();
    }
    // The canceled requests report before the session does.
    conn::cancel_requests(id, message.as_deref());
    push_h2_event(Http2PendingEvent::ClientRefused {
        session_handle,
        reason: answer.get(),
    });
    conn::destroy_connection(id);
}

/// Run one queued event and the microtasks its listeners left. The timer, poll
/// and check phases wait for the loop: they can deliver the session's close.
fn dispatch_h2_event(event: Http2PendingEvent) {
    let session_listeners = |session_handle: i64, event: &str| {
        get_handle::<Http2SessionHandle>(session_handle)
            .and_then(|s| s.listeners.get(event).cloned())
            .unwrap_or_default()
    };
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
                    crate::server::http_server::take_server_event_listeners(
                        &mut server.base,
                        "session",
                    )
                })
                .unwrap_or_default();
            if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
                session.session_event_emitted = true;
            }
            emit(handle_to_pointer_f64(server_handle), &listeners, || {
                [handle_to_pointer_f64(session_handle)]
            });
            // In Node the session is made by the first listener of it.
            let secure = get_handle::<Http2SessionHandle>(session_handle)
                .filter(|session| session.encrypted)
                .map(|session| session.socket_value);
            if let Some(socket) = secure {
                crate::server::http_server::emit_to_listeners(
                    server_handle,
                    "secureConnection",
                    &[socket],
                );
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
            let listeners = super::emitter::listeners_of(session_handle, "connect");
            let session = handle_to_pointer_f64(session_handle);
            emit(session, &listeners, || {
                [session, dispatch::session_socket(session_handle)]
            });
            if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
                session.connect_event_emitted = true;
            }
        }
        Http2PendingEvent::StreamHeaders {
            stream_handle,
            event,
            headers,
            flags,
        } => {
            if event == "trailers" {
                crate::server::request::set_trailers(
                    server_stream::reader(stream_handle),
                    &headers,
                );
            }
            if event == "response" && headers.iter().any(|(n, v)| n == ":status" && v == "421") {
                super::origin_frames::misdirected(stream_handle);
            }
            client_stream::on_headers(stream_handle, event, &headers, flags)
        }
        Http2PendingEvent::StreamData {
            stream_handle,
            body,
        } => client_stream::on_data(stream_handle, &body),
        Http2PendingEvent::StreamEnd {
            stream_handle,
            bodyless,
        } => client_stream::on_end(stream_handle, bodyless),
        Http2PendingEvent::ClientReady { stream_handle } => server_stream::ready(stream_handle),
        Http2PendingEvent::ClientDrain { stream_handle } => server_stream::drained(stream_handle),
        Http2PendingEvent::StreamWritten { stream_handle } => {
            server_stream::all_written(stream_handle)
        }
        Http2PendingEvent::StreamSent { stream_handle } => server_stream::sent(stream_handle),
        Http2PendingEvent::StreamWantsTrailers {
            stream_handle,
            stalled,
        } => trailers::want(stream_handle, stalled),
        Http2PendingEvent::ClientStreamOver { stream_handle, how } => {
            client_stream::on_over(stream_handle, how)
        }
        Http2PendingEvent::ClientStreamCancel {
            stream_handle,
            cause,
        } => client_stream::on_cancel(stream_handle, cause.as_deref()),
        Http2PendingEvent::ClientStreamClose { stream_handle } => {
            client_stream::on_over(stream_handle, stream_state::Transport::Done)
        }
        Http2PendingEvent::ClientClose { session_handle } => emit_close_listeners(session_handle),
        Http2PendingEvent::SessionSettingsEvent {
            session_handle,
            event,
            settings,
        } => {
            let listeners = session_listeners(session_handle, event);
            emit(handle_to_pointer_f64(session_handle), &listeners, || {
                [settings_value(&settings)]
            });
        }
        Http2PendingEvent::SessionSettingsCallback {
            session_handle,
            callback,
            settings,
            duration,
        } => {
            if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
                session.pending_settings_ack = !session.settings_sent.is_empty();
            }
            let session = handle_to_pointer_f64(session_handle);
            let thrown = emit_catching(session, &[callback], || {
                [null_value(), settings_value(&settings), duration]
            });
            // Node emits after the callback returns: a throw skips it.
            match thrown {
                Some(error) => perry_ext_net::native_transport::uncaught(error),
                None => {
                    let listeners = session_listeners(session_handle, "localSettings");
                    emit(session, &listeners, || [settings_value(&settings)]);
                }
            }
        }
        Http2PendingEvent::SessionPing {
            session_handle,
            payload,
        } => {
            let listeners = session_listeners(session_handle, "ping");
            emit(handle_to_pointer_f64(session_handle), &listeners, || {
                [buffer_value_from_bytes(&payload)]
            });
        }
        Http2PendingEvent::SessionPingCallback {
            session_handle,
            callback,
            payload,
            duration,
        } => {
            emit(handle_to_pointer_f64(session_handle), &[callback], || {
                [null_value(), duration, buffer_value_from_bytes(&payload)]
            });
        }
        Http2PendingEvent::SessionExtension {
            session_handle,
            received,
        } => super::origin_frames::emit_received(session_handle, &received),
        Http2PendingEvent::SessionGoaway {
            session_handle,
            code,
            last_stream_id,
            opaque_data,
        } => {
            let listeners = session_listeners(session_handle, "goaway");
            emit(handle_to_pointer_f64(session_handle), &listeners, || {
                let data = match opaque_data.is_empty() {
                    true => f64::from_bits(TAG_UNDEFINED),
                    false => buffer_value_from_bytes(&opaque_data),
                };
                [code, last_stream_id, data]
            });
            // Node closes the session after a NO_ERROR GOAWAY's listeners ran,
            // and destroys it after any other's.
            if code == 0.0 {
                super::mark_turnloop_session_ended(session_handle);
            } else {
                super::session::destroy_by_peer(session_handle, code);
            }
        }
        Http2PendingEvent::ClientError {
            session_handle,
            message,
            code,
            other_host,
        } => fail_session(session_handle, || {
            if let Some(error) = other_host.and_then(|it| it.error()) {
                return error;
            }
            match code {
                Some(code) => server_stream::stream_error(&message, &code),
                None => string_value(&message),
            }
        }),
        Http2PendingEvent::ClientIdentity {
            session_handle,
            peer,
        } => judge_identity(session_handle, &peer),
        Http2PendingEvent::ClientRefused {
            session_handle,
            reason,
        } => fail_session(session_handle, || reason),
        // The error itself follows with the socket's `'close'`.
        Http2PendingEvent::SessionFailed { session_handle } => {
            // A stream that arrived with the failure is the program's first,
            // which can listen to its error.
            let server = get_handle::<Http2SessionHandle>(session_handle)
                .filter(|session| session.session_type == 0)
                .map(|session| session.server_handle);
            while let Some(pending) = server.and_then(crate::server::turnloop_h2::take_pending) {
                process_pending_h2(pending);
            }
            let error = get_handle::<Http2SessionHandle>(session_handle)
                .map(|session| session.destroy_error)
                .filter(|error| error.to_bits() != TAG_UNDEFINED);
            super::session::destroy_streams(session_handle, error, None, true);
        }
        Http2PendingEvent::SessionUnreachable {
            session_handle,
            attempts,
        } => fail_session(session_handle, || {
            perry_ext_net::connect_attempts_error(&attempts)
        }),
        Http2PendingEvent::SessionSocketError {
            session_handle,
            syscall,
            code,
            target,
        } => {
            // A peer that said goodbye may close the connection, and a session
            // has one error.
            let ended =
                get_handle::<Http2SessionHandle>(session_handle).is_some_and(
                    |session| match session.goaway_code() {
                        Some(0.0) => matches!(code.as_str(), "ECONNRESET" | "EPIPE"),
                        _ => session.destroy_error.to_bits() != TAG_UNDEFINED,
                    },
                );
            if ended {
                super::session::destroy_streams(session_handle, None, None, true);
            } else {
                fail_session(session_handle, || {
                    perry_ext_net::socket_error_value(&syscall, &code, target.as_ref())
                });
            }
        }
    }
    unsafe { js_promise_run_microtasks_await_loop() };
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
            activity_count: crate::server::http_server::activity::new_session_count(
                session_type == 1,
            ),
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
            listeners: HashMap::new(),
            max_listeners: 10.0,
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

    /// A close delivered while the pump is between two events of the session
    /// finds the later one in the drained queue.
    #[test]
    fn a_session_takes_its_drained_events_before_its_pending_ones() {
        let event = |session_handle: i64, message: &str| Http2PendingEvent::ClientError {
            session_handle,
            message: message.to_string(),
            code: None,
            other_host: None,
        };
        let (closing, other) = (-71, -72);
        crate::server::http2_server::H2_DRAINED_EVENTS.with(|d| {
            let mut d = d.borrow_mut();
            d.clear();
            d.extend([event(other, "other"), event(closing, "drained")]);
        });
        let mut pending = vec![(0, event(other, "waiting")), (0, event(closing, "pending"))];

        assert_eq!(session_events_first(closing, &mut pending), 2);
        assert_eq!(pending.len(), 1);
        let order: Vec<String> = crate::server::http2_server::H2_DRAINED_EVENTS.with(|d| {
            d.borrow_mut()
                .drain(..)
                .filter_map(|event| match event {
                    Http2PendingEvent::ClientError { message, .. } => Some(message),
                    _ => None,
                })
                .collect()
        });
        assert_eq!(order, ["drained", "pending", "other"]);
    }
}
