// Async responses remain owned by their server until res.end() or transport
// teardown. requestTimeout belongs to incomplete request decoding, never
// response age. The retirement grace below only protects a dropped legacy
// response id from a suspended handler's late write; it starts when that
// response is retired.

use std::time::{Duration, Instant};

use perry_ffi::TransientRootScope;

use super::{
    exchanges, object, object_handle, owned_server_handles, with_base_server, with_base_server_mut,
    HttpPendingRequest,
};
use crate::server::request::{close_incoming_message, retire_incoming_message};
use crate::server::response::{is_legacy_response_handle, response_state};

/// A request whose handler returned before finishing the response. It lives
/// in its server's `in_flight`, whose scanner visits `response`.
pub(crate) struct InFlightRequest {
    /// The request object word (a registry id boxes as a handle).
    pub(crate) request: f64,
    /// The response object word.
    pub(crate) response: f64,
    /// Quarantine duration after a peer/force close with an unfinished
    /// response. It is not an active-response expiration deadline.
    exchange_slot: Option<usize>,
    retire_grace: Duration,
}

#[cfg(test)]
impl InFlightRequest {
    /// A parked exchange holding only its response word.
    pub(crate) fn parked_for_test(response: f64) -> Self {
        Self {
            request: f64::from_bits(crate::server::types::TAG_UNDEFINED),
            response,
            exchange_slot: None,
            retire_grace: Duration::ZERO,
        }
    }
}

impl InFlightRequest {
    pub(super) fn values(&self, owner: f64) -> (f64, f64) {
        self.exchange_slot
            .map(|slot| exchanges::values(owner, slot))
            .unwrap_or((self.request, self.response))
    }

    pub(super) fn release(&self, owner: f64) {
        if let Some(slot) = self.exchange_slot {
            exchanges::release(owner, slot);
        }
    }

    pub(super) fn recycle_deadline(&self) -> Instant {
        Instant::now()
            .checked_add(self.retire_grace)
            .unwrap_or_else(Instant::now)
    }
}

/// True iff `res.end()` has flushed the response (or its state is already
/// gone). A missing state reads as "done" so a stray entry can't wedge the
/// reaper.
pub(crate) fn response_writable_ended(response_handle: i64) -> bool {
    if let Some(ended) = crate::server::response_lean::ended(response_handle) {
        return ended;
    }
    response_state(response_handle)
        .map(|sr| sr.writable_ended)
        .unwrap_or(true)
}

/// Free the per-request request + response handles. Mirrors the tail of
/// the synchronous-handler path in `process_pending`. The response is ended
/// (or about to be, via synthesize), so its id takes the one-tick fast path.
fn finalize_request_handles(request: f64, response: f64) {
    finalize_request_handles_deferred(request, response, None);
}

/// Free the per-request handles. A heap response has no id: closing its
/// payload is its whole teardown, and a late write finds a closed payload.
/// For a legacy response id, `recycle_deadline` is `Some` only when the
/// response is being finalized WITHOUT having ended (the reaper's
/// peer-disconnect / server-force-close paths) — its id is then held in the
/// deadline-gated quarantine through the request's grace window so a
/// long-suspended handler that resumes and writes hits an empty slot rather
/// than a recycled response (see `perry_ffi::drop_handle_until`). The request
/// is closed here first, then retired: JS may keep reading it, and its payload
/// lives until no value names it.
pub(crate) fn finalize_request_handles_deferred(
    request: f64,
    response: f64,
    recycle_deadline: Option<Instant>,
) {
    // Closing the request can run JS (its `'close'`, a heap request's dump):
    // both words are re-read after it.
    let roots = TransientRootScope::enter();
    let request = roots.root_nanbox(request);
    let response = roots.root_nanbox(response);
    close_incoming_message(object_handle(request.get()));
    retire_incoming_message(object_handle(request.get()));
    retire_response(object_handle(response.get()), recycle_deadline);
}

