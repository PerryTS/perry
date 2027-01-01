//! Per-stream state: multiplexing, flow control, and the response path.
//!
//! # Streams and handles
//!
//! An HTTP/2 stream id is a per-connection `u32`; a Perry handle is a
//! process-wide `i64`. The mapping is one `H2Stream` record per open stream,
//! held in its connection's `streams: Vec<H2Stream>`, carrying the **real**
//! stream id — `stream.id` in JS is now RFC 9113's number rather than the
//! process-global odd counter (`NEXT_H2_STREAM_ID`) the hyper path handed out,
//! which never corresponded to anything on the wire.
//!
//! A record is created when a stream's first HEADERS is seen (server) or when
//! `session.request()` opens one (client), and dropped when the stream reaches
//! a terminal state. **A stream's lifetime is strictly inside its
//! connection's**: sibling streams are independent records and a terminal event
//! on one touches nothing else. The only shared quantities are the connection
//! flow-control window and the core's stream table, and both are returned by
//! the same call — see "capacity" below.
//!
//! # Flow control (`release_capacity` is a policy, not plumbing)
//!
//! `turnloop_http::http2` never reopens a receive window on its own: `unreleased`
//! accumulates every DATA byte and only `release_capacity` turns it back into
//! WINDOW_UPDATE frames. So the host chooses. Perry's choice:
//!
//! 1. **The connection's share is due at once** ([`on_data`]), so a stream
//!    that nobody reads never stops its siblings.
//! 2. **The stream's share follows its reader** ([`grant_stream`]): a program
//!    that does not read holds the peer back, and what waits here is bounded by
//!    one window and the reader's buffer.
//! 3. **A terminated stream owes nothing.** `Connection::add_stream` reuses a
//!    closed stream's slot only when the core counts nothing unreleased for it,
//!    which the first rule keeps true.
//!
//! The peer hears of what is due in one update for about half a window
//! ([`super::window`]).
//!
//! A server hands a request to the program with its head. What arrives before
//! the pump runs the handler waits in the request, and what follows is an event
//! of the stream, as all data of a client's stream is.
//!
//! The write side is the mirror image. `send_data` returns the number of bytes
//! it accepted and **zero** when the peer's window is shut; the remainder stays
//! in `H2Stream::outbox` and is retried from `Event::WindowUpdate`. That is
//! what `res.write()` returning `false` and the later `'drain'` mean in Node,
//! and [`writable_below_watermark`] is what answers the boolean.

use std::collections::HashMap;

use super::target::Target;
use perry_ffi::turnloop_net as tl;
use turnloop_http::http1::Header;
use turnloop_http::http2::{HeadersKind, Role};

use super::budget::Admission;
use super::conn::{H2Conn, flush};
use crate::server::http2_server::Http2PendingEvent;
use crate::server::http2_server::stream_state::Transport;
use crate::server::response::ResponseShape;

/// Node's `http2.constants.NGHTTP2_*` error codes used here.
const PROTOCOL_ERROR: u32 = 1;
pub(super) const INTERNAL_ERROR: u32 = 2;
const FLOW_CONTROL_ERROR: u32 = 3;
const REFUSED_STREAM: u32 = 7;
const CANCEL: u32 = 8;
const ENHANCE_YOUR_CALM: u32 = 11;

/// `res.write()`'s boolean, and Node's default stream high-water mark.
pub(super) const HIGH_WATER_MARK: usize = 16 * 1024;

/// Headers a peer must never see on an HTTP/2 stream. `validate_headers`
/// rejects every one of them as a **connection** error, so a handler that sets
/// `Connection: keep-alive` would otherwise take the whole session down.
const FORBIDDEN: [&str; 5] = [
    "connection",
    "proxy-connection",
    "keep-alive",
    "transfer-encoding",
    "upgrade",
];

/// What waits for the peer's window. A large body leaves a window at a time, so
/// what was sent is dropped only once it is most of the buffer.
#[derive(Default)]
pub(crate) struct Outbox {
    bytes: Vec<u8>,
    sent: usize,
}

impl std::ops::Deref for Outbox {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[self.sent..]
    }
}

impl From<Vec<u8>> for Outbox {
    fn from(bytes: Vec<u8>) -> Self {
        Self { bytes, sent: 0 }
    }
}

impl Outbox {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    pub(crate) fn consume(&mut self, n: usize) {
        self.sent += n;
        if self.sent >= self.bytes.len() - self.sent {
            self.bytes.drain(..self.sent);
            self.sent = 0;
        }
    }
}

/// One open HTTP/2 stream.
pub(crate) struct H2Stream {
    /// RFC 9113's stream identifier, and what JS sees as `stream.id`.
    pub(crate) h2_id: u32,
    /// The `Http2StreamHandle`, or zero when JS has no object for this stream.
    pub(crate) handle: i64,
    /// Server side: the `IncomingMessage` / `ServerResponse` pair.
    pub(crate) request_handle: i64,
    pub(crate) response_handle: i64,
    /// Outbound body still waiting for peer window.
    pub(crate) outbox: Outbox,
    /// Once `outbox` drains, END_STREAM goes with the last frame.
    pub(crate) outbox_end: bool,
    /// What of the body is still in a file.
    pub(crate) file: Option<super::file_body::FileBody>,
    /// Trailers to send instead of END_STREAM on the last DATA frame.
    pub(crate) send_trailers: Vec<Header>,
    /// The program names the trailers once the body left: the end waits.
    pub(crate) awaits_trailers: bool,
    /// The program was told that the body left.
    pub(crate) trailers_asked: bool,
    /// The peer had to make room for the last of the body.
    pub(crate) stalled: bool,
    pub(crate) headers_sent: bool,
    pub(crate) remote_end: bool,
    pub(crate) local_end: bool,
    /// The program has the stream: what the peer sends is an event of it.
    pub(crate) handed_out: bool,
    /// The response may carry no body: a HEAD request, or 204/304.
    pub(crate) no_body: bool,
    /// The stream window its reader has not earned back yet.
    pub(crate) withheld: u32,
    /// What of that the connection has not given back either.
    pub(crate) kept: u32,
    /// What of its window the peer may have back and has not heard of.
    pub(crate) due: u32,
    /// What of `outbox` the connection's memory counts.
    pub(crate) counted: usize,
    /// The bytes of its head, as the connection's memory counts them.
    pub(crate) head_bytes: usize,
    /// A client stream the peer has not heard of yet: its head, and whether
    /// that ends it. `h2_id` is a placeholder until it opens.
    pub(crate) pending_head: Option<(Vec<Header>, bool)>,
    /// A client write was answered `false`: its `'drain'` is owed.
    pub(crate) blocked: bool,
    /// The bytes that left `outbox` so far.
    pub(crate) sent: u64,
    /// Where in the body each write ends whose callback waits.
    pub(crate) unsent_writes: std::collections::VecDeque<u64>,
    /// The stream hears of the next of those that leaves, or of an empty
    /// `outbox`.
    pub(crate) owes_sent: bool,
}

