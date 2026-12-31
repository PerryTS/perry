//! Writes of a connection: what cannot be written ends it.
use super::{Active, RootedSocket, destroy_connection, http1, latin1, net};

pub(super) fn write_raw(conn_id: &RootedSocket, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    if conn_id
        .write(bytes, 0)
        .is_some_and(|result| result.is_err())
    {
        destroy_connection(conn_id)
    }
}

/// [`write_raw`] that registers the callback `notify` builds for these bytes.
/// Returns false, without calling `notify`, when there is no live connection to
/// write to, no `notify`, or nothing to wait for.
pub(super) fn write_raw_notified(
    conn_id: &RootedSocket,
    bytes: &[u8],
    notify: Option<&mut dyn FnMut() -> f64>,
) -> bool {
    write_two_notified(conn_id, &[], bytes, notify)
}

/// [`write_raw_notified`] of `head` and `bytes` behind it as one write.
pub(super) fn write_two_notified(
    conn_id: &RootedSocket,
    head: &[u8],
    bytes: &[u8],
    notify: Option<&mut dyn FnMut() -> f64>,
) -> bool {
    let empty = head.is_empty() && bytes.is_empty();
    // An empty write waits for the ones ahead of it, and is done without any.
    let armed =
        notify.is_some() && conn_id.is_current() && !(empty && !net::writes_ahead(conn_id.value()));
    let user = match notify {
        Some(notify) if armed => net::write_callback(conn_id.value(), notify()),
        Some(_) => return false,
        None if empty => return false,
        None => 0,
    };
    write_two(conn_id, head, bytes, user);
    armed
}

pub(super) fn write_two(conn_id: &RootedSocket, head: &[u8], bytes: &[u8], user: u64) {
    if conn_id
        .write_two(head, bytes, user)
        .is_some_and(|result| result.is_err())
    {
        destroy_connection(conn_id)
    }
}

/// Run the closure `callback` on the next tick, with no error to report.
pub(super) fn call_on_next_tick(callback: f64) {
    unsafe extern "C" {
        fn js_queue_next_tick(callback: i64);
    }
    // SAFETY: the caller's closure, stored before anything can allocate.
    unsafe { js_queue_next_tick((callback.to_bits() & crate::server::types::PTR_MASK) as i64) };
}

/// What ends a streamed body: an unsent head, the last chunk, and the end
/// marker with the trailers.
pub(super) fn end_of_body(
    active: &mut Active,
    last: &[u8],
    trailers: &[(String, String)],
) -> Vec<u8> {
    let mut out = std::mem::take(&mut active.pending_head);
    let Some(encoder) = active.encoder.as_mut() else {
        return out;
    };
    if !last.is_empty() {
        out.reserve(last.len() + 32);
        let _ = encoder.body(last, &mut out);
    }
    let headers: Vec<http1::Header> = trailers
        .iter()
        .map(|(name, value)| http1::Header {
            name: name.clone(),
            value: latin1::encode_field(value),
        })
        .collect();
    let _ = encoder.finish(&headers, &mut out);
    out
}
