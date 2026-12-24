//! Readable surface of the client `IncomingMessage` (`res` in `http.get`
//! callbacks): paused-mode `read()` / `'readable'`, real `pause()`/`resume()`,
//! `destroy()`, `removeListener`, and the `readable`/`readableEnded`/`closed`/
//! `destroyed` state.
//!
//! Body bytes live in `IncomingMessageHandle::body` until a consumer takes
//! them. A `'readable'` listener switches the message to paused mode (chunks
//! stay buffered and `'readable'` fires per arrival and once at EOF); `'data'`
//! listeners, pipes and `resume()` flow chunks as they arrive; `'end'` follows
//! the last byte leaving the buffer. Edges Node emits on a later tick (a late
//! listener, `resume()`, a draining `read()`) ride one queued
//! [`PendingHttpEvent::IncomingDrain`].

use super::*;

/// Per-message Readable state, kept next to the body buffer.
#[derive(Default)]
pub struct ReadState {
    /// A `'readable'` listener is attached: chunks stay buffered for `read()`.
    pub readable_listening: bool,
    /// `pause()` was called: `'data'`/pipe delivery is held back.
    pub paused: bool,
    /// `resume()` was called: chunks flow (and are discarded without a consumer).
    pub resumed: bool,
    /// `read()` was called, so draining the buffer at EOF ends the stream.
    pub read_called: bool,
    /// An [`PendingHttpEvent::IncomingDrain`] is already queued.
    pub drain_queued: bool,
    /// The whole body has been received.
    pub eof_seen: bool,
    /// `'readable'` already fired for the current buffer contents.
    pub signaled: bool,
    /// `'end'` was emitted (`readableEnded`).
    pub ended: bool,
    pub closed: bool,
    pub destroyed: bool,
    /// `destroy()` ran and its `'error'`/`'close'` edges are still queued.
    pub close_pending: bool,
    /// NaN-boxed error handed to `destroy(err)`; 0 when there is none.
    pub pending_error: u64,
    /// `destroy()` took the socket down before the body was read, so the
    /// request gets that error too, before this message does.
    pub request_error: bool,
    /// The request's `'close'` follows this message's.
    pub request_close: bool,
    /// `(wrapper, original)` for `once()` listeners so `removeListener(original)`
    /// finds the wrapper that was registered.
    pub once_targets: Vec<(i64, i64)>,
    /// Event names in the order their listener lists were created
    /// (`eventNames()`); an entry whose list is empty is skipped.
    pub event_order: Vec<String>,
    /// `setMaxListeners(n)`; `None` reads as Node's default of 10.
    pub max_listeners: Option<f64>,
    /// Node's client-installed `'end'` listener is still registered
    /// (`client_incoming_emitter`).
    pub response_on_end: bool,
    /// The exchange ends with the message's `'end'`, as that listener does it.
    pub finish_due: bool,
    /// Nobody listened for the response, so nobody will read it.
    pub unheard: bool,
    /// That listener as a function value once something read it; 0 before.
    pub response_on_end_fn: i64,
}

fn null_value() -> f64 {
    f64::from_bits(TAG_NULL)
}

pub(crate) fn bool_value(value: bool) -> f64 {
    f64::from_bits(if value { TAG_TRUE } else { TAG_FALSE })
}

pub(crate) fn self_value(handle: Handle) -> f64 {
    f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
}

/// `this` for a listener of `handle`: the response itself, as in Node's `emit`.
pub(crate) fn this_value(handle: Handle) -> perry_ffi::JsThis {
    perry_ffi::JsThis::from_f64(self_value(handle))
}

fn has_listener(im: &IncomingMessageHandle, event: &str) -> bool {
    im.listeners.get(event).is_some_and(|l| !l.is_empty())
}

fn has_consumer(im: &IncomingMessageHandle) -> bool {
    has_listener(im, "data") || !im.pipes.is_empty()
}