impl H2Stream {
    pub(crate) fn new(h2_id: u32) -> Self {
        Self {
            h2_id,
            handle: 0,
            request_handle: 0,
            response_handle: 0,
            outbox: Outbox::default(),
            outbox_end: false,
            file: None,
            send_trailers: Vec::new(),
            awaits_trailers: false,
            trailers_asked: false,
            stalled: false,
            headers_sent: false,
            remote_end: false,
            local_end: false,
            handed_out: false,
            no_body: false,
            withheld: 0,
            kept: 0,
            due: 0,
            counted: 0,
            head_bytes: 0,
            pending_head: None,
            blocked: false,
            sent: 0,
            unsent_writes: Default::default(),
            owes_sent: false,
        }
    }
}

/// The placeholder ids of streams that are not open: no stream has the top bit.
const PENDING_ID: u32 = 0x8000_0000;

pub(super) fn index_of(conn: &H2Conn, h2_id: u32) -> Option<usize> {
    conn.streams.iter().position(|s| s.h2_id == h2_id)
}

// ── Inbound ─────────────────────────────────────────────────────────────────

pub(crate) fn on_peer_settings(conn: &mut H2Conn) {
    let session = conn.session_handle;
    if session == 0 {
        return;
    }
    // The values come from the pre-scan in `conn.rs` rather than from the
    // core's `Event::Settings` (see conn.rs's module docs).
    let settings = conn.peer_settings.take().unwrap_or_default();
    crate::server::http2_server::queue_turnloop_remote_settings(session, settings);
    // The peer may take more streams at once now.
    open_pending(conn);
}

/// `kind` comes from the protocol core, which enforces the distinction between
/// the three header blocks: the core is the single source of truth for which
/// block this is, so nothing here re-derives it from `:status` or a flag.
pub(crate) fn on_headers(
    conn: &mut H2Conn,
    h2_id: u32,
    mut headers: Vec<Header>,
    end_stream: bool,
    kind: HeadersKind,
) {
    headers.retain(|h| crate::latin1::keeps_h2_field(&h.name, &h.value));
    if conn.role == Role::Client {
        return on_client_headers(conn, h2_id, headers, end_stream, kind);
    }
    let known = match h2_id > conn.last_peer {
        true => None,
        false => index_of(conn, h2_id),
    };
    let i = match known {
        Some(i) => i,
        None => {
            conn.last_peer = conn.last_peer.max(h2_id);
            let head_bytes = headers.iter().map(|h| h.name.len() + h.value.len()).sum();
            match conn.budget.memory.open(head_bytes) {
                Admission::Taken => {}
                Admission::Refused => {
                    if let Some(core) = conn.core.as_mut() {
                        let _ = core.reset(h2_id, ENHANCE_YOUR_CALM);
                    }
                    return;
                }
                Admission::Lost => {
                    conn.broken = Some((INTERNAL_ERROR, "INTERNAL_ERROR", ""));
                    return;
                }
            }
            let mut stream = H2Stream::new(h2_id);
            stream.head_bytes = head_bytes;
            conn.streams.push(stream);
            conn.streams.len() - 1
        }
    };
    if kind == HeadersKind::Informational {
        // Only a response has one.
        return;
    }
    if kind == HeadersKind::Trailers {
        // The core has already enforced that a trailer block carries
        // END_STREAM and follows a head.
        let trailers = headers
            .into_iter()
            .map(|h| (h.name, crate::latin1::decode(h.value)))
            .collect();
        let stream = &conn.streams[i];
        if stream.handed_out {
            crate::server::http2_server::push_h2_event(Http2PendingEvent::StreamHeaders {
                stream_handle: stream.handle,
                event: "trailers",
                headers: trailers,
                flags: TRAILER_FLAGS,
            });
        } else if let Some(im) = crate::server::request::message_mut(stream.request_handle) {
            im.raw_trailers = trailers;
        }
        return on_remote_end(conn, i, false);
    }
    conn.streams[i].remote_end = end_stream;
    dispatch_request(conn, i, headers);
}

/// END_HEADERS and END_STREAM.
pub(crate) const TRAILER_FLAGS: u32 = 5;

/// The window of a stream before the peer has seen our SETTINGS.
const DEFAULT_WINDOW: usize = 65_535;
/// The most that a client stream takes, whatever window its session asked for.
const CLIENT_WINDOW: usize = 10 * 1024 * 1024;

