//! The `Http2Stream` of `session.request()`.
//!
//! It is the [`server_stream`] machine with the roles swapped: the request
//! body goes out through a `ServerResponse` whose head was already sent, and
//! the response body comes in through an `IncomingMessage`. Only the stream
//! names that pair. What the transport says comes through the event queue, in
//! order, so data that came before a reset is delivered before it.

use perry_ffi::{ErrorKind, TransientRootScope, get_handle, get_handle_mut, throw_with_code};

use super::server_stream::{self, stream_error};
use super::stream_state::Transport;
use super::*;
use crate::server::request::{self, IncomingMessage};
use crate::server::response::ServerResponse;
use crate::server::turnloop_h2::stream as wire;

/// The peer may send more while its reader has less than this to read. Node's
/// high-water mark of a stream.
pub(crate) const READ_AHEAD: usize = 64 * 1024;

/// `session.request([headers[, options]])`. A session that takes no request
/// answers with a stream that fails.
pub(super) fn open(session_handle: i64, args: &[f64]) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let Some(session) = get_handle::<Http2SessionHandle>(session_handle) else {
        return undefined;
    };
    let refusal = if session.destroyed {
        Some((
            "The session has been destroyed",
            "ERR_HTTP2_INVALID_SESSION",
        ))
    } else if session.closed {
        Some((
            "New streams cannot be created after receiving a GOAWAY",
            "ERR_HTTP2_GOAWAY_SESSION",
        ))
    } else {
        None
    };
    let (authority, secure) = (session.authority.clone(), session.encrypted);
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(args.get(1).copied().unwrap_or(undefined));
    let source = args.first().copied().unwrap_or(undefined);
    let head = headers::request_head(&scope, source, &authority, secure);
    if options.get().to_bits() != TAG_UNDEFINED && !server_stream::is_plain_object(options.get()) {
        server_stream::throw_invalid_type("options", "of type object", options.get());
    }
    check_priority(&options);
    let ends = headers::ends_stream(&head.method, options.get());
    let signal = JsValue::from_bits(options.get().to_bits());
    let signal = perry_ffi::object_field_by_name(signal, "signal");
    let signal = scope.root_nanbox(f64::from_bits(signal.bits()));
    let has_signal = server_stream::truthy(signal.get());
    if has_signal && unsafe { js_abort_signal_resolve_ptr(signal.get()) }.is_null() {
        let received = crate::client_incoming_emitter::describe_received(signal.get());
        throw_with_code(
            &format!(
                "The \"options.signal\" property must be an instance of AbortSignal. Received {received}"
            ),
            "ERR_INVALID_ARG_TYPE",
            ErrorKind::TypeError,
        );
    }
    // A getter that throws leaves no stream behind.
    let waits = JsValue::from_bits(options.get().to_bits());
    let waits = perry_ffi::object_field_by_name(waits, "waitForTrailers");
    let waits = server_stream::truthy(f64::from_bits(waits.bits()));
    let stream = create(session_handle, head.method);
    server_stream::set_sent_headers(stream, head.sent);
    if ends {
        server_stream::end_request(stream);
    }
    let target = turnloop_conn_of_session(session_handle).filter(|_| refusal.is_none());
    let id = target.and_then(|target| wire::request(target, stream, head.block, ends));
    match id {
        Some(id) => {
            if get_handle::<Http2StreamHandle>(stream).is_some_and(|stream| stream.pending) {
                set_id(stream, id);
            }
            if !ends {
                if waits {
                    trailers::wait(stream);
                }
                server_stream::flush_later(stream);
            }
        }
        None => {
            let (message, code) = refusal.unwrap_or((
                "The session has been destroyed",
                "ERR_HTTP2_INVALID_SESSION",
            ));
            server_stream::destroy_later(stream, stream_error(message, code));
        }
    }
    let stream = scope.root_nanbox(handle_to_pointer_f64(stream));
    if has_signal {
        // An aborted signal destroys the stream here.
        unsafe { js_node_stream_add_abort_signal(signal.get(), stream.get()) };
    }
    stream.get()
}

