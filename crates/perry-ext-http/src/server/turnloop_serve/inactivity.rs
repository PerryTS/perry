//! `server.timeout` and the timeouts a program sets on a request, a response or
//! a socket: all of them are the one timeout of the connection's socket, as in
//! node. The connection's timer serves it together with the limits of HTTP.

use super::*;
use crate::server::http_server::object;
use std::sync::atomic::{AtomicBool, Ordering};

/// The response that answers now, once a program uses these timeouts.
const RESPONSE: &str = "httpTimeoutResponse";

/// Whether a keep-alive limit ever ended before the answer had left.
static WAITED_FOR_FINISH: AtomicBool = AtomicBool::new(false);

/// Give a new connection the timeout of its server.
pub(super) fn start(id: &RootedSocket, server: i64) {
    let ms = limits::socket_timeout(server);
    if ms > 0 {
        net::set_timeout(id.value(), ms);
    }
}

impl Conn {
    /// Since when an answered request's body waits for its client.
    pub(super) fn idle_in_body(&self) -> Option<Instant> {
        self.feed.as_ref()?.reuse
    }

    /// Every byte counts for the limit of an answered request, also those of a
    /// chunk's size line or of a trailer.
    pub(super) fn renew_idle_in_body(&mut self, bytes: &[u8]) {
        if !bytes.is_empty()
            && let Some(since) = self.feed.as_mut().and_then(|feed| feed.reuse.as_mut())
        {
            *since = Instant::now();
            self.idle_heard = false;
        }
    }

    fn restart_idle(&mut self) {
        let now = Instant::now();
        if let Some(since) = self.feed.as_mut().and_then(|feed| feed.reuse.as_mut()) {
            *since = now;
        } else if matches!(self.clock, Clock::KeepAlive(_)) {
            self.clock = Clock::KeepAlive(now);
        }
    }
}

/// Close a connection that became idle after the interval its server has now.
/// The connection is already reusable, so a throwing accessor leaves it open
/// without a limit, as in node.
pub(super) fn arm_idle_close(id: &RootedSocket) {
    replace_timeout(id);
    renew_idle_close(id);
}

/// The keep-alive limit takes the place of a timeout set before it. One that
/// is set later takes the place of the limit: node has one timer for both.
fn replace_timeout(id: &RootedSocket) {
    if net::inactivity_used() {
        net::forget_timeout_set(id.value());
        with_conn(id, |c| c.idle_replaced = false);
    }
}

/// Whether the client did not take the whole answer yet: the limit counts from
/// `'finish'`, and until then it starts again.
pub(super) fn waits_for_finish(id: &RootedSocket) -> bool {
    if net::queued_bytes(id.value()) == 0 {
        return false;
    }
    WAITED_FOR_FINISH.store(true, Ordering::Relaxed);
    with_conn(id, Conn::restart_idle);
    refresh_deadline(id);
    true
}

/// `response` emits `'finish'`, where node sets the limit: a timeout that the
/// program set since `end()` came before it. A request that was cancelled has
/// no socket any more, the response still has.
pub(crate) fn finished(response: f64) {
    if !net::inactivity_used() && !WAITED_FOR_FINISH.load(Ordering::Relaxed) {
        return;
    }
    let socket = unsafe { perry_ffi::runtime_get(response, b"socket") };
    if !is_object(socket) {
        return;
    }
    let id = RootedSocket::new(socket);
    let idle = with_conn(&id, |c| {
        c.idle_close_ms > 0
            && (matches!(c.clock, Clock::KeepAlive(_)) || c.idle_in_body().is_some())
    });
    if idle == Some(true) {
        with_conn(&id, Conn::restart_idle);
        replace_timeout(&id);
        refresh_deadline(&id);
    }
}

/// [`arm_idle_close`] once the body of an answered request ended, which leaves
/// a timeout the program set since.
pub(super) fn renew_idle_close(id: &RootedSocket) {
    let server = with_conn(id, |c| {
        let idle = matches!(c.clock, Clock::KeepAlive(_)) || c.idle_in_body().is_some();
        (idle && !c.closing).then(|| c.server.address())
    });
    let Some(Some(server)) = server else { return };
    let idle = limits::idle_limit(server);
    with_conn(id, |c| c.idle_close_ms = idle);
    if idle > 0 {
        with_conn(id, |c| c.idle_heard = false);
        refresh_deadline(id);
    }
}

/// The time left, when the timeout is what limits the connection: between two
/// requests the keep-alive limit takes its place, unless it was set after that.
pub(super) fn left(id: &RootedSocket) -> Option<Duration> {
    if !net::inactivity_used() {
        return None;
    }
    let replaced = net::timeout_set(id.value());
    with_conn(id, |c| {
        c.idle_replaced = replaced;
        !(c.handshaking
            || c.websocket
            || c.destroyed
            || (matches!(c.clock, Clock::KeepAlive(_)) || c.idle_in_body().is_some())
                && c.idle_close_ms > 0
                && !replaced)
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
fn heard(id: &RootedSocket) -> bool {
    let Some((server, answering, receiving)) =
        with_conn(id, |c| (c.server, c.active.is_some(), c.feed.is_some()))
    else {
        return true;
    };
    let ServerOwner::Http(_) = server else {
        return false;
    };
    let scope = TransientRootScope::enter();
    let server = scope.root_nanbox(object::value(server.address()));
    let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
    // node's `parser.incoming` while its body is not all here, answered or not.
    let request = scope.root_nanbox(if receiving {
        net::own_get(net::state(id.value()), body_delivery::INCOMING_KEY)
    } else {
        undefined
    });
    let response = scope.root_nanbox(if answering {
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
    socket_hears(id);
}

/// The keep-alive limit ended, in node a timeout of the socket too.
pub(super) fn idle_ended(id: &RootedSocket) {
    if heard(id) {
        with_conn(id, |c| c.idle_heard = true);
    } else {
        finish_and_close(id);
    }
    socket_hears(id);
}

fn socket_hears(id: &RootedSocket) {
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