/// Chunks flow to `'data'` listeners and pipes (or are discarded after
/// `resume()`) unless paused mode or `pause()` holds them back.
fn flows(im: &IncomingMessageHandle) -> bool {
    !im.read.readable_listening && !im.read.paused && (im.read.resumed || has_consumer(im))
}

pub(crate) fn queue_drain(incoming: Handle) {
    let Some((owner, request_handle)) =
        with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
            if im.read.drain_queued {
                None
            } else {
                im.read.drain_queued = true;
                Some((im.owner_agent, im.request_handle))
            }
        })
        .flatten()
    else {
        return;
    };
    if let Ok(mut queue) = HTTP_PENDING_EVENTS.lock() {
        queue.push((
            owner,
            PendingHttpEvent::IncomingDrain {
                request_handle,
                incoming,
            },
        ));
    }
    notify_main_thread();
}

/// A listener was registered on a client `IncomingMessage`.
pub(crate) fn on_listener_added(incoming: Handle, event: &str) {
    let queue = with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
        crate::client_incoming_emitter::note_listener_added(im, event);
        listener_needs_drain(im, event)
    })
    .unwrap_or(false);
    if queue {
        queue_drain(incoming);
    }
}

fn listener_needs_drain(im: &mut IncomingMessageHandle, event: &str) -> bool {
    match event {
        "readable" => {
            im.read.readable_listening = true;
            (!im.body.is_empty() && !im.read.signaled) || (im.read.eof_seen && !im.read.ended)
        }
        "data" => {
            !im.read.readable_listening
                && !im.read.paused
                && ((!im.body.is_empty()) || (im.read.eof_seen && !im.read.ended))
        }
        _ => false,
    }
}

/// `res.pipe(dest)` registered a destination. Like Node's `pipe`, it resumes a
/// paused source, so piping again after the last `unpipe` restarts the flow.
pub(crate) fn on_pipe_added(incoming: Handle) {
    with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
        im.read.paused = false;
    });
    on_listener_added(incoming, "data");
}

pub(crate) fn pause(handle: Handle) -> f64 {
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        im.read.paused = true;
    });
    self_value(handle)
}

pub(crate) fn resume(handle: Handle) -> f64 {
    let known = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        im.read.paused = false;
        im.read.resumed = true;
    })
    .is_some();
    if known {
        queue_drain(handle);
    }
    self_value(handle)
}

/// A streamed chunk arrived. Buffers it and returns `None` when the message is
/// paused or has no consumer; otherwise returns everything to deliver now
/// (earlier buffered bytes first, so order is kept).
pub(crate) unsafe fn accept_chunk(incoming: Handle, chunk: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let (deliver, fire_readable) =
            with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
                if flows(im) {
                    let mut bytes = std::mem::take(&mut im.body);
                    bytes.extend_from_slice(chunk);
                    (Some(bytes), false)
                } else {
                    im.body.extend_from_slice(chunk);
                    im.read.signaled = false;
                    (None, im.read.readable_listening)
                }
            })
            .unwrap_or((None, false));
        if fire_readable && !more_follows(incoming) {
            signal_readable(incoming);
        }
        deliver
    }
}

/// Whether the event behind this chunk emits its `'readable'` too. As in Node,
/// chunks that came together share one, and so does the end of the body while
/// nothing was read.
fn more_follows(incoming: Handle) -> bool {
    let Some((request, read)) = get_handle_mut::<IncomingMessageHandle>(incoming)
        .map(|im| (im.request_handle, im.read.read_called))
    else {
        return false;
    };
    HTTP_PENDING_EVENTS.lock().is_ok_and(|queue| {
        let next = queue
            .iter()
            .find(|(_, event)| pending_request_handle(event) == request);
        match next {
            Some((_, PendingHttpEvent::ResponseChunk { .. })) => true,
            Some((_, PendingHttpEvent::ResponseEnd { .. })) => !read,
            _ => false,
        }
    })
}

unsafe fn signal_readable(incoming: Handle) {
    unsafe {
        with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| im.read.signaled = true);
        crate::client_events::fire_incoming_event(incoming, "readable", None);
    }
}

