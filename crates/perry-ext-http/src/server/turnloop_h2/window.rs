//! When the peer hears that it may send more.
//!
//! As nghttp2 does, a connection or a stream sends one WINDOW_UPDATE once about
//! half its window is due, and not one for each DATA frame. Every update passes
//! [`give_back`], also those that the core queues itself.

use turnloop_http::http2;

use super::conn::{H2Conn, RST_STREAM_LEN, flush, stage, take_back};
use super::stream;

/// The first window of a connection, which no SETTINGS changes.
const CONNECTION_WINDOW: u32 = 65_535;

/// nghttp2's texts for an update that ends the session.
pub(super) const ZERO: &str = "WINDOW_UPDATE: window_size_increment == 0";
pub(super) const OVERFLOW: &str = "WINDOW_UPDATE: window size overflow";

#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    /// The window of the connection, as `setLocalWindowSize()` set it.
    size: u32,
    /// What the peer may send above `size`: a window only gets smaller by what
    /// it does not have back.
    above: u32,
    /// What the peer may have back of the connection's window and has not heard
    /// of.
    due: u32,
    /// The stream window of the last SETTINGS that named one. A threshold above
    /// the window of the peer would stop it for good.
    told: Option<u32>,
    /// The stream of a [`refuse_update`], which the core no longer names.
    pub(super) wronged: Option<u32>,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            size: CONNECTION_WINDOW,
            above: 0,
            due: 0,
            told: None,
            wronged: None,
        }
    }
}

/// What `session.state` tells of the connection's window.
pub(crate) struct State {
    pub(crate) size: u32,
    /// What arrived, and the peer has not back.
    pub(crate) received: u32,
    /// What the peer may send.
    pub(crate) left: u32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            size: CONNECTION_WINDOW,
            received: 0,
            left: CONNECTION_WINDOW,
        }
    }
}

pub(crate) fn state(conn: &H2Conn) -> State {
    let received = conn.window.due.saturating_add(kept(conn));
    State {
        size: conn.window.size,
        received,
        left: (conn.window.size + conn.window.above).saturating_sub(received),
    }
}

/// `session.setLocalWindowSize(size)`, with `size` below 2^31.
pub(crate) fn resize(conn: &mut H2Conn, size: u32) {
    let window = &mut conn.window;
    let more = size.saturating_sub(window.size);
    let less = window.size.saturating_sub(size);
    window.size = size;
    let known = more.min(window.above);
    window.above -= known;
    let taken = less.min(window.due);
    window.due -= taken;
    window.above += less - taken;
    update(conn, 0, more - known);
    give_back(conn, 0, 0);
    flush(conn);
}

/// A SETTINGS frame named `window` for every stream. What a stream read under a
/// larger one may be more than half of it.
pub(super) fn tell(conn: &mut H2Conn, window: u32) {
    conn.window.told = Some(window);
    let due = conn.streams.iter().filter(|s| s.due > 0 && !s.remote_end);
    for h2_id in due.map(|s| s.h2_id).collect::<Vec<_>>() {
        give_back(conn, h2_id, 0);
    }
    flush(conn);
}

/// `n` more bytes of the window of `h2_id`, zero for the connection, are due.
/// What makes that window smaller asks again with no bytes.
pub(super) fn give_back(conn: &mut H2Conn, h2_id: u32, n: u32) {
    let window = match h2_id {
        0 => conn.window.size.saturating_sub(kept(conn)),
        _ => conn
            .window
            .told
            .unwrap_or(conn.settings.initial_window_size),
    };
    let mut n = n;
    let due = if h2_id == 0 {
        let swallowed = n.min(conn.window.above);
        conn.window.above -= swallowed;
        n -= swallowed;
        &mut conn.window.due
    } else if let Some(i) = stream::index_of(conn, h2_id) {
        &mut conn.streams[i].due
    } else {
        return;
    };
    *due = due.saturating_add(n);
    if *due == 0 || *due < window / 2 {
        return;
    }
    let increment = std::mem::take(due);
    update(conn, h2_id, increment);
}

fn update(conn: &mut H2Conn, h2_id: u32, increment: u32) {
    if increment == 0 {
        return;
    }
    let mut frame = Vec::with_capacity(13);
    if http2::encode_frame(8, 0, h2_id, &increment.to_be_bytes(), &mut frame).is_ok() {
        conn.wire.push(frame);
    }
}

/// What unread bodies keep of the connection's window, which the peer cannot
/// use until they are read.
fn kept(conn: &H2Conn) -> u32 {
    let window = conn.settings.initial_window_size as usize;
    match conn.budget.memory.takes_data(window) {
        true => 0,
        false => conn.streams.iter().map(|stream| stream.kept).sum(),
    }
}

/// The stream at `i` holds `n` more bytes of the connection's window.
pub(super) fn keep(conn: &mut H2Conn, i: usize, n: u32) {
    conn.streams[i].kept += n;
    let held = conn.window.due.saturating_add(kept(conn));
    if held > conn.window.size + conn.window.above {
        conn.broken = Some((3, "FLOW_CONTROL_ERROR", ""));
        return;
    }
    // Less of the window is left, so what is due may be half of it now.
    give_back(conn, 0, 0);
}

/// Whether `n` bytes of DATA are this module's to give back, and not the core's.
/// The core has them back at once: its own window never gets larger than the
/// first one.
pub(super) fn is_ours(conn: &mut H2Conn, h2_id: u32, n: u32) -> bool {
    stage(conn);
    let Some(core) = conn.core.as_mut() else {
        return true;
    };
    if n == 0 || core.release_capacity(h2_id, n).is_err() {
        return false;
    }
    let len = core.output().len();
    let _ = core.consume_output(len);
    // Nothing for a stream that the core gave all back for.
    len > 0
}

/// Take the updates out of `frames`, which the core queued: for padding, and
/// for DATA of a stream that is over.
pub(super) fn take_updates(conn: &mut H2Conn, mut frames: Vec<u8>) -> Vec<u8> {
    let (mut at, mut kept) = (0, 0);
    while let Ok(Some(frame)) = http2::decode_frame(&frames[at..], usize::MAX) {
        let end = at + 9 + frame.payload.len();
        if let (8, Ok(increment)) = (frame.kind, frame.payload.try_into()) {
            give_back(conn, frame.stream, u32::from_be_bytes(increment));
        } else {
            if kept < at {
                frames.copy_within(at..end, kept);
            }
            kept += end - at;
        }
        at = end;
    }
    frames.truncate(kept);
    frames
}

/// The peer sent an update of zero or above the largest window. The core resets
/// the stream; nghttp2 ends the session, unless the stream is over.
pub(super) fn refuse_update(conn: &mut H2Conn, h2_id: u32, code: u32) {
    take_back(conn, RST_STREAM_LEN);
    if stream::index_of(conn, h2_id).is_none() {
        return;
    }
    conn.broken = Some(match code {
        1 => (code, "PROTOCOL_ERROR", ZERO),
        _ => (code, "FLOW_CONTROL_ERROR", OVERFLOW),
    });
    conn.window.wronged = Some(h2_id);
}