pub(crate) fn on_data(conn: &mut H2Conn, h2_id: u32, bytes: Vec<u8>, end_stream: bool) {
    let len = bytes.len() as u32;
    let Some(i) = index_of(conn, h2_id) else {
        // DATA for a stream we already retired. The core still charged its
        // window, so the capacity has to go back even though nothing will read
        // the bytes.
        release_orphan(conn, h2_id, len);
        return;
    };
    let is_server = conn.role == Role::Server;
    let window = conn.settings.initial_window_size as usize;
    // The core takes the window for open as soon as the connection's share is
    // released, so what the stream itself still owes is checked here.
    let limit = window.max(match is_server {
        true => DEFAULT_WINDOW,
        false => CLIENT_WINDOW,
    });
    let stream = &mut conn.streams[i];
    stream.withheld = stream.withheld.saturating_add(len);
    if stream.withheld.saturating_add(stream.due) as usize > limit {
        if is_server {
            conn.broken = Some((FLOW_CONTROL_ERROR, "FLOW_CONTROL_ERROR", ""));
            return;
        }
        if let Some(core) = conn.core.as_mut() {
            let _ = core.reset(h2_id, FLOW_CONTROL_ERROR);
        }
        return on_reset(conn, h2_id, FLOW_CONTROL_ERROR);
    }
    if is_server {
        conn.budget.memory.hold(len);
    }
    if is_server && !conn.budget.memory.takes_data(window) {
        conn.streams[i].kept += len;
        // Less of the window is left, so what is due may be half of it now.
        super::window::give_back(conn, 0, 0);
    } else {
        super::window::release_connection(conn, h2_id, len);
    }
    let stream = &conn.streams[i];
    if !stream.handed_out {
        if let Some(im) = crate::server::request::message_mut(stream.request_handle) {
            im.body_bytes.extend_from_slice(&bytes);
        }
    } else if len > 0 {
        crate::server::http2_server::push_stream_data(stream.handle, bytes, is_server);
    }
    if end_stream {
        on_remote_end(conn, i, false);
    }
}

/// The peer finished its side of the stream.
fn on_remote_end(conn: &mut H2Conn, i: usize, bodyless: bool) {
    let stream = &mut conn.streams[i];
    stream.remote_end = true;
    let h2_id = stream.h2_id;
    if stream.handed_out {
        crate::server::http2_server::push_h2_event(Http2PendingEvent::StreamEnd {
            stream_handle: stream.handle,
            bodyless,
        });
    } else if let Some(im) = crate::server::request::message_mut(stream.request_handle) {
        im.body_open = false;
    }
    if stream.local_end {
        retire(conn, h2_id);
        open_pending(conn);
    }
}

/// Refuse a request that the program has not seen yet, when the answers to those
/// before it filled the connection since its head was read.
pub(crate) fn refuse_overfull(target: Target, h2_id: u32) -> bool {
    let in_socket = target.queued_bytes();
    let refused = super::conn::with_owned(target, |conn| {
        conn.budget.memory.in_socket = in_socket;
        if !conn.budget.memory.is_over() || index_of(conn, h2_id).is_none() {
            return false;
        }
        if let Some(core) = conn.core.as_mut() {
            let _ = core.reset(h2_id, ENHANCE_YOUR_CALM);
        }
        terminate(conn, h2_id, false);
        flush(conn);
        true
    });
    refused == Some(true)
}

/// The pump gives the request of `h2_id` to the program now.
pub(crate) fn hand_out(target: Target, h2_id: u32) {
    super::conn::with_owned(target, |conn| {
        if let Some(i) = index_of(conn, h2_id) {
            conn.streams[i].handed_out = true;
        }
    });
}

/// Return the window of a stream whose record we no longer hold.
fn release_orphan(conn: &mut H2Conn, h2_id: u32, n: u32) {
    if n == 0 {
        return;
    }
    if let Some(core) = conn.core.as_mut() {
        let _ = core.release_capacity(h2_id, n);
    }
}

/// Build the `(req, res)` pair and queue it for `js_node_http_server_process_pending`.
fn dispatch_request(conn: &mut H2Conn, i: usize, head: Vec<Header>) {
    let server_handle = conn.server_handle;
    let peer_address = conn.peer_address.clone();
    let peer_port = conn.peer_port;
    let conn_id = conn.session_handle;
    let session_handle = conn.session_handle;
    let stream = &mut conn.streams[i];
    let h2_id = stream.h2_id;

    let mut headers = HashMap::with_capacity(head.len());
    let mut block = Vec::with_capacity(head.len());
    let mut raw_headers = Vec::with_capacity(head.len());
    for h in head {
        let value = crate::latin1::decode(h.value);
        headers.insert(h.name.to_ascii_lowercase(), value.clone());
        if !h.name.starts_with(':') {
            raw_headers.push((h.name.clone(), value.clone()));
        }
        block.push((h.name, value));
    }

    let method = headers
        .get(":method")
        .cloned()
        .unwrap_or_else(|| "GET".to_string());
    let url = headers
        .get(":path")
        .cloned()
        .unwrap_or_else(|| "/".to_string());
    stream.no_body = method.eq_ignore_ascii_case("HEAD");

    let mut im = crate::server::request::IncomingMessage::new(
        method,
        url,
        headers,
        raw_headers,
        Vec::new(),
        peer_address,
        peer_port,
    );
    im.http_version = "2.0".to_string();
    im.http2_compat = true;
    im.arrived = false;
    im.ended = false;
    im.bodyless = stream.remote_end;
    im.body_open = !stream.remote_end;
    im.socket_value = crate::server::http2_server::socket_of_session(session_handle);
    let request_handle = crate::server::request::alloc_incoming_message(im);
    let response_handle = crate::server::response::alloc_server_response_for_turnloop(
        conn_id,
        h2_id as u64,
        request_handle,
    );

    let has_stream_listener =
        crate::server::http2_server::server_has_stream_listener(server_handle);
    let stream_handle = if has_stream_listener {
        crate::server::http2_server::register_turnloop_stream_handle(
            session_handle,
            0,
            h2_id as i64,
        )
    } else {
        0
    };
    stream.handle = stream_handle;
    stream.request_handle = request_handle;
    stream.response_handle = response_handle;

    super::queue_pending(crate::server::http_server::HttpPendingRequest {
        exchange_slot: None,
        server_handle,
        request: crate::server::request::handle_to_pointer_f64(request_handle),
        response: crate::server::request::handle_to_pointer_f64(response_handle),
        route: None,
        h2_stream_handle: stream_handle,
        h2_stream_headers: block,
        hostless: false,
        expect: crate::server::http_server::Expect::Nothing,
    });
}

// ── Client inbound ──────────────────────────────────────────────────────────