/// Release a finished or abandoned response.
pub(crate) fn retire_response(response_handle: i64, recycle_deadline: Option<Instant>) {
    if !is_legacy_response_handle(response_handle) {
        crate::server::response_payload::close(response_handle);
        return;
    }
    match recycle_deadline {
        Some(deadline) => perry_ffi::drop_handle_until(response_handle, deadline),
        None => perry_ffi::drop_handle(response_handle),
    };
}

/// True iff any request is parked awaiting an async handler — keeps the
/// server's handle "active" so the main loop doesn't exit before the
/// pending response is flushed.
pub(crate) fn has_in_flight_requests() -> bool {
    let roots = TransientRootScope::enter();
    !exchanges::owners(&roots).is_empty() || super::any_owned_server(|s| !s.in_flight.is_empty())
}

/// node's `socketOnClose` runs `abortIncoming` before the socket's own
/// `'close'` listeners: a parked request whose connection just died is
/// aborted and its unended response closed now, ahead of that event. The
/// reaper later retires both; `abort_incoming` and the close run once.
pub(crate) fn abort_disconnected_requests() {
    let roots = TransientRootScope::enter();
    let mut aborted = Vec::new();
    let mut to_close = Vec::new();
    let mut servers = exchanges::owners(&roots);
    servers.extend(
        owned_server_handles()
            .into_iter()
            .map(|id| roots.root_nanbox(object::value(id))),
    );
    for owner in servers {
        let server = object_handle(owner.get());
        let entries = with_base_server(server, |s| {
            s.in_flight
                .iter()
                .map(|e| e.values(owner.get()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
        let entries: Vec<_> = entries
            .into_iter()
            .map(|(request, response)| (roots.root_nanbox(request), roots.root_nanbox(response)))
            .collect();
        for (request, response) in entries {
            let handle = || object_handle(response.get());
            if response_writable_ended(handle())
                || !crate::server::response::stream_receiver_gone(handle())
            {
                continue;
            }
            if !crate::server::response::response_close_emitted(handle()) {
                to_close.push(roots.root_nanbox(response.get()));
            }
            if crate::server::request_payload::is_request(object_handle(request.get())) {
                aborted.push(request);
            }
        }
    }
    for req in aborted {
        crate::server::request_payload::abort_incoming(object_handle(req.get()));
    }
    for response in to_close {
        crate::server::response::close_abandoned_response(object_handle(response.get()));
    }
}

/// Finalize parked requests whose handler has now called `res.end()` (the
/// common case — fetch/timer/await resolved on a later tick), or whose
/// peer has disconnected. An unfinished live response has no age cutoff.
pub(crate) fn reap_in_flight_requests() {
    let roots = TransientRootScope::enter();
    let mut to_finalize = Vec::new();
    let mut drain_listeners: Vec<Vec<i64>> = Vec::new();
    let mut heap_drains = Vec::new();
    let mut to_close = Vec::new();
    let mut aborted = Vec::new();
    let mut servers = exchanges::owners(&roots);
    servers.extend(
        owned_server_handles()
            .into_iter()
            .map(|id| roots.root_nanbox(object::value(id))),
    );
    for owner in servers {
        let mut index = 0;
        loop {
            let Some(((request, response), deadline)) =
                with_base_server(object_handle(owner.get()), |s| {
                    s.in_flight
                        .get(index)
                        .map(|e| (e.values(owner.get()), e.recycle_deadline()))
                })
                .flatten()
            else {
                break;
            };
            // Reading a response's fields below can allocate, or run a getter.
            let request = roots.root_nanbox(request);
            let response = roots.root_nanbox(response);
            let handle = object_handle(response.get());
            let ended = response_writable_ended(handle);
            if !ended && crate::server::response::drain_ready(handle) {
                // Streaming backpressure cleared — fire `'drain'` (after the
                // walk) so `res.on('drain')` producer loops resume.
                if is_legacy_response_handle(handle) {
                    let ls = crate::server::response::response_event_listeners(handle, "drain");
                    if !ls.is_empty() {
                        drain_listeners.push(ls);
                    }
                } else {
                    heap_drains.push(roots.root_nanbox(response.get()));
                }
            }
            // #4905: the response's connection is gone (client
            // disconnected / closeAllConnections) — the response can never
            // be flushed, so don't pin the event loop for the rest of the
            // grace window.
            let peer_gone =
                crate::server::response::stream_receiver_gone(object_handle(response.get()));
            // Node retires the request after the response's `'close'`: an
            // ended response waits for it, and a dead connection closes its
            // response on this tick and retires the request on the next.
            // node's `abortIncoming`: a heap request whose connection died
            // before its response ended is aborted (once: `req.aborted`).
            if peer_gone
                && !ended
                && crate::server::request_payload::is_request(object_handle(request.get()))
            {
                aborted.push(roots.root_nanbox(request.get()));
            }
            let closed =
                crate::server::response::response_close_emitted(object_handle(response.get()));
            if closed && (ended || peer_gone) {
                if let Some(removed) =
                    with_base_server_mut(object_handle(owner.get()), |s| s.in_flight.remove(index))
                {
                    removed.release(owner.get());
                }
                to_finalize.push((request, response, (!ended).then_some(deadline)));
            } else {
                if peer_gone && !closed {
                    to_close.push(roots.root_nanbox(response.get()));
                }
                index += 1;
            }
        }
    }
    for req in aborted {
        crate::server::request_payload::abort_incoming(object_handle(req.get()));
    }
    for ls in drain_listeners {
        crate::server::request::emit_no_arg_to_listeners(&ls);
    }
    for response in heap_drains {
        crate::server::response_payload::emit(object_handle(response.get()), "drain");
    }
    for response in to_close {
        crate::server::response::close_abandoned_response(object_handle(response.get()));
    }
    // Retire after the walk; teardown can deliver close callbacks.
    for (req, res, recycle_deadline) in to_finalize {
        finalize_request_handles_deferred(req.get(), res.get(), recycle_deadline);
    }
}

/// Finalize a just-dispatched request, or park it on its server for the
/// reaper if its handler returned before finishing the response (an async
/// handler that will call `res.end()` on a later tick). Shared by the HTTP/1
/// and HTTPS dispatch paths. #4728. `pending.response` must be the caller's
/// fresh (rooted) word.
pub(crate) fn finalize_or_park_request(pending: &HttpPendingRequest) {
    // Reading the response's fields can allocate, or run a getter.
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(object::value(pending.server_handle));
    let request = scope.root_nanbox(pending.request);
    let response = scope.root_nanbox(pending.response);
    if response_writable_ended(object_handle(response.get()))
        && crate::server::response::response_close_emitted(object_handle(response.get()))
    {
        finalize_request_handles(request.get(), response.get());
        return;
    }
    // Keep the existing late-write retirement grace. Disabled receiving
    // timeouts still use a finite quarantine after explicit teardown.
    let grace_ms = with_base_server(object_handle(owner.get()), |s| s.request_timeout)
        .filter(|t| *t > 0.0)
        .unwrap_or(300_000.0);
    let retire_grace = Duration::from_millis(grace_ms as u64);
    let mut entry = InFlightRequest {
        exchange_slot: None,
        request: request.get(),
        response: response.get(),
        retire_grace,
    };
    if object::state(object_handle(owner.get())).is_some() {
        entry.exchange_slot = Some(exchanges::save(owner, entry.request, entry.response));
        entry.request = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
        entry.response = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
    }
    if with_base_server_mut(object_handle(owner.get()), move |s| s.in_flight.push(entry)).is_none()
    {
        // The server is gone: destroy the actual response connection; it
        // must not invent a successful response for an unfinished handler.
        let connection = response_state(object_handle(response.get()))
            .and_then(|state| state.turnloop.map(|(connection, _)| connection));
        if let Some(connection) = connection {
            crate::server::turnloop_route::destroy(&connection.root(
                crate::server::response::response_socket(object_handle(response.get())),
            ));
        }
        let deadline = Instant::now().checked_add(retire_grace);
        finalize_request_handles_deferred(request.get(), response.get(), deadline);
    }
}
