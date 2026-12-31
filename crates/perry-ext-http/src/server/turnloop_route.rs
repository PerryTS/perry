//! One place that decides which turnloop transport a `ServerResponse` belongs
//! to.
//!
//! `ServerResponse::turnloop` is `Some((connection id, seq))` for both
//! transports: P5's HTTP/1.1 connections number their responses with a
//! per-connection sequence, and HTTP/2's carry the RFC 9113 stream id in the
//! same field. The id domains are shared (both modules allocate from
//! `turnloop_serve::next_id`), so the discriminator is ownership —
//! `turnloop_h2::owns` answers by id, and a connection is in exactly one table.
//!
//! Routing here rather than at each of `response.rs`'s call sites keeps the
//! decision in one readable place and stops a new response entry point from
//! silently reaching only HTTP/1.1.

use crate::server::response::ResponseShape;
use perry_ext_net::native_transport::{self as net, RootedSocket};

/// HTTP responses write to the ordinary Socket in their own `socket` slot,
/// or to their logical HTTP/2 session. Neither variant is a transport id or
/// an id-to-cell alias, and neither holds a JS value: the socket is read from
/// the response at the call (`response_socket`).
#[derive(Clone, Copy)]
pub(crate) enum ResponseConnection {
    Socket {
        incarnation: perry_ffi::turnloop_net::HandleSnapshot,
    },
    H2Session(i64),
    /// The connection was gone when the route was read from its socket.
    Closed,
}
impl ResponseConnection {
    /// `socket` is the response's socket, read at the call.
    pub(crate) fn root(self, socket: f64) -> RootedConnection {
        match self {
            Self::Socket { incarnation } => RootedConnection::Socket {
                owner: RootedSocket::with_snapshot(socket, incarnation),
            },
            Self::H2Session(session) => RootedConnection::H2Session(session),
            Self::Closed => RootedConnection::Closed,
        }
    }
}
pub(crate) enum RootedConnection {
    Socket { owner: RootedSocket },
    H2Session(i64),
    Closed,
}
impl RootedConnection {
    pub(crate) fn is_h2(&self) -> bool {
        matches!(self, Self::H2Session(_))
    }
    fn socket(&self) -> Option<&RootedSocket> {
        match self {
            Self::Socket { owner } if owner.is_current() => Some(owner),
            _ => None,
        }
    }
    fn h2(&self) -> Option<crate::server::turnloop_h2::target::Target> {
        match self {
            Self::H2Session(session) => {
                crate::server::http2_server::turnloop_conn_of_session(*session)
            }
            _ => None,
        }
    }
}

pub(crate) fn destroy(connection: &RootedConnection) {
    if let Some(socket) = connection.socket() {
        net::destroy(socket.value())
    } else if let Some(connection) = connection.h2() {
        crate::server::turnloop_h2::conn::destroy_connection(connection)
    }
}
/// Whether the exchange `seq` still has its peer: on HTTP/2, its own stream.
pub(crate) fn is_live(connection: &RootedConnection, seq: u64) -> bool {
    connection.socket().is_some()
        || connection.h2().is_some_and(|target| {
            target.is_live() && crate::server::turnloop_h2::has_stream(target, seq as u32)
        })
}
/// The transport stops naming the request of `h2_id`, whose id is retired.
pub(crate) fn forget_h2_request(connection: ResponseConnection, h2_id: u64) {
    if let ResponseConnection::H2Session(session) = connection
        && let Some(target) = crate::server::http2_server::turnloop_conn_of_session(session)
    {
        crate::server::turnloop_h2::forget_request(target, h2_id as u32);
    }
}
/// A 1xx head of HTTP/1.1, and a callback for once it is written.
pub(crate) fn send_interim(
    connection: &RootedConnection,
    seq: u64,
    bytes: &[u8],
    notify: Option<&mut dyn FnMut() -> f64>,
) {
    if let Some(socket) = connection.socket() {
        crate::server::turnloop_serve::send_interim(socket, seq, bytes, notify)
    }
}

/// A 1xx head of HTTP/2; whether it was sent.
pub(crate) fn send_informational(
    connection: &RootedConnection,
    id: u64,
    status: u16,
    headers: &[(String, String)],
) -> bool {
    connection.h2().is_some_and(|target| {
        crate::server::turnloop_h2::stream::send_informational(target, id as u32, status, headers)
    })
}

/// The body bytes just sent have a callback: see
/// [`turnloop_h2::stream::mark_write`](crate::server::turnloop_h2::stream::mark_write).
pub(crate) fn mark_h2_write(connection: &RootedConnection, id: u64) {
    if let Some(target) = connection.h2() {
        crate::server::turnloop_h2::stream::mark_write(target, id as u32);
    }
}

/// `res.end(body)` on a fully buffered response.
pub(crate) fn send_response(conn: &RootedConnection, seq: u64, shape: ResponseShape) {
    send_response_notified(conn, seq, shape, None);
}

/// [`send_response`] on an HTTP/1.1 connection that asks `notify` for a
/// callback to run once the response bytes have reached the OS. Returns
/// whether it was armed; HTTP/2 never arms it.
pub(crate) fn send_response_notified(
    conn: &RootedConnection,
    seq: u64,
    shape: ResponseShape,
    notify: Option<&mut dyn FnMut() -> f64>,
) -> bool {
    if let Some(h2) = conn.h2() {
        crate::server::turnloop_h2::h2_send_response(h2, seq as u32, shape);
        false
    } else if let Some(socket) = conn.socket() {
        crate::server::turnloop_serve::send_response_notified(socket, seq, shape, notify)
    } else {
        false
    }
}

