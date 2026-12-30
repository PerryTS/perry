//! The trailers of a stream that was started with `waitForTrailers`: its body
//! ends when the program answers `'wantTrailers'` with `sendTrailers()`.

use perry_ffi::{ErrorKind, TransientRootScope, get_handle, get_handle_mut, throw_with_code};

use super::server_stream::{self, state_of, transition};
use super::stream_state::{Life, Trailers};
use super::*;
use crate::server::turnloop_h2::stream as wire;

/// The end of the body will wait for the trailers.
pub(super) fn wait(handle: i64) {
    transition(handle, |state| state.trailers = Trailers::Awaited);
    if let Some((target, id)) = turnloop_target_of_stream(handle) {
        wire::await_trailers(target, id);
    }
}

/// The body left. The writable side finishes now, before or after the question.
pub(super) fn want(handle: i64, stalled: bool) {
    let asks_first = state_of(handle).is_some_and(|state| state.asks_first) && !stalled;
    if !asks_first {
        server_stream::sent(handle);
    }
    transition(handle, |state| state.trailers = Trailers::Wanted);
    if state_of(handle).is_some_and(|state| state.life() == Life::Open) {
        let listens = get_handle::<Http2StreamHandle>(handle)
            .and_then(|stream| stream.listeners.get("wantTrailers"))
            .is_some_and(|listeners| !listeners.is_empty());
        if listens {
            server_stream::emit_own(handle, "wantTrailers");
        } else {
            send(handle, server_stream::writer(handle), None);
        }
    }
    if asks_first {
        server_stream::sent(handle);
    }
}

/// `stream.sendTrailers(headers)`.
pub(super) fn send(handle: i64, response: i64, headers: Option<f64>) {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let Some((state, sent)) = get_handle::<Http2StreamHandle>(handle)
        .and_then(|stream| Some((stream.state?, stream.sent_trailers)))
    else {
        return;
    };
    let refusal = if state.life() >= Life::Closed {
        Some(("The stream has been destroyed", "ERR_HTTP2_INVALID_STREAM"))
    } else if sent.to_bits() != TAG_UNDEFINED {
        Some((
            "Trailing headers have already been sent",
            "ERR_HTTP2_TRAILERS_ALREADY_SENT",
        ))
    } else if matches!(state.trailers, Trailers::None | Trailers::Awaited) {
        Some((
            "Trailing headers cannot be sent until after the wantTrailers event is emitted",
            "ERR_HTTP2_TRAILERS_NOT_READY",
        ))
    } else {
        None
    };
    if let Some((message, code)) = refusal {
        throw_with_code(message, code, ErrorKind::Error);
    }
    let headers = headers.unwrap_or(undefined);
    if headers.to_bits() != TAG_UNDEFINED && !server_stream::is_plain_object(headers) {
        server_stream::throw_invalid_type("headers", "of type object", headers);
    }
    let scope = TransientRootScope::enter();
    let headers = scope.root_nanbox(headers);
    server_stream::restart_timer(response);
    let (sent, fields) = headers::read(&scope, headers.get());
    headers::validate(&fields, &[]);
    let sent = sent.into_object();
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
        stream.sent_trailers = sent;
    }
    if let Some((target, id)) = turnloop_target_of_stream(handle) {
        wire::set_trailers(target, id, headers::block(&fields));
    }
    server_stream::trailers_later(handle);
}

/// Send what [`send`] left with the transport.
pub(super) fn release(handle: i64) {
    let open = state_of(handle).is_some_and(|state| state.life() < Life::Destroyed);
    transition(handle, |state| state.trailers = Trailers::Released);
    if let Some((target, id)) = turnloop_target_of_stream(handle).filter(|_| open) {
        wire::release_trailers(target, id);
    }
}
