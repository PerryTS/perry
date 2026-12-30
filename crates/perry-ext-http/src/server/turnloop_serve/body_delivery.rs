//! From a connection's [`BodyFeed`] to the request it belongs to.

use super::*;

/// The key of the socket's edge to the request its [`BodyFeed`] pushes to.
pub(super) const INCOMING_KEY: &str = "httpIncoming";

/// The undecoded bytes a connection holds while a request is being answered
/// before the socket stops reading: what a client sends behind that request
/// waits in the kernel and with the client.
pub(super) const INPUT_HIGH_WATER: usize = 64 * 1024;

impl Conn {
    /// Whether `input` is at its high-water mark while a request is being
    /// answered: nothing decodes it until that exchange ends.
    pub(super) fn input_full(&self) -> bool {
        let body_open = self.feed.as_ref().is_some_and(|feed| !feed.ended);
        self.paused && !body_open && !self.websocket && self.input.len() >= INPUT_HIGH_WATER
    }

    /// The next request needs no more room than the first.
    pub(super) fn shrink_input(&mut self) {
        if self.input.is_empty() && self.input.capacity() > INPUT_HIGH_WATER {
            self.input = Vec::new();
        }
    }
}

/// What a decode pass left for the pump and for the socket's read.
pub(super) fn settle_turn(
    id: &RootedSocket,
    server: ServerOwner,
    feed: Option<(bool, bool)>,
    input_due: bool,
) {
    if let Some((work, stop)) = feed {
        note_body(id, server, work, stop);
    }
    if input_due {
        settle_input(id);
    }
}

/// After a decode pass with a feed: hand decoded body bytes to the pump
/// (`work`), and stop the socket's read while the feed is full (`stop`).
fn note_body(id: &RootedSocket, server: ServerOwner, work: bool, stop: bool) {
    if stop {
        set_reading(id, false);
    }
    if work {
        let address = server.address();
        with_base_server_mut(address, |s| s.body_ready = true);
        if crate::server::http_server::object::state(address).is_some() {
            crate::server::http_server::exchanges::schedule(
                crate::server::http_server::object::value(address),
            );
        }
    }
}

/// Stop or restart the socket's read on behalf of its feed. A refused stop
/// leaves the read running; a refused restart destroys the connection, as
/// node's `tryReadStart` does, because nothing else would restart it.
pub(super) fn set_reading(id: &RootedSocket, reading: bool) {
    let due = with_conn(id, |c| match c.feed.as_ref() {
        Some(feed) => feed.read_stopped == reading,
        // A feed that ended restarts a read it had stopped.
        None => reading,
    })
    .unwrap_or(false);
    if !due {
        return;
    }
    // While `input` holds the read stopped, only the feed's own wish changes.
    let held = with_conn(id, |c| c.input_stopped).unwrap_or(false);
    if held || unsafe { id.with_native_io(|io| io.set_reading(reading)) } == Some(true) {
        with_conn(id, |c| {
            if let Some(feed) = c.feed.as_mut() {
                feed.set_read_stopped(!reading);
            }
        });
    } else if reading {
        destroy_connection(id);
    }
}

/// Stop the socket's read while `input` is full, or restart it once it is not
/// (node pauses a socket whose pipelined requests get ahead of its responses).
/// A read the feed stopped stays stopped until the feed restarts it.
pub(super) fn settle_input(id: &RootedSocket) {
    let due = with_conn(id, |c| {
        let stop = c.input_full();
        let feed_stopped = c.feed.as_ref().is_some_and(|feed| feed.read_stopped);
        (stop != c.input_stopped && !c.closing && !c.destroyed).then_some((stop, feed_stopped))
    })
    .flatten();
    if let Some((stop, feed_stopped)) = due {
        hold_input(id, stop, feed_stopped);
    }
}

/// Restart a read `input` stopped, whatever `input` still holds: the
/// connection leaves HTTP, and its new owner takes the bytes.
pub(super) fn release_input(id: &RootedSocket) {
    if with_conn(id, |c| c.input_stopped) == Some(true) {
        hold_input(id, false, false);
    }
}

/// A refused stop leaves the read running, and the next bytes ask again. A
/// refused restart destroys the connection, as in [`set_reading`].
fn hold_input(id: &RootedSocket, stop: bool, feed_stopped: bool) {
    if feed_stopped || unsafe { id.with_native_io(|io| io.set_reading(!stop)) } == Some(true) {
        with_conn(id, |c| c.input_stopped = stop);
    } else if !stop && with_conn(id, |c| !c.closing) == Some(true) {
        destroy_connection(id);
    }
}