/// Each block is one event of the stream, by the names of Node's
/// `onSessionHeaders`.
fn on_client_headers(
    conn: &mut H2Conn,
    h2_id: u32,
    headers: Vec<Header>,
    end_stream: bool,
    kind: HeadersKind,
) {
    // A stream this side already let go of.
    let Some(i) = index_of(conn, h2_id) else {
        return;
    };
    let event = match kind {
        HeadersKind::Informational => "headers",
        HeadersKind::Trailers => "trailers",
        _ => "response",
    };
    let headers = headers
        .into_iter()
        .map(|h| (h.name, crate::latin1::decode(h.value)))
        .collect();
    crate::server::http2_server::push_h2_event(Http2PendingEvent::StreamHeaders {
        stream_handle: conn.streams[i].handle,
        event,
        headers,
        // END_HEADERS, and END_STREAM.
        flags: 4 | u32::from(end_stream),
    });
    if end_stream {
        on_remote_end(conn, i, true);
    }
}

/// The reader of a stream keeps up: the peer may send as much again.
pub(crate) fn grant_stream(target: Target, h2_id: u32) {
    super::conn::with_owned(target, |conn| {
        let Some(i) = index_of(conn, h2_id) else {
            return;
        };
        let stream = &mut conn.streams[i];
        let n = std::mem::take(&mut stream.withheld);
        let remote_end = stream.remote_end;
        if n == 0 {
            return;
        }
        was_read(conn, i, n);
        if !remote_end {
            super::window::give_back(conn, h2_id, n);
        }
        flush(conn);
    });
}

/// `n` bytes of the stream at `i` left the memory of its connection, which gives
/// back what it kept: all of it, or this stream's while others fill it.
fn was_read(conn: &mut H2Conn, i: usize, n: u32) {
    if conn.role == Role::Client {
        return;
    }
    conn.budget.memory.read(n);
    let window = conn.settings.initial_window_size as usize;
    let all = match conn.budget.memory.takes_data(window) {
        true => 0..conn.streams.len(),
        false => i..i + 1,
    };
    for i in all {
        let kept = std::mem::take(&mut conn.streams[i].kept);
        super::window::release_connection(conn, conn.streams[i].h2_id, kept);
    }
}

// ── Terminal events ─────────────────────────────────────────────────────────

/// A peer RST_STREAM. This is the sibling-isolation point: exactly one stream
/// ends, the connection and every other stream keep going.
pub(crate) fn on_reset(conn: &mut H2Conn, h2_id: u32, code: u32) {
    let Some(i) = index_of(conn, h2_id) else {
        return;
    };
    let handle = conn.streams[i].handle;
    let request_handle = request_to_abort(&conn.streams[i], Transport::Reset(code));
    if handle != 0 {
        let in_order = conn.streams[i].handed_out;
        crate::server::http2_server::queue_turnloop_stream_reset(handle, code, in_order);
    }
    if request_handle != 0 {
        crate::server::http_server::note_turnloop_request_aborted(request_handle);
    }
    terminate(conn, h2_id, false);
}

pub(crate) fn on_goaway(conn: &mut H2Conn, last_stream: u32, code: u32, opaque: Vec<u8>) {
    let session = conn.session_handle;
    if session != 0 {
        crate::server::http2_server::queue_turnloop_goaway(session, code, last_stream, opaque);
    }
    // Node lets streams at or below `lastStreamID` finish and fails the rest.
    // The id is of a stream this side opened, which a server does not do.
    let doomed: Vec<u32> = conn
        .streams
        .iter()
        .filter(|s| conn.role == Role::Client && s.pending_head.is_none() && s.h2_id > last_stream)
        .map(|s| s.h2_id)
        .collect();
    for h2_id in doomed {
        if let Some(i) = index_of(conn, h2_id) {
            let handle = conn.streams[i].handle;
            if handle != 0 {
                crate::server::http2_server::queue_turnloop_stream_reset(
                    handle,
                    REFUSED_STREAM,
                    true,
                );
            }
        }
        // The core counts the stream as active, and never drains, until then.
        if let Some(core) = conn.core.as_mut() {
            let _ = core.reset(h2_id, CANCEL);
        }
        terminate(conn, h2_id, false);
    }
    // The peer takes no new stream.
    open_pending(conn);
    // Node answers with the GOAWAY of its own `close()`; any other code makes it
    // destroy the session.
    if code == 0 && !conn.said_goodbye {
        conn.said_goodbye = true;
        super::control::write_goaway(conn, 0, 0, &[]);
    }
}

pub(crate) fn on_ping(conn: &mut H2Conn, ack: bool, data: [u8; 8]) {
    if !ack {
        // The core already queued the echo.
        return;
    }
    let session = conn.session_handle;
    if session != 0 {
        crate::server::http2_server::complete_turnloop_ping(session, data);
    }
}

/// Retire a stream that ends before both its sides did.
pub(crate) fn terminate(conn: &mut H2Conn, h2_id: u32, lost: bool) {
    let Some(i) = index_of(conn, h2_id) else {
        return;
    };
    let handle = conn.streams[i].handle;
    if lost {
        let request_handle = request_to_abort(&conn.streams[i], Transport::Lost);
        if handle != 0 {
            crate::server::http2_server::queue_turnloop_stream_error(
                handle,
                conn.streams[i].handed_out,
            );
        }
        if request_handle != 0 {
            crate::server::http_server::note_turnloop_request_aborted(request_handle);
        }
    }
    retire(conn, h2_id);
}

/// The request to abort at once, or zero: a stream that the program has aborts
/// its own, behind the data that came before. One that the program gets later
/// without the end of its body learns then from its stream `how` it was cut.
fn request_to_abort(stream: &H2Stream, how: Transport) -> i64 {
    if stream.handed_out {
        return 0;
    }
    match crate::server::request::message_mut(stream.request_handle) {
        Some(im) if im.body_open => {
            im.cut = Some(how);
            0
        }
        _ => stream.request_handle,
    }
}

/// The `Http2Stream` of `h2_id`, made by `make` when it has none. `None` when
/// the transport let go of the stream.
pub(crate) fn stream_handle(target: Target, h2_id: u32, make: impl FnOnce() -> i64) -> Option<i64> {
    let known = super::conn::peek(target, |conn| {
        index_of(conn, h2_id).map(|i| conn.streams[i].handle)
    })??;
    if known != 0 {
        return Some(known);
    }
    let handle = make();
    super::conn::with_owned(target, |conn| {
        if let Some(i) = index_of(conn, h2_id) {
            conn.streams[i].handle = handle;
        }
    });
    Some(handle)
}