/// Deliver `bytes` to `'data'` listeners and pipes. `end` flushes the decoder.
pub(crate) unsafe fn deliver_to_consumers(incoming: Handle, bytes: &[u8], end: bool) {
    unsafe {
        let Some((data_listeners, encoding, pipes)) =
            get_handle_mut::<IncomingMessageHandle>(incoming).map(|r| {
                (
                    r.listeners.get("data").cloned().unwrap_or_default(),
                    r.encoding.clone(),
                    r.pipes.clone(),
                )
            })
        else {
            return;
        };
        if data_listeners.is_empty() && pipes.is_empty() {
            return;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let data_listeners = scope.root_addrs(&data_listeners);
        let pipes = pipes
            .iter()
            .map(|bits| scope.root_nanbox(f64::from_bits(*bits)))
            .collect::<Vec<_>>();
        let arg = get_handle_mut::<IncomingMessageHandle>(incoming).and_then(|response| {
            crate::client_surface::streaming_body_chunk_value(
                bytes,
                encoding.as_deref(),
                &mut response.decoder_pending,
                end,
            )
        });
        let Some(arg) = arg else {
            return;
        };
        let arg = scope.root_nanbox(arg);
        let this = this_value(incoming);
        for cb in data_listeners {
            if cb.get() != 0 {
                let closure = JsClosure::from_raw(cb.get() as *const RawClosureHeader);
                let _ = closure.call1(this, arg.get());
            }
        }
        for dest in pipes {
            crate::client_events::forward_pipe_write_value(dest.get(), arg.get());
        }
    }
}

/// The transport has the whole response. The connection serves another request
/// only after the program read it, as in Node.
pub(crate) unsafe fn complete(incoming: Handle, request: Handle) {
    unsafe {
        with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| im.read.finish_due = true);
        on_body_complete(incoming);
        let unread = get_handle::<IncomingMessageHandle>(incoming)
            .is_some_and(|im| !im.read.unheard && !im.read.destroyed);
        // A response destroyed unread ends the request after its own events.
        if (!unread || !crate::keeps_socket(request))
            && take_finish(incoming)
            && !crate::client_request_surface::close_is_owed(request)
        {
            crate::finish_exchange(request);
        }
    }
}

fn take_finish(incoming: Handle) -> bool {
    with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
        std::mem::take(&mut im.read.finish_due)
    })
    .unwrap_or(false)
}

/// Emit `'end'`, end pipe destinations, then auto-destroy with `'close'`.
unsafe fn emit_end(incoming: Handle) {
    unsafe {
        let first = with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
            if im.read.ended || im.read.destroyed {
                false
            } else {
                im.read.ended = true;
                true
            }
        })
        .unwrap_or(false);
        if !first {
            return;
        }
        crate::client_events::fire_incoming_event(incoming, "end", None);
        let pipes = get_handle_mut::<IncomingMessageHandle>(incoming)
            .map(|r| r.pipes.clone())
            .unwrap_or_default();
        let scope = perry_ffi::TransientRootScope::enter();
        let pipes = pipes
            .iter()
            .map(|bits| scope.root_nanbox(f64::from_bits(*bits)))
            .collect::<Vec<_>>();
        for dest in pipes {
            crate::client_events::forward_pipe_end(dest.get().to_bits());
        }
        if take_finish(incoming) {
            let request =
                get_handle::<IncomingMessageHandle>(incoming).map_or(0, |im| im.request_handle);
            crate::finish_exchange(request);
            crate::client_payloads::park_client_exchange(request);
        }
        // Read after the pipe loop: a destination's `end()` can destroy us too.
        let destroyed_by_listener =
            with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| im.read.close_pending)
                .unwrap_or(false);
        if destroyed_by_listener {
            // `destroy()` queued its own `'error'`/`'close'`.
            return;
        }
        with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
            im.read.destroyed = true;
            im.read.closed = true;
        });
        crate::client_events::fire_incoming_event(incoming, "close", None);
    }
}