/// The options of a priority have no effect, and Node still checks them.
fn check_priority(options: &perry_ffi::TransientRootedNanbox) {
    let option = |name| {
        let options = JsValue::from_bits(options.get().to_bits());
        perry_ffi::object_field_by_name(options, name)
    };
    let parent = option("parent");
    if !parent.is_undefined() {
        let value = f64::from_bits(parent.bits());
        let Some(number) = numeric_value(value) else {
            server_stream::throw_invalid_type("options.parent", "of type number", value)
        };
        if number.is_nan() || number < 0.0 {
            let received = crate::client_incoming_emitter::describe_received(value);
            let received = received.trim_start_matches("type number (");
            throw_with_code(
                &format!(
                    "The value of \"options.parent\" is out of range. It must be >= 0. Received {}",
                    received.trim_end_matches(')')
                ),
                "ERR_OUT_OF_RANGE",
                ErrorKind::RangeError,
            );
        }
    }
    for (name, path) in [
        ("exclusive", "options.exclusive"),
        ("silent", "options.silent"),
    ] {
        let value = option(name);
        if !value.is_undefined() && !value.is_bool() {
            let value = f64::from_bits(value.bits());
            server_stream::throw_invalid_type(path, "of type boolean", value);
        }
    }
}

unsafe extern "C" {
    fn js_abort_signal_resolve_ptr(value: f64) -> *mut perry_ffi::ObjectHeader;
    fn js_node_stream_add_abort_signal(signal: f64, stream: f64) -> f64;
}

fn create(session_handle: i64, method: String) -> i64 {
    let stream = super::turnloop_glue::register_stream(session_handle, None);
    // The id may be a recycled one.
    unsafe { crate::server::types::js_handle_clear_side_tables(stream) };
    let mut reader = IncomingMessage::new(
        method,
        String::new(),
        HashMap::new(),
        Vec::new(),
        Vec::new(),
        String::new(),
        0,
    );
    reader.ended = false;
    reader.h2_stream = stream;
    let request = request::alloc_incoming_message(reader);
    let response =
        crate::server::response::alloc_h2_writer(session_handle, 0, request, Some(stream));
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(stream) {
        stream.exchange = Some(StreamExchange {
            request,
            response,
            owns_request: true,
            shared: false,
            error: f64::from_bits(TAG_UNDEFINED),
            read_to_end: false,
            end_emitted: false,
        });
    }
    stream
}

/// The id the stream and its writer reach the transport with.
fn set_id(stream: i64, id: u32) {
    let Some(stream) = get_handle_mut::<Http2StreamHandle>(stream) else {
        return;
    };
    stream.id = i64::from(id);
    let writer = stream.exchange.map_or(0, |exchange| exchange.response);
    if let Some((_, seq)) =
        get_handle_mut::<ServerResponse>(writer).and_then(|writer| writer.turnloop.as_mut())
    {
        *seq = u64::from(id);
    }
}

/// The transport opened the stream. One that had to wait tells the program.
/// The code to reset it with at once, when it was closed meanwhile.
pub(crate) fn bind_turnloop_stream_id(handle: i64, conn_id: i64, h2_id: u32) -> Option<u32> {
    let stream = get_handle_mut::<Http2StreamHandle>(handle)?;
    let closed = stream.state.is_some_and(|state| state.reset_due);
    let code = stream.rst_code as u32;
    let waited = stream.id != 0;
    stream.pending = false;
    stream.turnloop_conn = conn_id;
    set_id(handle, h2_id);
    if waited {
        push_h2_event(Http2PendingEvent::ClientReady {
            stream_handle: handle,
        });
    }
    closed.then_some(code)
}

/// The reader took some of the body. The window follows it, so an unread body
/// stops at about [`READ_AHEAD`] and one window, and that of a request which
/// nobody started to read at one window.
pub(crate) fn grant(handle: i64) {
    let Some((state, exchange)) = get_handle::<Http2StreamHandle>(handle)
        .and_then(|stream| stream.state.zip(stream.exchange))
    else {
        return;
    };
    let wants = |reader: &request::IncomingMessage| {
        (state.client || reader.pulled) && reader.wants_more(READ_AHEAD)
    };
    if request::message(exchange.request).is_none_or(wants)
        && let Some((target, id)) = turnloop_target_of_stream(handle)
    {
        wire::grant_stream(target, id);
    }
}