/// Push every connection's decoded body bytes to its request (the pump, after
/// its requests have been dispatched). Returns how many were pushed.
pub(crate) fn flush_bodies(server_handle: i64) -> i32 {
    let due =
        with_base_server_mut(server_handle, |s| std::mem::take(&mut s.body_ready)).unwrap_or(false);
    if !due {
        return 0;
    }
    let mut count = 0;
    with_connections(server_handle, |id| count += i32::from(flush_body(id)));
    count
}

/// [`flush_body`], when the feed of `id` pushes to `req`.
pub(crate) fn flush_body_of(id: &RootedSocket, req: f64) {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(id.value()));
    if net::own_get(state.get(), INCOMING_KEY).to_bits() == req.to_bits() {
        flush_body(id);
    }
}

/// Push the feed's bytes, and its end, to the request it belongs to: node's
/// `parserOnBody`, with `readStop` while the request's buffer is full.
/// Runs JS. Returns whether anything was pushed.
fn flush_body(id: &RootedSocket) -> bool {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(id.value()));
    let req = scope.root_nanbox(net::own_get(state.get(), INCOMING_KEY));
    let handle = crate::server::http_server::object_handle(req.get());
    let Some((pending, stop, server)) = with_conn(id, |c| {
        c.feed.as_ref().map(|f| {
            (
                !f.bytes.is_empty() || f.ended,
                !f.read_stopped && f.bytes.len() >= FEED_HIGH_WATER,
                c.server,
            )
        })
    })
    .flatten() else {
        return false;
    };
    if !pending || !JsValue::from_bits(req.get().to_bits()).is_pointer() {
        return false;
    }
    if !crate::server::request_payload::takes_body(handle) {
        // Its handler has not run yet: keep the bytes for the next pump.
        note_body(id, server, true, stop);
        return false;
    }
    let Some((bytes, trailers, ended)) = with_conn(id, |c| {
        let take = |f: &mut BodyFeed| {
            let bytes = std::mem::take(&mut f.bytes);
            (bytes, std::mem::take(&mut f.trailers), f.ended)
        };
        c.feed.as_mut().map(take)
    })
    .flatten() else {
        return false;
    };
    let end = ended.then_some(&trailers[..]);
    let wants = crate::server::request_payload::push_body(handle, &bytes, end, Some(id));
    if ended {
        // The `'end'` listeners answer before a deferred EOF closes the
        // connection, as they do after node's `kOnMessageComplete`.
        unsafe { crate::server::types::js_promise_run_microtasks_await_loop() };
        end_feed(id, state.get());
    } else {
        set_reading(id, wants);
    }
    true
}

/// node's `_read` -> `readStart(socket)`: the request wants more body.
pub(crate) fn resume_body(socket: f64) {
    if !JsValue::from_bits(socket.to_bits()).is_pointer() {
        return;
    }
    if READS_STOPPED.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }
    let id = RootedSocket::new(socket);
    let stalled = with_conn(&id, |c| {
        c.feed
            .as_ref()
            .is_some_and(|f| f.read_stopped && f.bytes.len() < FEED_HIGH_WATER)
    })
    .unwrap_or(false);
    if stalled {
        set_reading(&id, true);
    }
}

/// The body has reached its request. Release the edge, and decode the next
/// request if the response already finished and kept the connection.
fn end_feed(id: &RootedSocket, state: f64) {
    let Some(feed) = with_conn(id, |c| c.feed.take()).flatten() else {
        return;
    };
    net::own_set(
        state,
        INCOMING_KEY,
        f64::from_bits(JsValue::UNDEFINED.bits()),
    );
    if feed.read_stopped {
        set_reading(id, true);
    }
    // Still answering: `complete_response` decides. Already closing: it did.
    let waiting = with_conn(id, |c| c.active.is_none() && !c.closing).unwrap_or(false);
    if !waiting || feed.reuse.is_none() {
        return;
    }
    let decision = with_conn(id, |c| {
        c.paused = false;
        let reuse = !c.read_eof && c.decoder.reset().is_ok();
        reuse.then(|| {
            // The limit stays set: a request behind the body then gets the
            // server's timeout again (`inactivity::begin`).
            c.clock = Clock::KeepAlive(Instant::now());
            // A pipelined request may already be buffered.
            decode_turn(c)
        })
    });
    match decision {
        Some(Some(turn)) => {
            decode_after(id, Some(turn));
            inactivity::renew_idle_close(id);
        }
        Some(None) => finish_and_close(id),
        None => {}
    }
}