/// Whether `h2_id` has bytes that its peer has made no room for.
pub(crate) fn has_unsent(target: Target, h2_id: u32) -> bool {
    super::conn::peek(target, |conn| {
        index_of(conn, h2_id).is_some_and(|i| !conn.streams[i].outbox.is_empty())
    })
    .unwrap_or(false)
}

/// The write that was just sent has a callback, which waits when the peer made
/// no room for all of it.
pub(crate) fn mark_write(target: Target, h2_id: u32) {
    if !has_unsent(target, h2_id) {
        return;
    }
    super::conn::with_owned(target, |conn| {
        if let Some(i) = index_of(conn, h2_id) {
            let stream = &mut conn.streams[i];
            let end = stream.sent + stream.outbox.len() as u64;
            stream.unsent_writes.push_back(end);
        }
    });
}

/// How many write callbacks, the newest ones, wait for a stream that
/// [`has_unsent`], which hears of the next. `None` once it has none.
pub(crate) fn await_sent(target: Target, h2_id: u32) -> Option<usize> {
    if !has_unsent(target, h2_id) {
        return None;
    }
    super::conn::with_owned(target, |conn| {
        let i = index_of(conn, h2_id)?;
        conn.streams[i].owes_sent = true;
        Some(conn.streams[i].unsent_writes.len())
    })
    .flatten()
}

/// Whether `h2_id` is still open here.
pub(crate) fn has_stream(target: Target, h2_id: u32) -> bool {
    super::conn::peek(target, |conn| index_of(conn, h2_id).is_some()).unwrap_or(false)
}

/// A later reset or transport failure of `h2_id` aborts no request.
pub(crate) fn forget_request(target: Target, h2_id: u32) {
    super::conn::with_owned(target, |conn| {
        if let Some(i) = index_of(conn, h2_id) {
            conn.streams[i].request_handle = 0;
        }
    });
}

/// Drop the record.
fn retire(conn: &mut H2Conn, h2_id: u32) {
    let Some(i) = index_of(conn, h2_id) else {
        return;
    };
    was_read(conn, i, conn.streams[i].withheld);
    let stream = conn.streams.remove(i);
    if conn.role == Role::Server {
        conn.budget.memory.close(stream.head_bytes);
        conn.budget.memory.wait(stream.counted, 0);
    }
    crate::server::response::retire_h2(stream.response_handle, conn.session_handle, h2_id);
    if stream.handle != 0 {
        crate::server::http2_server::mark_turnloop_stream_closed(stream.handle, stream.handed_out);
    }
}

// ── Outbound: the response path ─────────────────────────────────────────────

/// Translate a `ResponseShape`'s header block into HTTP/2 form.
///
/// Two things are load-bearing. The `:status` pseudo-header must come first and
/// every name must be lowercase, or `validate_headers` rejects the block. And
/// the connection-specific headers in [`FORBIDDEN`] must be dropped: a handler
/// that sets `Connection: close` on an HTTP/2 response is legal Node and would
/// otherwise take the session down with a PROTOCOL_ERROR.
pub(crate) fn response_headers(status: u16, headers: &[(String, String)]) -> Vec<Header> {
    let mut out = Vec::with_capacity(headers.len() + 1);
    out.push(Header::new(":status", status.to_string()));
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        if lower.starts_with(':') || FORBIDDEN.contains(&lower.as_str()) {
            continue;
        }
        if let Some(value) = crate::latin1::encode_h2_field(&lower, value) {
            out.push(Header::new(&lower, value));
        }
    }
    out
}

/// Whether a response of this status, on this request, may carry a body.
pub(crate) fn body_forbidden(status: u16, head_request: bool) -> bool {
    head_request || status == 204 || status == 304 || (100..200).contains(&status)
}

/// `res.end(body)` on a fully buffered response.
pub(crate) fn h2_send_response(conn_id: impl Into<Target>, h2_id: u32, shape: ResponseShape) {
    let conn_id = conn_id.into();
    with_ending(conn_id, |conn| {
        let Some(i) = index_of(conn, h2_id) else {
            return;
        };
        let head_request = conn.streams[i].no_body;
        let body = shape.body;
        let forbidden = body_forbidden(shape.status, head_request);
        let headers = response_headers(shape.status, &shape.headers);
        let end_now = forbidden || (body.is_empty() && shape.trailers.is_empty());
        if !send_head(conn, i, &headers, end_now) {
            // `send_head` reset the stream; the RST_STREAM is in the core's
            // output and still has to reach the peer.
            flush(conn);
            return;
        }
        if end_now {
            conn.streams[i].local_end = true;
            finish_stream(conn, h2_id);
            // The HEADERS frame is the whole response. Without this the frame
            // sits in `core.output()` and a 204 or a HEAD never answers.
            flush(conn);
            return;
        }
        let stream = &mut conn.streams[i];
        stream.outbox = body.into();
        stream.outbox_end = true;
        stream.send_trailers = trailer_fields(&shape.trailers);
        pump_stream(conn, i);
        flush(conn);
    });
}

/// A 1xx head, which no head may precede; whether it was sent.
pub(crate) fn send_informational(
    target: Target,
    h2_id: u32,
    status: u16,
    headers: &[(String, String)],
) -> bool {
    let sent = super::conn::with_owned(target, |conn| {
        let i = index_of(conn, h2_id).filter(|i| !conn.streams[*i].headers_sent)?;
        let id = conn.streams[i].h2_id;
        let headers = response_headers(status, headers);
        conn.core.as_mut()?.send_headers(id, &headers, false).ok()?;
        flush(conn);
        Some(())
    });
    sent.flatten().is_some()
}