/// Advance the message: fire pending `'readable'`, flow buffered bytes to
/// consumers, and emit `'end'` once the buffer is drained at EOF.
unsafe fn advance(incoming: Handle) {
    unsafe {
        let Some((readable, flowing, body)) =
            with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
                if im.read.destroyed || im.read.ended {
                    return None;
                }
                if im.read.readable_listening {
                    let fire = !im.read.signaled && (im.read.eof_seen || !im.body.is_empty());
                    return Some((fire, false, Vec::new()));
                }
                if flows(im) {
                    return Some((false, true, std::mem::take(&mut im.body)));
                }
                Some((false, false, Vec::new()))
            })
            .flatten()
        else {
            return;
        };
        if readable {
            signal_readable(incoming);
        }
        let eof = with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| im.read.eof_seen)
            .unwrap_or(false);
        if flowing {
            deliver_to_consumers(incoming, &body, eof);
        }
        let finish = with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
            im.read.eof_seen
                && im.body.is_empty()
                && !im.read.ended
                && !im.read.destroyed
                && (im.read.readable_listening
                    || im.read.read_called
                    || (!im.read.paused && (im.read.resumed || has_consumer(im))))
        })
        .unwrap_or(false);
        if finish {
            emit_end(incoming);
        }
    }
}

/// The whole body has been received (streaming end edge, or the buffered
/// single-event response after the user callbacks ran).
unsafe fn on_body_complete(incoming: Handle) {
    unsafe {
        let (readable, end_now) = with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
            im.read.eof_seen = true;
            im.complete = true;
            // The stream's last bytes: buffered again, they decode as its end.
            let mut undecoded = std::mem::take(&mut im.decoder_pending);
            undecoded.append(&mut im.body);
            im.body = undecoded;
            // EOF is itself a `'readable'` edge, even with an empty buffer.
            im.read.signaled = false;
            // `'end'` listeners with no consumer still fire.
            let idle_end = !im.read.readable_listening
                && !im.read.paused
                && !flows(im)
                && has_listener(im, "end");
            (im.read.readable_listening && !im.read.destroyed, idle_end)
        })
        .unwrap_or((false, false));
        if readable {
            signal_readable(incoming);
            // Node's `read(0)` after the EOF `'readable'` lets an unread, empty
            // stream end.
            queue_drain(incoming);
        } else if end_now {
            emit_end(incoming);
        } else {
            advance(incoming);
        }
    }
}

pub(crate) unsafe fn handle_drain(incoming: Handle) {
    unsafe {
        let close = with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
            im.read.drain_queued = false;
            std::mem::take(&mut im.read.close_pending).then(|| {
                (
                    std::mem::take(&mut im.read.pending_error),
                    im.request_handle,
                    std::mem::take(&mut im.read.request_error),
                )
            })
        })
        .flatten();
        let Some((error, request, request_error)) = close else {
            advance(incoming);
            return;
        };
        let scope = perry_ffi::TransientRootScope::enter();
        let error = (error != 0).then(|| scope.root_nanbox(f64::from_bits(error)));
        if let Some(error) = error.as_ref().filter(|_| request_error) {
            emit_edge(|| crate::client_events::raise_request_error(request, error.get()));
        }
        with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| im.read.closed = true);
        let heard = error.as_ref().is_none_or(|error| {
            emit_edge(|| {
                crate::client_events::fire_incoming_event(incoming, "error", Some(error.get()))
            })
        });
        // Node emits both in one step, so a throw from 'error' skips 'close'.
        if heard {
            emit_edge(|| crate::client_events::fire_incoming_event(incoming, "close", None));
        }
        // Owed until here: a listener's `req.destroy()` must not close first.
        let request_close = with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
            std::mem::take(&mut im.read.request_close)
        });
        if request_close == Some(true) {
            emit_edge(|| crate::client_events::fire_request_close_once(request));
        }
    }
}

