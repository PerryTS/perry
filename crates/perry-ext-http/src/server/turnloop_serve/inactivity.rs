//! `server.timeout` and the timeouts a program sets on a request, a response or
//! a socket: all of them are the one timeout of the connection's socket, as in
//! node. The connection's timer serves it together with the limits of HTTP.

use super::*;
use crate::server::http_server::object;

/// The response that answers now, once a program uses these timeouts.
const RESPONSE: &str = "httpTimeoutResponse";

/// Give a new connection the timeout of its server.
pub(super) fn start(id: &RootedSocket, server: i64) {
    let ms = limits::socket_timeout(server);
    if ms > 0 {
        net::set_timeout(id.value(), ms);
    }
}

/// The time left, when the timeout is what limits the connection: between two
/// requests the keep-alive limit takes its place.
pub(super) fn left(id: &RootedSocket) -> Option<Duration> {
    if !net::inactivity_used() {
        return None;
    }
    with_conn(id, |c| {
        !(c.handshaking
            || c.websocket
            || c.destroyed
            || matches!(c.clock, Clock::KeepAlive(_)) && c.idle_close_ms > 0)
    })
    .filter(|own| *own)?;
    net::inactivity_left(id.value())
}

/// A request arrived: the timeout is the server's again if a keep-alive limit
/// took its place (node's `resetSocketTimeout`).
pub(crate) fn begin(id: &RootedSocket, server: i64, response: f64) {
    if !net::inactivity_used() {
        return;
    }
    let scope = TransientRootScope::enter();
    let response = scope.root_nanbox(response);
    if with_conn(id, |c| std::mem::take(&mut c.idle_close_ms) > 0) == Some(true) {
        net::set_timeout(id.value(), limits::socket_timeout(server));
    }
    watch(id.value(), response.get());
}

/// Let a timeout of `socket` reach `response`.
pub(crate) fn watch(socket: f64, response: f64) {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let response = scope.root_nanbox(response);
    let state = scope.root_nanbox(net::state(socket.get()));
    net::own_set(state.get(), RESPONSE, response.get());
}

/// node's `socketOnTimeout`: the request, the response and the server hear the
/// timeout. Whether one of them listens, and so decides about the socket.
pub(super) fn heard(id: &RootedSocket) -> bool {
    let Some((server, active)) = with_conn(id, |c| {
        (c.server, c.active.as_ref().map(|a| a.request_handle))
    }) else {
        return true;
    };
    let ServerOwner::Http(_) = server else {
        return false;
    };
    let scope = TransientRootScope::enter();
    let server = scope.root_nanbox(object::value(server.address()));
    let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
    let request = scope.root_nanbox(match active {
        Some(request) if request != 0 => object::value(request),
        _ => undefined,
    });
    let response = scope.root_nanbox(if active.is_some() {
        net::own_get(net::state(id.value()), RESPONSE)
    } else {
        undefined
    });
    let complete = is_object(request.get())
        && unsafe { perry_ffi::runtime_get(request.get(), b"complete") }.to_bits()
            == JsValue::TRUE.bits();
    let mut heard = false;
    if is_object(request.get()) && !complete {
        heard |= emit(request.get(), id.value());
    }
    if is_object(response.get()) {
        heard |= emit(response.get(), id.value());
    }
    heard | emit(server.get(), id.value())
}

/// The timeout of the socket ended.
pub(super) fn ended(id: &RootedSocket) {
    if !heard(id) {
        destroy_connection(id);
    }
    emit(id.value(), f64::from_bits(JsValue::UNDEFINED.bits()));
    if id.is_current() {
        refresh_deadline(id);
    }
}

fn is_object(value: f64) -> bool {
    JsValue::from_bits(value.to_bits()).is_pointer()
}

fn emit(target: f64, socket: f64) -> bool {
    let scope = TransientRootScope::enter();
    let target = scope.root_nanbox(target);
    let socket = scope.root_nanbox(socket);
    let event = scope.root_nanbox(f64::from_bits(
        JsValue::from_string_ptr(perry_ffi::alloc_string("timeout").as_raw()).bits(),
    ));
    let args = [event.get(), socket.get()];
    let count = 1 + usize::from(is_object(socket.get()));
    object::emit(target.get(), &args[..count])
}