/// `stream.additionalHeaders()`: any block of 1xx headers. One without a status
/// ends the stream here, as the peer would answer it.
pub(crate) fn send_info(target: Target, h2_id: u32, headers: Vec<Header>) {
    super::conn::with_owned(target, |conn| {
        let Some(core) = conn.core.as_mut() else {
            return;
        };
        if core.send_headers(h2_id, &headers, false).is_err() {
            let _ = core.reset(h2_id, PROTOCOL_ERROR);
            on_reset(conn, h2_id, PROTOCOL_ERROR);
        }
        flush(conn);
    });
}

/// `res.flushHeaders()` / the first `res.write(...)`: send the head now, or
/// with what the caller flushes next (`defer_head`).
pub(crate) fn h2_begin_stream(
    conn_id: impl Into<Target>,
    h2_id: u32,
    shape: ResponseShape,
    defer_head: bool,
) -> bool {
    let conn_id = conn_id.into();
    with_ending(conn_id, |conn| {
        let Some(i) = index_of(conn, h2_id) else {
            return false;
        };
        let head_request = conn.streams[i].no_body;
        let forbidden = body_forbidden(shape.status, head_request);
        // A streaming response has no known length unless the handler set one.
        let headers = response_headers(shape.status, &shape.headers);
        if !send_head(conn, i, &headers, forbidden) {
            flush(conn);
            return false;
        }
        if forbidden {
            conn.streams[i].local_end = true;
            finish_stream(conn, h2_id);
        }
        // No body follows a head that ended the stream.
        if forbidden || !defer_head {
            flush(conn);
        }
        true
    })
    .unwrap_or(false)
}

/// A streaming `res.write(chunk)`. `None` means the stream is gone;
/// `Some(false)` means the bytes were accepted with backpressure.
pub(crate) fn h2_send_body(conn_id: impl Into<Target>, h2_id: u32, bytes: &[u8]) -> Option<bool> {
    let conn_id = conn_id.into();
    super::conn::with_owned(conn_id, |conn| {
        let i = index_of(conn, h2_id)?;
        if conn.streams[i].no_body {
            return Some(true);
        }
        conn.streams[i].outbox.push(bytes);
        pump_stream(conn, i);
        flush(conn);
        let below = writable_below_watermark(conn, h2_id);
        if let Some(i) = index_of(conn, h2_id).filter(|_| conn.role == Role::Client) {
            conn.streams[i].blocked |= !below;
        }
        Some(below)
    })
    .flatten()
}

/// The last piece of a body leaves with the end that follows it.
pub(crate) fn h2_hold_body(conn_id: impl Into<Target>, h2_id: u32, bytes: Vec<u8>) {
    super::conn::with_owned(conn_id, |conn| {
        let Some(i) = index_of(conn, h2_id).filter(|i| !conn.streams[*i].no_body) else {
            return;
        };
        let outbox = &mut conn.streams[i].outbox;
        if outbox.is_empty() {
            *outbox = bytes.into();
        } else {
            outbox.push(&bytes);
        }
    });
}

/// A streaming `res.end()`: close the body framing and finish the stream.
pub(crate) fn h2_finish_body(
    conn_id: impl Into<Target>,
    h2_id: u32,
    trailers: &[(String, String)],
) {
    let conn_id = conn_id.into();
    with_ending(conn_id, |conn| {
        let Some(i) = index_of(conn, h2_id) else {
            return;
        };
        conn.streams[i].outbox_end = true;
        // Those of `sendTrailers()` are set on their own.
        if !conn.streams[i].awaits_trailers {
            conn.streams[i].send_trailers = trailer_fields(trailers);
        }
        pump_stream(conn, i);
        open_pending(conn);
        flush(conn);
    });
}

fn trailer_fields(trailers: &[(String, String)]) -> Vec<Header> {
    let field = |(name, value): &(String, String)| {
        let value = crate::latin1::encode_h2_field(name, value)?;
        Some(Header::new(&name.to_ascii_lowercase(), value))
    };
    trailers.iter().filter_map(field).collect()
}

/// The body of `h2_id` ends only with [`release_trailers`].
pub(crate) fn await_trailers(target: Target, h2_id: u32) {
    super::conn::with_owned(target, |conn| {
        if let Some(i) = index_of(conn, h2_id) {
            conn.streams[i].awaits_trailers = true;
        }
    });
}

pub(crate) fn set_trailers(target: Target, h2_id: u32, trailers: Vec<Header>) {
    super::conn::with_owned(target, |conn| {
        if let Some(i) = index_of(conn, h2_id) {
            conn.streams[i].send_trailers = trailers;
        }
    });
}

/// End the body of `h2_id` with its trailers. As in Node, a block without
/// fields is an empty DATA frame.
pub(crate) fn release_trailers(target: Target, h2_id: u32) {
    with_ending(target, |conn| {
        let Some(i) = index_of(conn, h2_id) else {
            return;
        };
        conn.streams[i].awaits_trailers = false;
        pump_stream(conn, i);
        open_pending(conn);
        flush(conn);
    });
}

/// `res.destroy()` / `stream.close(code)` — one stream, not the connection.
pub(crate) fn destroy_stream(conn_id: impl Into<Target>, h2_id: u32, code: u32) {
    let conn_id = conn_id.into();
    with_ending(conn_id, |conn| {
        if index_of(conn, h2_id).is_none() {
            return;
        }
        let pending = index_of(conn, h2_id).is_some_and(|i| conn.streams[i].pending_head.is_some());
        if let Some(core) = conn.core.as_mut().filter(|_| !pending) {
            let _ = core.reset(h2_id, code);
        }
        terminate(conn, h2_id, false);
        open_pending(conn);
        flush(conn);
    });
}

fn send_head(conn: &mut H2Conn, i: usize, headers: &[Header], end_stream: bool) -> bool {
    if conn.streams[i].headers_sent {
        return true;
    }
    let h2_id = conn.streams[i].h2_id;
    let sent = match conn.core.as_mut() {
        Some(core) => core.send_headers(h2_id, headers, end_stream),
        None => return false,
    };
    match sent {
        Ok(()) => {
            conn.streams[i].headers_sent = true;
            conn.streams[i].local_end = end_stream;
            true
        }
        Err(_) => {
            // A malformed header block is this stream's problem, not the
            // connection's: reset it and leave the siblings running.
            if let Some(core) = conn.core.as_mut() {
                let _ = core.reset(h2_id, INTERNAL_ERROR);
            }
            terminate(conn, h2_id, true);
            false
        }
    }
}