/// Emit one of a destroyed message's queued events. What a listener throws is
/// uncaught, and must not take the later events with it. Returns whether none
/// threw.
fn emit_edge(emit: impl FnOnce()) -> bool {
    match thrown_by(emit) {
        Some(error) => {
            perry_ext_net::native_transport::uncaught(error);
            false
        }
        None => true,
    }
}

fn thrown_by(emit: impl FnOnce()) -> Option<f64> {
    // SAFETY: the listeners are rooted by the emit they run in.
    let result = unsafe {
        crate::server::call_catching(|| {
            emit();
            f64::from_bits(TAG_UNDEFINED)
        })
    };
    result.thrown
}

/// `res.read([size])`: a Buffer (a string after `setEncoding`), or `null` when
/// nothing is available yet. `size` counts characters of the encoding's text.
pub(crate) fn read(handle: Handle, size: f64) -> f64 {
    let size = perry_ffi::JsValue::from_bits(size.to_bits());
    let size = (size.is_number() && size.to_number().is_finite())
        .then(|| size.to_number().max(0.0) as usize);
    let outcome = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        im.read.read_called = true;
        if im.read.destroyed {
            return None;
        }
        let available = im.body.len();
        let size = size.map(|n| match im.encoding.as_deref() {
            Some(encoding) => crate::client_surface::bytes_of_text(&im.body, encoding, n),
            None => n,
        });
        let n = match size {
            None => available,
            Some(n) if n <= available => n,
            Some(_) if im.read.eof_seen => available,
            Some(_) => 0,
        };
        let mut bytes: Vec<u8> = im.body.drain(..n).collect();
        if let Some(encoding) = im.encoding.as_deref() {
            // A size that stops inside a character reads on to the end of it:
            // `null` means an empty buffer.
            let mut text = Vec::new();
            while !bytes.is_empty() {
                let end = im.read.eof_seen && im.body.is_empty();
                let pending = &mut im.decoder_pending;
                text.extend_from_slice(&crate::client_surface::take_decodable(
                    pending, &bytes, encoding, end,
                ));
                let more = usize::from(!pending.is_empty()).min(im.body.len());
                bytes = im.body.drain(..more).collect();
            }
            bytes = text;
        }
        let finished = im.body.is_empty() && im.read.eof_seen && !im.read.ended;
        Some((bytes, im.encoding.clone(), finished))
    })
    .flatten();
    let Some((bytes, encoding, finished)) = outcome else {
        return null_value();
    };
    if finished {
        queue_drain(handle);
    }
    if bytes.is_empty() {
        return null_value();
    }
    crate::client_surface::body_chunk_value(&bytes, encoding.as_deref())
}

pub(crate) fn is_destroyed(handle: Handle) -> bool {
    get_handle::<IncomingMessageHandle>(handle).is_none_or(|im| im.read.destroyed)
}

/// Whether node's `eos()` settles at once for the message.
pub(crate) fn is_over(handle: Handle) -> bool {
    get_handle::<IncomingMessageHandle>(handle)
        .is_none_or(|im| im.read.destroyed || im.read.ended || im.read.closed)
}

/// How a message that is over ended: `null`, or an error, also for one closed
/// before its end.
pub(crate) fn outcome(handle: Handle) -> f64 {
    let read = get_handle::<IncomingMessageHandle>(handle).map(|im| &im.read);
    match read {
        Some(read) if read.pending_error != 0 => f64::from_bits(read.pending_error),
        Some(read) if read.ended => null_value(),
        _ => f64::from_bits(
            perry_ffi::error_value_with_code(
                "Premature close",
                "ERR_STREAM_PREMATURE_CLOSE",
                perry_ffi::ErrorKind::Error,
            )
            .bits(),
        ),
    }
}

pub(crate) fn abort_request(handle: Handle) {
    let request = get_handle::<IncomingMessageHandle>(handle).map_or(0, |im| im.request_handle);
    crate::client_request_surface::js_http_client_request_abort(request);
}

