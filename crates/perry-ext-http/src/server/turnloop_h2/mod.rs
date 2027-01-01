//! HTTP/2 protocol framing over the agent's own loop.
//!
//! Server connections are ordinary net.Socket objects from accept onward.
//! The Socket's ordinary `h2` JS edge owns a separate pure Rust codec payload;
//! the logical HTTP/2 session retains its public Socket. An ALPN handoff to
//! HTTP/1 replaces the codec and stores the new route on the existing core,
//! preserving its cell, driver handle and pending read.
//!
//! HTTP/2 clients use only their own ids and stay in phase C. Their existing
//! transport table and id sink use slot 18; server codecs use link slot 15.
//! Protocol output is copied out of a server codec before any transport call
//! or JS callback. Decoded requests and session events use the existing pumps.

use perry_ffi::turnloop_net as tl;

pub(crate) mod budget;
pub(crate) mod conn;
pub(crate) mod control;
pub(crate) mod file_body;
mod native_server;
pub(crate) mod stream;
pub(crate) mod target;
pub(crate) mod window;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

pub(crate) use conn::{ClientOptions, ClientTls, connect_client};
pub(crate) use native_server::{hand_over, listen, serves, set_idle_timeout};
pub(crate) use stream::{
    destroy_stream, forget_request, h2_begin_stream, h2_finish_body, h2_hold_body, h2_send_body,
    h2_send_response, has_stream,
};

/// The phase-C client completion slot; server codecs have a link sink.
/// It is id-routed, so it may sit above the 16 link-route slots, which are
/// all claimed.
pub(crate) const SUBSYSTEM: u8 = 16;

/// Whether HTTP/2 on turnloop is available to a server or session created
/// *now, on this thread*.
///
/// Deliberately not cached, for P5's reason: availability is a property of the
/// calling agent, and caching a loop-less agent's "no" would strand the others.
pub(crate) fn enabled() -> bool {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        extern "C" fn sink(event: *const tl::NetCompletion) {
            if !event.is_null() {
                conn::intercept(unsafe { &*event });
            }
        }
        extern "C" fn alloc() -> i64 {
            next_id()
        }
        assert!(
            tl::register_sink(SUBSYSTEM, sink, alloc),
            "HTTP2 client sink registration refused"
        );
    });
    perry_ext_net::native_transport::enabled() && tl::available(SUBSYSTEM)
}

/// Ids come from P5's domain: the runtime keys its `Entry` map by this id
/// across every subsystem, so the two must not collide, and sharing the sink
/// slot means sharing the numeric domain is the simplest way to guarantee it.
pub(crate) fn next_id() -> i64 {
    super::turnloop_serve::next_id()
}

// ── The request queue ───────────────────────────────────────────────────────

/// Requests decoded and waiting for the main-thread pump wait on their server
/// (`HttpServer::pending`), the same queue P5 fills and the same pump drains:
/// the struct already carries `h2_stream_handle` / `h2_stream_headers`,
/// because the hyper HTTP/2 path used them for the `'stream'` event.
pub(crate) fn take_pending(
    server_handle: i64,
) -> Option<crate::server::http_server::HttpPendingRequest> {
    crate::server::http_server::take_server_pending(server_handle)
}

pub(crate) fn queue_pending(request: crate::server::http_server::HttpPendingRequest) {
    crate::server::http_server::queue_server_pending(request);
}

/// Whether any turnloop HTTP/2 work is outstanding, so the pump keeps the
/// process alive while a session is live or a request is queued.
pub(crate) fn has_pending() -> bool {
    crate::server::http_server::any_owned_server(|s| !s.pending.is_empty())
}

/// Hold the end of `session`'s connection until every request queued on its
/// server has run its handler; false when none waits. Node runs a request's
/// handler while it reads the request, before it reads the end behind it.
fn defer_end(server_handle: i64, session: i64) -> bool {
    crate::server::http_server::with_base_server_mut(server_handle, |s| {
        let waits = !s.pending.is_empty();
        if waits {
            s.ended_sessions.push(session);
        }
        waits
    })
    .unwrap_or(false)
}

/// End the sessions [`defer_end`] held for `server_handle`, once its queue is
/// empty. What a handler has written is on the socket, ahead of its shutdown;
/// a request without a complete answer is aborted.
pub(crate) fn settle_ended_sessions(server_handle: i64) {
    let ended = crate::server::http_server::with_base_server_mut(server_handle, |s| {
        if s.pending.is_empty() {
            std::mem::take(&mut s.ended_sessions)
        } else {
            Vec::new()
        }
    })
    .unwrap_or_default();
    for session in ended {
        conn::end_session(target::Target::Session(session));
    }
}