/// Push as much of every stream's outbox as the peer's windows allow.
///
/// `send_data` accepts at most one frame's worth and returns zero on a stall,
/// so this loops per stream until it stops making progress — a single call per
/// event would move one 16 KiB frame per round trip.
pub(crate) fn pump_outbox(conn: &mut H2Conn) {
    pump_streams(conn, 0..conn.streams.len());
}

/// The same for the stream at `i` alone, which has something new to send.
pub(super) fn pump_stream(conn: &mut H2Conn, i: usize) {
    pump_streams(conn, i..i + 1);
}

fn pump_streams(conn: &mut H2Conn, range: std::ops::Range<usize>) {
    let mut finished: Vec<u32> = Vec::new();
    let mut refused: Vec<u32> = Vec::new();
    for i in range {
        let h2_id = conn.streams[i].h2_id;
        if !conn.streams[i].headers_sent || conn.streams[i].local_end {
            continue;
        }
        // Dropped from the outbox at once, not a frame at a time.
        let mut sent = 0;
        loop {
            let (end, remaining) = {
                let s = &conn.streams[i];
                (s.outbox_end && !s.awaits_trailers, s.outbox.len() - sent)
            };
            if remaining == 0 && !end {
                break;
            }
            // Trailers replace END_STREAM on the body's last frame.
            let end_with_data = end && conn.streams[i].send_trailers.is_empty();
            let accepted = {
                let H2Conn { core, streams, .. } = &mut *conn;
                let Some(core) = core.as_mut() else { break };
                match core.send_data(h2_id, &streams[i].outbox[sent..], end_with_data) {
                    Ok(n) => n,
                    Err(_) => {
                        refused.push(h2_id);
                        break;
                    }
                }
            };
            sent += accepted;
            let drained = conn.streams[i].outbox.len() == sent;
            if drained && end {
                if end_with_data {
                    conn.streams[i].local_end = true;
                } else {
                    let H2Conn { core, streams, .. } = &mut *conn;
                    let Some(core) = core.as_mut() else {
                        break;
                    };
                    let trailers = &streams[i].send_trailers;
                    if core.send_headers(h2_id, trailers, true).is_err() {
                        refused.push(h2_id);
                        break;
                    }
                    conn.streams[i].local_end = true;
                }
                finished.push(h2_id);
                break;
            }
            if accepted == 0 {
                // Flow-control stall: the rest waits for a WINDOW_UPDATE.
                break;
            }
        }
        let stream = &mut conn.streams[i];
        stream.outbox.consume(sent);
        stream.sent += sent as u64;
        let waits = stream.outbox.len();
        let before = std::mem::replace(&mut stream.counted, waits);
        conn.budget.memory.wait(before, waits);
        if stream.awaits_trailers && stream.outbox_end && refused.last() != Some(&h2_id) {
            let left = stream.outbox.is_empty();
            stream.stalled |= !left;
            if left && !std::mem::replace(&mut stream.trailers_asked, true) {
                crate::server::http2_server::push_h2_event(
                    Http2PendingEvent::StreamWantsTrailers {
                        stream_handle: stream.handle,
                        stalled: stream.stalled,
                    },
                );
            }
        }
        let mut heard = stream.outbox.is_empty();
        while stream
            .unsent_writes
            .front()
            .is_some_and(|end| *end <= stream.sent)
        {
            stream.unsent_writes.pop_front();
            heard = true;
        }
        if heard && std::mem::take(&mut stream.owes_sent) {
            crate::server::http2_server::push_h2_event(Http2PendingEvent::StreamWritten {
                stream_handle: stream.handle,
            });
        }
    }
    for h2_id in finished {
        finish_stream(conn, h2_id);
    }
    // The body contradicts its content-length, which the peer would answer
    // with this reset, or the trailers are malformed.
    for h2_id in refused {
        if let Some(core) = conn.core.as_mut() {
            let _ = core.reset(h2_id, PROTOCOL_ERROR);
        }
        match conn.role {
            Role::Client => on_reset(conn, h2_id, PROTOCOL_ERROR),
            Role::Server => terminate(conn, h2_id, true),
        }
    }
}

/// The response is fully written. If the peer has also finished, retire the
/// record; otherwise leave it so inbound DATA still has somewhere to land.
fn finish_stream(conn: &mut H2Conn, h2_id: u32) {
    let Some(i) = index_of(conn, h2_id) else {
        return;
    };
    if !conn.streams[i].local_end {
        return;
    }
    if conn.streams[i].handed_out && (conn.role == Role::Client || !conn.streams[i].remote_end) {
        crate::server::http2_server::push_h2_event(Http2PendingEvent::StreamSent {
            stream_handle: conn.streams[i].handle,
        });
    }
    // Only when the peer has finished too. Retiring a half-closed(local)
    // stream would drop the record its inbound DATA has to land on, and the
    // bytes would be released as an orphan and thrown away.
    if conn.streams[i].remote_end {
        retire(conn, h2_id);
    }
}

/// `res.write()`'s boolean and `res.writableNeedDrain`.
///
/// Two quantities matter and both are real backpressure: bytes this stream is
/// holding because the peer's window is shut, and bytes the transport has
/// queued but not yet sent.
pub(crate) fn writable_below_watermark(conn: &H2Conn, h2_id: u32) -> bool {
    let stalled = index_of(conn, h2_id)
        .map(|i| conn.streams[i].outbox.len())
        .unwrap_or(0);
    let staged: usize = conn.wire.iter().map(Vec::len).sum();
    let queued = if conn.role == Role::Server {
        staged
    } else {
        tl::queued_bytes(conn.id)
    };
    stalled + queued <= HIGH_WATER_MARK
}