/// The transport failed under the message: it is destroyed and closed.
pub(crate) fn mark_destroyed(incoming: Handle) {
    with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
        im.read.destroyed = true;
        im.read.closed = true;
        im.body.clear();
    });
}

/// `res.destroy([err])`: drop the buffered body and queue `'error'` (with
/// `err`) and `'close'`. A message not read to its end also gets `'aborted'`
/// at once, and takes the socket down with `err`: the request's own `'error'`
/// and `'close'` surround the message's, as in Node. A request that already
/// closed has no socket to take down and gets neither.
pub(crate) unsafe fn destroy(handle: Handle, error: Option<f64>) -> f64 {
    let request = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| im.request_handle);
    let request = request.filter(|request| crate::client_request_surface::is_open(*request));
    let Some(unread) = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        if im.read.destroyed {
            return None;
        }
        im.read.destroyed = true;
        im.read.close_pending = true;
        im.read.pending_error = error.map_or(0, f64::to_bits);
        im.body.clear();
        let unread = !(im.complete && im.read.ended);
        im.read.request_close = unread && request.is_some();
        Some(unread)
    })
    .flatten() else {
        return self_value(handle);
    };
    queue_drain(handle);
    if unread {
        let thrown = thrown_by(|| unsafe {
            crate::client_events::fire_incoming_event(handle, "aborted", None)
        });
        // Node's destroy catches the throw, which replaces the reason, before
        // it gets to the socket.
        if let Some(thrown) = thrown {
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
                im.read.pending_error = thrown.to_bits();
                im.read.request_close = false;
            });
        } else if let Some(request) = request {
            // A listener that destroyed the request left it no error to report.
            let request_error = !crate::client_request_surface::request_destroyed(request);
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
                im.read.request_error = request_error;
            });
            crate::client_request_surface::abandon(request);
        }
    }
    self_value(handle)
}

/// `res.removeListener(event, cb)` / `res.off(event, cb)`.
pub(crate) fn remove_listener(handle: Handle, event: &str, callback: i64) -> f64 {
    let removed_readable = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        if event == "end"
            && im.read.response_on_end
            && callback != 0
            && callback == im.read.response_on_end_fn
        {
            im.read.response_on_end = false;
            im.read.response_on_end_fn = 0;
            return false;
        }
        let targets = &im.read.once_targets;
        let Some(listeners) = im.listeners.get_mut(event) else {
            return false;
        };
        let Some(position) = listeners.iter().rposition(|entry| {
            *entry == callback
                || targets
                    .iter()
                    .any(|(wrapper, original)| wrapper == entry && *original == callback)
        }) else {
            return false;
        };
        listeners.remove(position);
        let listening = !listeners.is_empty();
        let live: Vec<i64> = im.listeners.values().flatten().copied().collect();
        im.read
            .once_targets
            .retain(|(wrapper, _)| live.contains(wrapper));
        event == "readable" && !listening
    })
    .unwrap_or(false);
    if removed_readable {
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
            im.read.readable_listening = false;
        });
        queue_drain(handle);
    }
    self_value(handle)
}

/// `res.unpipe(dest)` drops `dest`; `res.unpipe()` drops every destination.
/// Losing the last destination pauses the message, then each dropped
/// destination gets `'unpipe'`, in Node's order.
pub(crate) unsafe fn unpipe(handle: Handle, dest: Option<f64>) -> f64 {
    let dest = dest
        .map(f64::to_bits)
        .filter(|bits| !matches!(*bits, TAG_UNDEFINED | TAG_NULL));
    let dropped = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        let dropped = match dest {
            Some(bits) => match im.pipes.iter().position(|d| *d == bits) {
                Some(index) => vec![im.pipes.remove(index)],
                None => Vec::new(),
            },
            None => std::mem::take(&mut im.pipes),
        };
        if !dropped.is_empty() && im.pipes.is_empty() {
            im.read.paused = true;
        }
        dropped
    })
    .unwrap_or_default();
    let scope = perry_ffi::TransientRootScope::enter();
    let dropped = dropped
        .iter()
        .map(|bits| scope.root_nanbox(f64::from_bits(*bits)))
        .collect::<Vec<_>>();
    for dest in dropped {
        unsafe { crate::client_events::forward_pipe_unpipe(dest.get(), self_value(handle)) };
    }
    self_value(handle)
}