/// A header block, by the names of Node's `onSessionHeaders`.
pub(super) fn on_headers(handle: i64, event: &str, block: &[(String, String)], flags: u32) {
    let Some(stream) = get_handle::<Http2StreamHandle>(handle).filter(|s| !s.destroyed) else {
        return;
    };
    let informs = event == "headers";
    if informs
        && block
            .iter()
            .any(|(name, value)| name == ":status" && value == "100")
    {
        server_stream::emit_own(handle, "continue");
    }
    let listeners = stream.listeners.get(event).cloned().unwrap_or_default();
    if listeners.is_empty() {
        return;
    }
    let scope = TransientRootScope::enter();
    let listeners = scope.root_addrs(&listeners);
    let headers = scope.root_nanbox(headers::headers_object(block));
    let raw = scope.root_nanbox(headers::raw_headers(block));
    let listeners: Vec<i64> = listeners.iter().map(|listener| listener.get()).collect();
    emit(handle_to_pointer_f64(handle), &listeners, || {
        [headers.get(), f64::from(flags), raw.get()]
    });
}

pub(super) fn on_data(handle: i64, body: &[u8]) {
    let Some(exchange) = get_handle::<Http2StreamHandle>(handle).and_then(|s| s.exchange) else {
        return;
    };
    server_stream::restart_timer(exchange.response);
    request::arrive_data(exchange.request, body);
    grant(handle);
}

/// The response ended. Node reads on after a body, and leaves the end of a
/// response without one to the program.
pub(super) fn on_end(handle: i64, bodyless: bool) {
    let Some(exchange) = get_handle::<Http2StreamHandle>(handle).and_then(|s| s.exchange) else {
        return;
    };
    if bodyless {
        request::push_end(exchange.request);
    } else {
        request::arrive_end(exchange.request);
    }
}

/// The peer reset the stream, or its session is gone, or it is complete.
pub(super) fn on_over(handle: i64, how: Transport) {
    if let Some(state) = get_handle_mut::<Http2StreamHandle>(handle).and_then(|s| s.state.as_mut())
    {
        state.report(how);
        server_stream::settle(handle);
    }
}

/// The stream never opened, because of `cause` or a GOAWAY.
pub(super) fn on_cancel(handle: i64, cause: Option<&str>) {
    server_stream::destroy(handle, Some(cancel_error(cause)), None);
}

fn cancel_error(cause: Option<&str>) -> f64 {
    let mut message = String::from("The pending stream has been canceled");
    if let Some(cause) = cause {
        message.push_str(&format!(" (caused by: {cause})"));
    }
    stream_error(&message, "ERR_HTTP2_STREAM_CANCEL")
}

/// Destroy the stream of a session that ended, with the error and the code of
/// that. When the program did not destroy the session, one that the transport
/// completed is still read to its end, and a server's stream has the error only
/// if somebody listens: a client that goes away must not end the program.
pub(super) fn destroy_with_session(handle: i64, error: Option<f64>, code: Option<u32>, over: bool) {
    let Some(stream) = get_handle::<Http2StreamHandle>(handle) else {
        return;
    };
    let Some(state) = stream.state else {
        return;
    };
    if over && state.client && state.transport() == Transport::Done {
        return;
    }
    let heard = || {
        stream
            .listeners
            .get("error")
            .is_some_and(|list| !list.is_empty())
    };
    let error = error.filter(|_| state.client || !over || heard());
    if over && !state.client && error.is_none() {
        return server_stream::lose(handle);
    }
    if !over || !state.client {
        // The GOAWAY of the session ends the stream for the peer.
        let stream = get_handle_mut::<Http2StreamHandle>(handle);
        if let Some(state) = stream.and_then(|stream| stream.state.as_mut()) {
            state.report(Transport::Lost);
        }
    }
    if !stream.pending {
        let lost = (over && state.client && error.is_none()).then_some(server_stream::CANCEL);
        return server_stream::destroy(handle, error, code.or(lost));
    }
    let cause = error.map(|error| {
        let error = JsValue::from_bits(error.to_bits());
        perry_ffi::object_field_by_name(error, "message")
    });
    let cause = cause.and_then(|message| message.to_owned_string());
    on_cancel(handle, cause.as_deref());
}