/// `with_owned` for an `f` that can end a stream: a connection that was asked to
/// close may then be drained. It looks the connection up once, which each
/// response pays.
fn with_ending<R>(conn_id: Target, f: impl FnOnce(&mut H2Conn) -> R) -> Option<R> {
    let (result, drained) = super::conn::with_owned(conn_id, |conn| {
        let result = f(conn);
        let drained = super::conn::is_drained(conn);
        if drained {
            super::conn::say_farewell(conn);
        }
        (result, drained)
    })?;
    if drained {
        super::conn::graceful_close(conn_id);
    }
    Some(result)
}

/// After a stream ends, a connection that was asked to close may now be drained.
pub(super) fn maybe_drain(conn_id: impl Into<Target>) {
    let conn_id = conn_id.into();
    let drained = super::conn::peek(conn_id, super::conn::is_drained);
    if drained == Some(true) {
        super::conn::graceful_close(conn_id);
    }
}

// ── Outbound: the client request path ───────────────────────────────────────

/// `session.request(headers)`: the new stream's id. The caller flushes a head
/// that does not end the stream. The id is a placeholder
/// while the transport or the peer's stream limit makes it wait. `None` when
/// the session has no transport.
pub(crate) fn request(
    target: Target,
    stream_handle: i64,
    headers: Vec<Header>,
    end_stream: bool,
) -> Option<u32> {
    super::conn::with_owned(target, |conn| {
        conn.last_pending = conn.last_pending.wrapping_add(1) & !PENDING_ID;
        let mut stream = H2Stream::new(PENDING_ID | conn.last_pending);
        stream.handle = stream_handle;
        stream.handed_out = true;
        stream.pending_head = Some((headers, end_stream));
        let placeholder = stream.h2_id;
        conn.streams.push(stream);
        open_pending(conn);
        // The head of a request with a body leaves with what the program sends
        // in this turn, so that the peer reads both at once.
        if end_stream {
            flush(conn);
        }
        let opened = conn.streams.iter().find(|s| s.handle == stream_handle);
        opened.map_or(placeholder, |s| s.h2_id)
    })
}

/// Open the streams that wait, oldest first, as far as the peer allows, and
/// then send the GOAWAY of a `session.close()` that waited for them.
pub(crate) fn open_pending(conn: &mut H2Conn) {
    if conn.role != Role::Client || !super::conn::transport_ready(conn) {
        return;
    }
    let mut opened = false;
    while let Some(i) = conn.streams.iter().position(|s| s.pending_head.is_some()) {
        let conn_id = conn.id;
        let H2Conn {
            core,
            streams,
            last_own,
            ..
        } = &mut *conn;
        let (Some(core), Some((headers, end_stream))) = (core, &streams[i].pending_head) else {
            return;
        };
        let end_stream = *end_stream;
        match core.open(headers, end_stream) {
            Ok(h2_id) => {
                let stream = &mut streams[i];
                *last_own = h2_id;
                stream.h2_id = h2_id;
                stream.pending_head = None;
                stream.headers_sent = true;
                stream.local_end = end_stream;
                if let Some(code) = crate::server::http2_server::bind_turnloop_stream_id(
                    stream.handle,
                    conn_id,
                    h2_id,
                ) {
                    let _ = core.reset(h2_id, code);
                    terminate(conn, h2_id, false);
                }
                opened = true;
            }
            Err(error) if error.code == "REFUSED_STREAM" => break,
            // The peer's GOAWAY came first.
            Err(_) => cancel_pending(conn, i, None),
        }
    }
    if opened {
        pump_outbox(conn);
    }
    if conn.shutdown_due && !conn.streams.iter().any(|s| s.pending_head.is_some()) {
        conn.shutdown_due = false;
        if let Some(core) = conn.core.as_mut() {
            let _ = core.shutdown();
        }
        conn.said_goodbye = true;
        conn.draining = true;
    }
}

/// Drop a stream that never opened: Node's `ERR_HTTP2_STREAM_CANCEL`, naming
/// what kept it from opening.
fn cancel_pending(conn: &mut H2Conn, i: usize, cause: Option<&str>) {
    let stream = conn.streams.remove(i);
    crate::server::http2_server::push_h2_event(Http2PendingEvent::ClientStreamCancel {
        stream_handle: stream.handle,
        cause: cause.map(str::to_string),
    });
}

/// The transport is gone before these streams opened.
pub(crate) fn cancel_all_pending(conn: &mut H2Conn, cause: Option<&str>) {
    while let Some(i) = conn.streams.iter().position(|s| s.pending_head.is_some()) {
        cancel_pending(conn, i, cause);
    }
}

/// Tell each client stream that a write filled whether it may write again.
pub(crate) fn announce_drains(conn: &mut H2Conn) {
    for i in 0..conn.streams.len() {
        let (h2_id, handle) = (conn.streams[i].h2_id, conn.streams[i].handle);
        if conn.streams[i].blocked && writable_below_watermark(conn, h2_id) {
            conn.streams[i].blocked = false;
            crate::server::http2_server::push_h2_event(Http2PendingEvent::ClientDrain {
                stream_handle: handle,
            });
        }
    }
}

/// Other streams filled the connection before the program heard of the drain:
/// the stream waits for the next one.
pub(crate) fn await_drain(target: Target, h2_id: u32) {
    super::conn::with_owned(target, |conn| {
        if let Some(i) = index_of(conn, h2_id) {
            conn.streams[i].blocked = true;
        }
    });
}

/// `session.close()` — Node's graceful GOAWAY.
pub(crate) fn session_close(conn_id: impl Into<Target>) {
    let conn_id = conn_id.into();
    let drained = super::conn::with_owned(conn_id, |conn| {
        if !super::conn::transport_ready(conn) {
            // A `close()` on a session that is still connecting: the GOAWAY
            // goes out with the rest of the queued control frames.
            conn.pending_controls
                .push(super::conn::PendingControl::Close);
            return false;
        }
        if conn.role == Role::Client {
            conn.shutdown_due = true;
            open_pending(conn);
        } else {
            if let Some(core) = conn.core.as_mut() {
                let _ = core.shutdown();
            }
            conn.said_goodbye = true;
            conn.draining = true;
        }
        flush(conn);
        super::conn::is_drained(conn)
    });
    if drained == Some(true) {
        super::conn::graceful_close(conn_id);
    }
}