unsafe extern "C" {
    fn js_util_types_is_native_error(value: f64) -> f64;
    fn js_util_inspect(value: f64, options: f64) -> f64;
}

/// Node's unhandled `'error'` emit: an `Error` is thrown as is; any other
/// value becomes `ERR_UNHANDLED_ERROR` naming its inspection. Called before
/// any root scope opens, since the throw does not return.
fn throw_unhandled_error(args: &[f64]) -> ! {
    let first = args
        .first()
        .copied()
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    if unsafe { js_util_types_is_native_error(first) }.to_bits() == TAG_TRUE {
        perry_ffi::throw_program_value(first);
    }
    let inspected = unsafe { js_util_inspect(first, f64::from_bits(TAG_UNDEFINED)) };
    let inspected = perry_ffi::JsValue::from_bits(inspected.to_bits())
        .to_owned_string()
        .unwrap_or_default();
    perry_ffi::throw_with_code(
        &format!("Unhandled error. ({inspected})"),
        "ERR_UNHANDLED_ERROR",
        perry_ffi::ErrorKind::Error,
    )
}

/// `res.emit(event, ...args)`: call `event`'s listeners with `args` and
/// `this` = `res`; a `'data'` emit also writes `args[0]` to every pipe
/// destination, which Node reaches through the `'data'` listener `pipe`
/// installs. Returns whether any listener or destination received it; an
/// `'error'` no listener receives is thrown.
pub(crate) unsafe fn emit(handle: Handle, event: &str, args: &[f64]) -> f64 {
    unsafe {
        let Some((listeners, pipes, internal)) = get_handle_mut::<IncomingMessageHandle>(handle)
            .map(|im| {
                let pipes = if event == "data" {
                    im.pipes.clone()
                } else {
                    Vec::new()
                };
                (
                    im.listeners.get(event).cloned().unwrap_or_default(),
                    pipes,
                    event == "end" && im.read.response_on_end,
                )
            })
        else {
            return bool_value(false);
        };
        if event == "error" && listeners.is_empty() {
            throw_unhandled_error(args);
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let listeners = scope.root_addrs(&listeners);
        let pipes = pipes
            .iter()
            .map(|bits| scope.root_nanbox(f64::from_bits(*bits)))
            .collect::<Vec<_>>();
        let args = args
            .iter()
            .map(|value| scope.root_nanbox(*value))
            .collect::<Vec<_>>();
        let this = this_value(handle);
        let mut delivered = internal;
        for callback in listeners {
            if callback.get() == 0 {
                continue;
            }
            delivered = true;
            let values = args.iter().map(|arg| arg.get()).collect::<Vec<_>>();
            let closure = JsClosure::from_raw(callback.get() as *const RawClosureHeader);
            let _ = closure.call_slice(this, &values);
        }
        for dest in pipes {
            delivered = true;
            // Reloaded per write: an earlier destination's `write` can move the chunk.
            let chunk = args
                .first()
                .map_or(f64::from_bits(TAG_UNDEFINED), |arg| arg.get());
            crate::client_events::forward_pipe_write_value(dest.get(), chunk);
        }
        bool_value(delivered)
    }
}

/// `res.isPaused()`: Node's paused flag, or `flowing === false`, which a
/// `'readable'` listener sets.
pub(crate) fn is_paused(handle: Handle) -> f64 {
    let paused = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        im.read.paused || im.read.readable_listening
    })
    .unwrap_or(false);
    bool_value(paused)
}