/// `res.flushHeaders()` / the first `res.write(...)`: start the stream. An
/// head is held back when `defer_head` is set (more follows in the same turn);
/// an HTTP/2 stream has no message-level cork and sends its head now.
pub(crate) fn begin_stream(
    conn: &RootedConnection,
    seq: u64,
    shape: ResponseShape,
    defer_head: bool,
) -> bool {
    if let Some(h2) = conn.h2() {
        crate::server::turnloop_h2::h2_begin_stream(h2, seq as u32, shape, defer_head)
    } else {
        conn.socket().is_some_and(|socket| {
            crate::server::turnloop_serve::begin_stream(socket, seq, shape, defer_head)
        })
    }
}

/// The length of an HTTP/1 head that is encoded but not sent yet.
pub(crate) fn unsent_head_len(conn: &RootedConnection, seq: u64) -> usize {
    if conn.h2().is_some() {
        return 0;
    }
    conn.socket().map_or(0, |socket| {
        crate::server::turnloop_serve::unsent_head_len(socket, seq)
    })
}

/// The HTTP/1 framing of a streaming response: `Some(true)` for a chunked
/// body, `Some(false)` for a length- or close-delimited one, and `None` on an
/// HTTP/2 stream, which is not an HTTP/1 `OutgoingMessage` and has no
/// message-level cork.
pub(crate) fn http1_chunked(conn: &RootedConnection, seq: u64) -> Option<bool> {
    if conn.h2().is_some() {
        return None;
    }
    conn.socket()
        .map(|socket| crate::server::turnloop_serve::body_is_chunked(socket, seq))
}

/// Whether an HTTP/1 response sends no body whatever is written to it (`HEAD`,
/// 204, 304).
pub(crate) fn omits_body(conn: &RootedConnection, seq: u64) -> bool {
    conn.socket()
        .is_some_and(|socket| crate::server::turnloop_serve::omits_body(socket, seq))
}

/// A streaming `res.write(chunk)`: accepted with Node's backpressure answer,
/// or `None` when the transport no longer owns the response.
pub(crate) fn send_body(conn: &RootedConnection, seq: u64, bytes: &[u8]) -> Option<bool> {
    send_body_notified(conn, seq, bytes, None)
}

/// [`send_body`] with the callback contract of [`send_response_notified`].
pub(crate) fn send_body_notified(
    conn: &RootedConnection,
    seq: u64,
    bytes: &[u8],
    notify: Option<&mut dyn FnMut() -> f64>,
) -> Option<bool> {
    if let Some(h2) = conn.h2() {
        crate::server::turnloop_h2::h2_send_body(h2, seq as u32, bytes)
    } else {
        conn.socket()
            .filter(|socket| {
                crate::server::turnloop_serve::send_body_notified(socket, seq, bytes, notify)
            })
            .map(|_| writable_below_watermark(conn, seq))
    }
}

/// The last chunk of a streaming body, ahead of its [`finish_body_notified`].
pub(crate) fn send_last(conn: &RootedConnection, seq: u64, bytes: Vec<u8>) {
    if let Some(h2) = conn.h2() {
        crate::server::turnloop_h2::h2_hold_body(h2, seq as u32, bytes);
    } else {
        let _ = send_body(conn, seq, &bytes);
    }
}

/// A streaming `res.end()`: close the body framing and finish the stream.
pub(crate) fn finish_body(conn: &RootedConnection, seq: u64, trailers: &[(String, String)]) {
    finish_body_notified(conn, seq, &[], trailers, None);
}

/// [`finish_body`] with the callback contract of [`send_response_notified`].
/// `last` is the last chunk of an HTTP/1 body that [`http1_chunked`] names.
pub(crate) fn finish_body_notified(
    conn: &RootedConnection,
    seq: u64,
    last: &[u8],
    trailers: &[(String, String)],
    notify: Option<&mut dyn FnMut() -> f64>,
) -> bool {
    if let Some(h2) = conn.h2() {
        crate::server::turnloop_h2::h2_finish_body(h2, seq as u32, trailers);
        false
    } else if let Some(socket) = conn.socket() {
        crate::server::turnloop_serve::finish_body_notified(socket, seq, last, trailers, notify)
    } else {
        false
    }
}

/// HTTP/2 also buffers bytes above the socket while waiting for peer credit.
/// An empty socket queue alone does not mean that stream can emit `drain`.
pub(crate) fn writable_below_watermark(conn: &RootedConnection, seq: u64) -> bool {
    if let Some(h2) = conn.h2() {
        crate::server::turnloop_h2::conn::peek(h2, |connection| {
            connection.streams.iter().any(|s| s.h2_id == seq as u32)
                && crate::server::turnloop_h2::stream::writable_below_watermark(
                    connection, seq as u32,
                )
        })
        .unwrap_or(false)
    } else {
        conn.socket()
            .is_some_and(|socket| net::queued_bytes(socket.value()) <= 16 * 1024)
    }
}