/// The bytes `res.unshift(chunk, encoding)` puts back, as Node's
/// `Buffer.from(chunk, encoding)`; `None` for a value that is neither a string
/// nor bytes.
pub(crate) fn unshift_bytes(chunk: f64, encoding: f64) -> Option<Vec<u8>> {
    unsafe extern "C" {
        fn js_encoding_tag_from_value(value: f64) -> i32;
        fn js_buffer_from_value(value: i64, encoding: i32) -> *mut perry_ffi::BufferHeader;
    }
    let value = perry_ffi::JsValue::from_bits(chunk.to_bits());
    if value.is_any_string() {
        // Text is its own UTF-8, but a lone surrogate takes the long way.
        let utf8 = perry_ffi::JsValue::from_bits(encoding.to_bits()).is_undefined();
        if let Some(text) = utf8.then(|| value.to_owned_string()).flatten()
            && !text.contains(char::REPLACEMENT_CHARACTER)
        {
            return Some(text.into_bytes());
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let chunk = scope.root_nanbox(chunk);
        let tag = unsafe { js_encoding_tag_from_value(encoding) };
        let buffer = scope
            .root_addr(unsafe { js_buffer_from_value(chunk.get().to_bits() as i64, tag) } as i64);
        return Some(perry_ffi::bytes::no_gc(|guard| {
            perry_ffi::read_buffer_bytes(buffer.get() as *const perry_ffi::BufferHeader, guard)
                .unwrap_or(&[])
                .to_vec()
        }));
    }
    perry_ffi::bytes::no_gc(|scope| perry_ffi::bytes::borrow(value, scope).map(<[u8]>::to_vec))
}

/// `res.unshift(chunk[, encoding])`: put `chunk` back in front of the unread
/// body. A flowing message with nothing buffered hands it to its consumers at
/// once, as Node's `readableAddChunk`; otherwise it waits in the buffer. After
/// `'end'` it destroys the message with `ERR_STREAM_UNSHIFT_AFTER_END_EVENT`.
pub(crate) unsafe fn unshift(handle: Handle, args: &[f64]) -> f64 {
    let Some(&chunk) = args.first() else {
        return bool_value(true);
    };
    let (ended, destroyed) = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        (im.read.ended, im.read.destroyed)
    })
    .unwrap_or((false, true));
    if ended {
        let error = perry_ffi::error_value_with_code(
            "stream.unshift() after end event",
            "ERR_STREAM_UNSHIFT_AFTER_END_EVENT",
            perry_ffi::ErrorKind::Error,
        );
        unsafe { destroy(handle, Some(f64::from_bits(error.bits()))) };
        return bool_value(false);
    }
    if destroyed || chunk.to_bits() == TAG_NULL {
        return bool_value(false);
    }
    if chunk.to_bits() == TAG_UNDEFINED {
        return bool_value(true);
    }
    let encoding = args
        .get(1)
        .copied()
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    let Some(bytes) = unshift_bytes(chunk, encoding) else {
        let received = crate::client_incoming_emitter::describe_received(chunk);
        let error = perry_ffi::error_value_with_code(
            &format!(
                "The \"chunk\" argument must be of type string or an instance of Buffer, \
                 TypedArray, or DataView. Received {received}"
            ),
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
        unsafe { destroy(handle, Some(f64::from_bits(error.bits()))) };
        return bool_value(false);
    };
    if bytes.is_empty() {
        return bool_value(true);
    }
    let deliver_now = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        if flows(im) && im.body.is_empty() && has_consumer(im) {
            return true;
        }
        im.body.splice(0..0, bytes.iter().copied());
        im.read.signaled = false;
        false
    })
    .unwrap_or(false);
    if deliver_now {
        unsafe { deliver_to_consumers(handle, &bytes, false) };
    } else {
        queue_drain(handle);
    }
    bool_value(true)
}

/// `res.readable`, `res.readableEnded`, `res.closed`, `res.destroyed`.
pub(crate) fn state_property(handle: Handle, name: &str) -> f64 {
    let value = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| match name {
        "readable" => !im.read.ended && !im.read.destroyed,
        "readableEnded" => im.read.ended,
        "closed" => im.read.closed,
        _ => im.read.destroyed,
    })
    .unwrap_or(false);
    bool_value(value)
}
