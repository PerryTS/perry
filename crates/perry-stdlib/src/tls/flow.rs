//! The stream state of an accepted socket: what waits for a reader, and which
//! writes are owed a callback or a `'drain'`.
//!
//! Data stays in `held` until the program reads, and `'end'` stays behind it.
//! The socket's own write side ends after `'end'` was heard, so a reader that
//! comes late still gets every byte.
//!
//! The reading half is Node's `Readable` (`lib/internal/streams/readable.js`),
//! with its state under the same names. A [`Tick`] is one of its `nextTick`s.

use super::*;
use perry_runtime::closure::{JsThis, call_value};
use perry_runtime::gc::RuntimeHandleScope;
use perry_runtime::object::handle_expando::{
    CLOSE_ERROR_KEY, handle_expando_get, handle_expando_set,
};
use perry_runtime::promise::microtasks::run_poll_callback_checkpoint;
use std::collections::VecDeque;

/// Node's `highWaterMark` of a socket, for each direction.
const HIGH_WATER_MARK: usize = perry_ffi::STREAM_HIGH_WATER_MARK;
/// The largest size `read()` takes, 1 GiB.
const MAX_READ: f64 = 1_073_741_824.0;
/// The callback of `end()`, which follows every write.
const END: u64 = u64::MAX;

/// What the stream left for a later turn.
#[derive(Clone, Copy)]
pub(super) enum Tick {
    Resume,
    Readable,
    /// `read(0)`, after a first `'readable'` listener.
    Read,
    /// A `'readable'` listener was removed.
    Listening,
    End,
}

#[derive(Default)]
pub(super) struct Flow {
    /// `readableFlowing`: `None` until the program reads or pauses.
    flowing: Option<bool>,
    /// The last of `pause()` and `resume()`.
    paused: Option<bool>,
    readable_listening: bool,
    resume_scheduled: bool,
    need_readable: bool,
    emitted_readable: bool,
    held: VecDeque<Vec<u8>>,
    /// What the program already took of the first chunk.
    taken: usize,
    held_len: usize,
    /// Of `read(size)`, which may wait for more than the mark.
    largest_read: usize,
    read_stopped: bool,
    /// The peer ended; `'end'` follows the last byte.
    read_ended: bool,
    end_scheduled: bool,
    end_emitted: bool,
    destroyed: bool,
    ended: bool,
    /// `allowHalfOpen`.
    half_open: bool,
    /// Everything written was sent, `end()` included.
    finished: bool,
    last_write: u64,
    queued: usize,
    need_drain: bool,
    writes: VecDeque<Write>,
    /// The argument of `destroy(error)`.
    error: Option<f64>,
    /// `'error'` was emitted with it.
    error_emitted: bool,
    did_read: bool,
    received: u64,
    accepted: u64,
    pipes: Vec<pipe::Pipe>,
}

struct Write {
    id: u64,
    len: usize,
    /// 0 for none.
    callback: i64,
    /// Why it came too late to be sent.
    refused: Option<Refusal>,
}

type Refusal = (&'static str, &'static str);
const AFTER_END: Refusal = ("ERR_STREAM_WRITE_AFTER_END", "write after end");
const FINISHED: Refusal = (
    "ERR_STREAM_ALREADY_FINISHED",
    "Cannot call end after a stream was finished",
);
const DESTROYED: Refusal = (
    "ERR_STREAM_DESTROYED",
    "Cannot call write after a stream was destroyed",
);
const DESTROYED_END: Refusal = (
    "ERR_STREAM_DESTROYED",
    "Cannot call end after a stream was destroyed",
);
/// Node's `writeAfterFIN`.
const ENDED_BY_PEER: Refusal = ("EPIPE", "This socket has been ended by the other party");

/// What the runtime's `for await` finds in `_perryIteratorState`: the socket can
/// still deliver, or it ended, was destroyed before its end, or failed.
const LIVE: f64 = 0.0;
const ENDED: f64 = 1.0;
pub(super) const CUT: f64 = 2.0;
const FAILED: f64 = 3.0;

impl Flow {
    pub(super) fn new(half_open: bool) -> Self {
        Self {
            half_open,
            ..Self::default()
        }
    }

    /// The client never became secure. Whether writes are owed a callback.
    pub(super) fn refused(&mut self) -> bool {
        self.destroyed = true;
        !self.writes.is_empty()
    }

    fn iterator_state(&mut self) -> f64 {
        match self {
            Flow { error: Some(_), .. } => FAILED,
            Flow {
                end_emitted: true, ..
            } => ENDED,
            Flow {
                destroyed: true, ..
            } => CUT,
            _ => LIVE,
        }
    }

    fn full(&self) -> bool {
        self.held_len >= self.mark()
    }

    fn first_chunk(&self) -> usize {
        self.held
            .front()
            .map_or(0, |chunk| chunk.len() - self.taken)
    }

    /// The first `size` held bytes, of which there are as many.
    fn take(&mut self, size: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(size);
        while bytes.len() < size {
            let chunk = &self.held[0][self.taken..];
            let part = &chunk[..chunk.len().min(size - bytes.len())];
            bytes.extend_from_slice(part);
            self.taken += part.len();
            if self.taken == self.held[0].len() {
                self.held.pop_front();
                self.taken = 0;
            }
        }
        self.held_len -= size;
        self.did_read = true;
        bytes
    }

    fn push(&mut self, id: u64, len: usize, callback: i64) {
        self.queued += len;
        self.accepted += len as u64;
        self.writes.push_back(Write {
            id,
            len,
            callback,
            refused: None,
        });
    }

    /// `readable`: until `'end'` was emitted.
    fn reads(&self) -> bool {
        !self.end_emitted && !self.destroyed
    }

    fn refuses_bytes(&self) -> Option<Refusal> {
        match self {
            Flow {
                destroyed: true, ..
            } => Some(DESTROYED),
            Flow { ended: true, .. } => Some(self.after_end()),
            _ => None,
        }
    }

    /// Of a `write()` after `end()`.
    fn after_end(&self) -> Refusal {
        match self.end_emitted && !self.half_open {
            true => ENDED_BY_PEER,
            false => AFTER_END,
        }
    }

    /// Of an `end()` without a chunk.
    fn refuses_end(&self) -> Option<Refusal> {
        match self {
            Flow { finished: true, .. } => Some(FINISHED),
            _ => self.destroyed.then_some(DESTROYED_END),
        }
    }

    /// Its callback gets the error in a later turn.
    fn refuse(&mut self, handle: i64, callback: i64, refusal: Refusal) {
        self.writes.push_back(Write {
            id: END,
            len: 0,
            callback,
            refused: Some(refusal),
        });
        push_tls_event(PendingTlsEvent::SocketLateWrite(handle));
    }

    pub(super) fn scan(&mut self, visitor: &mut perry_runtime::gc::RuntimeRootVisitor<'_>) {
        for write in self.writes.iter_mut().filter(|w| w.callback != 0) {
            visitor.visit_i64_slot(&mut write.callback);
        }
        let piped = self.pipes.iter_mut().flat_map(pipe::Pipe::values);
        for value in self.error.iter_mut().chain(piped) {
            visitor.visit_nanbox_f64_slot(value);
        }
    }

    pub(super) fn release(&mut self, freed: &perry_runtime::arena::thread_exit::FreedRanges) {
        self.writes.retain(|w| !freed.holds_i64(w.callback));
        self.error.take_if(|error| freed.holds_value(*error));
        self.pipes
            .retain_mut(|pipe| !pipe.values().any(|value| freed.holds_value(*value)));
    }
}

fn with_flow<R>(handle: i64, f: impl FnOnce(&mut Flow) -> R) -> Option<R> {
    sockets()
        .lock()
        .unwrap()
        .get_mut(&handle)
        .filter(|socket| socket.live_transport)
        .map(|socket| f(&mut socket.flow))
}

/// Read the state of a socket, which one that closed still has.
fn view<R>(handle: i64, f: impl FnOnce(&Flow) -> R) -> Option<R> {
    let sockets = sockets().lock().unwrap();
    if let Some(socket) = sockets.get(&handle) {
        return socket.live_transport.then(|| f(&socket.flow));
    }
    drop(sockets);
    let last = |closed: &TlsHandle| closed.last.get().map(f);
    crate::common::handle::with_handle(handle, last).flatten()
}

/// Keep what a closed socket tells. Its error goes to the properties of the
/// handle, which the collector traces while the program holds the socket.
pub(super) fn keep(handle: i64, socket: &TlsSocketState) {
    let flow = &socket.flow;
    let last = Flow {
        flowing: flow.flowing,
        end_emitted: flow.end_emitted,
        destroyed: true,
        ended: flow.ended,
        half_open: flow.half_open,
        finished: flow.finished,
        did_read: flow.did_read,
        received: flow.received,
        accepted: flow.accepted,
        ..Flow::default()
    };
    if socket.live_transport {
        crate::common::handle::with_handle(handle, |closed: &TlsHandle| {
            let _ = closed.last.set(last);
        });
        if let Some(error) = flow.error {
            handle_expando_set(handle, CLOSE_ERROR_KEY, error);
        }
    }
}

pub(super) fn with_pipes<R>(handle: i64, f: impl FnOnce(&mut Vec<pipe::Pipe>) -> R) -> Option<R> {
    with_flow(handle, |flow| f(&mut flow.pipes))
}

/// Keep a new pipe, unless the socket has nothing more to give it.
pub(super) fn add_pipe(handle: i64, pipe: impl FnOnce() -> pipe::Pipe) -> bool {
    with_flow(handle, |flow| {
        if !flow.end_emitted {
            flow.pipes.push(pipe());
        }
        flow.end_emitted
    }) != Some(false)
}

pub(super) fn null() -> f64 {
    f64::from_bits(JSValue::null().bits())
}

fn boolean(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn tick(handle: i64, tick: Tick) {
    push_tls_event(PendingTlsEvent::SocketFlow(handle, tick));
}

// ── Reading ─────────────────────────────────────────────────────────────────

impl Flow {
    fn mark(&self) -> usize {
        HIGH_WATER_MARK.max(self.largest_read)
    }

    fn emit_readable(&mut self, handle: i64) {
        self.need_readable = false;
        if !std::mem::replace(&mut self.emitted_readable, true) {
            tick(handle, Tick::Readable);
        }
    }

    fn end_readable(&mut self, handle: i64) {
        if !self.end_emitted && !std::mem::replace(&mut self.end_scheduled, true) {
            tick(handle, Tick::End);
        }
    }

    fn resume(&mut self, handle: i64) {
        if self.destroyed {
            return;
        }
        if self.flowing != Some(true) {
            self.flowing = Some(!self.readable_listening);
            if !std::mem::replace(&mut self.resume_scheduled, true) {
                tick(handle, Tick::Resume);
            }
        }
        self.paused = Some(false);
    }

    /// `Readable.prototype.read`; `None` is a whole chunk.
    fn read(&mut self, handle: i64, size: Option<usize>) -> Option<Vec<u8>> {
        self.largest_read = self
            .largest_read
            .max(size.map_or(0, usize::next_power_of_two));
        if size != Some(0) {
            self.emitted_readable = false;
        } else if self.need_readable && self.held_len > 0 && (self.full() || self.read_ended) {
            self.emit_readable(handle);
            return None;
        }
        let len = match size.unwrap_or_else(|| self.first_chunk()) {
            // What is left after the end is all there will be.
            size if size > self.held_len && !self.read_ended => 0,
            size => size.min(self.held_len),
        };
        let bytes = (len > 0).then(|| self.take(len));
        if self.read_stopped && !self.full() {
            self.read_stopped = false;
            turnloop_server::read(handle, true);
        }
        if self.read_ended {
            if self.held.is_empty() && size.filter(|size| *size > 0) != Some(len) {
                self.end_readable(handle);
            }
        } else {
            self.need_readable |=
                self.held.is_empty() || (bytes.is_none() && self.held_len <= self.mark());
        }
        bytes
    }
}

/// A listener for `name` was added: `'data'` starts the flow unless the program
/// paused it, and `'readable'` takes it over.
pub(super) fn listener_added(handle: i64, name: &EventName) {
    if *name == "data".into() {
        with_flow(handle, |flow| {
            if flow.flowing != Some(false) {
                flow.resume(handle);
            }
        });
    } else if *name == "readable".into() {
        with_flow(handle, |flow| {
            if flow.end_emitted || std::mem::replace(&mut flow.readable_listening, true) {
                return;
            }
            flow.need_readable = true;
            flow.flowing = Some(false);
            flow.emitted_readable = false;
            if flow.held.is_empty() {
                tick(handle, Tick::Read);
            } else {
                flow.emit_readable(handle);
            }
        });
    }
}

/// Listeners for `name`, or for every event, were removed.
pub(super) fn listener_removed(handle: i64, name: Option<&EventName>) {
    if name.is_none_or(|name| *name == "readable".into()) {
        with_flow(handle, |_| tick(handle, Tick::Listening));
    }
}

pub(super) fn resume(handle: i64) {
    with_flow(handle, |flow| flow.resume(handle));
}

pub(super) fn pause(handle: i64) {
    with_flow(handle, |flow| {
        if !flow.destroyed {
            flow.flowing = Some(false);
            flow.paused = Some(true);
        }
    });
}

/// `'data'`, or keep it until the program reads.
pub(super) unsafe fn on_data(handle: i64, bytes: Vec<u8>) {
    let mut after_eof = false;
    let now = with_flow(handle, |flow| {
        if flow.destroyed {
            return None;
        }
        if flow.read_ended {
            after_eof = true;
            return None;
        }
        flow.received += bytes.len() as u64;
        if flow.flowing == Some(true) && flow.held.is_empty() {
            flow.did_read = true;
            return Some(bytes);
        }
        flow.held_len += bytes.len();
        flow.held.push_back(bytes);
        if flow.full() && !flow.read_stopped {
            flow.read_stopped = true;
            turnloop_server::read(handle, false);
        }
        if flow.need_readable {
            flow.emit_readable(handle);
        }
        None
    });
    if after_eof {
        destroy(handle, perry_ext_net::push_after_eof());
    }
    if let Some(bytes) = now.flatten() {
        notify(handle, &"data".into(), &[buffer_from_bytes(&bytes)]);
    }
}

/// Nothing more is read. `false` when that was known.
fn end_reading(handle: i64) -> bool {
    with_flow(handle, |flow| {
        flow.need_readable = false;
        flow.emitted_readable = true;
        !flow.destroyed && !std::mem::replace(&mut flow.read_ended, true)
    }) == Some(true)
}

/// The peer ended: a last `'readable'`, for a reader that waited for more.
pub(super) unsafe fn on_end(handle: i64) {
    if !end_reading(handle) {
        return;
    }
    readable(handle);
    with_flow(handle, |flow| flow.read(handle, Some(0)));
}

pub(super) unsafe fn on_tick(handle: i64, tick: Tick) {
    match tick {
        Tick::Read => {
            with_flow(handle, |flow| flow.read(handle, Some(0)));
        }
        Tick::Readable => readable(handle),
        Tick::Resume => {
            with_flow(handle, |flow| {
                flow.read(handle, Some(0));
                flow.resume_scheduled = false;
            });
            flow(handle);
        }
        Tick::Listening => {
            let readable = listens(handle, &"readable".into());
            let data = listens(handle, &"data".into());
            with_flow(handle, |flow| {
                flow.readable_listening = readable;
                if flow.resume_scheduled && flow.paused == Some(false) {
                    flow.flowing = Some(true);
                } else if data {
                    flow.resume(handle);
                } else if !readable {
                    flow.flowing = None;
                }
            });
        }
        Tick::End => {
            let heard = with_flow(handle, |flow| {
                flow.end_scheduled = false;
                flow.end_emitted = flow.held.is_empty() && !flow.destroyed;
                flow.end_emitted
            });
            if heard == Some(true) {
                notify(handle, &"end".into(), &[]);
                // What a tick or a microtask of a listener writes is sent too.
                run_poll_callback_checkpoint();
                turnloop_server::after_end(handle);
            }
        }
    }
}

unsafe fn readable(handle: i64) {
    let due = with_flow(handle, |flow| {
        !flow.destroyed && (flow.read_ended || !flow.held.is_empty())
    });
    if due == Some(true) {
        notify(handle, &"readable".into(), &[]);
        run_poll_callback_checkpoint();
    }
    with_flow(handle, |flow| {
        flow.emitted_readable &= due != Some(true);
        let more = !flow.read_ended && flow.held_len <= flow.mark();
        flow.need_readable |= more && flow.flowing != Some(true);
    });
    flow(handle);
}

/// Everything held goes to the reader for as long as it keeps reading.
unsafe fn flow(handle: i64) {
    while let Some(bytes) = with_flow(handle, |flow| {
        let flowing = flow.flowing == Some(true) && !flow.destroyed;
        flowing.then(|| flow.read(handle, None)).flatten()
    })
    .flatten()
    {
        notify(handle, &"data".into(), &[buffer_from_bytes(&bytes)]);
        run_poll_callback_checkpoint();
    }
}

/// The size `read()` was asked for, `None` for a whole chunk.
fn read_size(size: f64) -> Option<usize> {
    let size = match size {
        size if js_is_undefined_or_null(size) => f64::NAN,
        size if size.is_finite() => size.trunc(),
        size => perry_runtime::builtins::js_parse_int_value(size, 10.0),
    };
    if size > MAX_READ {
        perry_runtime::validators::throw_out_of_range("size", "<= 1GiB", &size.to_string());
    }
    // A negative size reads nothing.
    (!size.is_nan()).then_some(size as usize)
}

/// `socket.read([size])`.
unsafe fn read(handle: i64, size: f64) -> f64 {
    let size = read_size(size);
    let Some(bytes) = with_flow(handle, |flow| flow.read(handle, size)).flatten() else {
        return null();
    };
    let scope = RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(buffer_from_bytes(&bytes));
    emit(handle, &"data".into(), &[chunk.get_nanbox_f64()]);
    chunk.get_nanbox_f64()
}

/// `socket.unshift(chunk[, encoding])`, Node's `readableAddChunkUnshiftByteMode`.
unsafe fn unshift(handle: i64, chunk: f64, encoding: f64) -> f64 {
    if chunk.to_bits() == null().to_bits() {
        if end_reading(handle) {
            emit(handle, &"readable".into(), &[]);
            with_flow(handle, |flow| {
                flow.emitted_readable = false;
                // A paused socket ends once it is read again.
                if flow.flowing == Some(true) && flow.held.is_empty() {
                    flow.end_readable(handle);
                }
            });
        }
        return boolean(false);
    }
    let scope = RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(chunk);
    let bytes = perry_ext_net::socket_unshift_bytes(chunk.get_nanbox_f64(), encoding);
    let Some(bytes) = bytes else {
        let error = perry_ext_net::unshift_refused(chunk.get_nanbox_f64());
        destroy(handle, error);
        return boolean(false);
    };
    // Without a listener they wait: the next reader is still to come.
    let heard = listens(handle, &"data".into());
    let mut now = false;
    let room = with_flow(handle, |flow| {
        if !bytes.is_empty() {
            if flow.end_emitted {
                return None;
            }
            if flow.destroyed {
                return Some(false);
            }
            now = heard && flow.flowing == Some(true) && flow.held.is_empty();
            if !now {
                let taken = std::mem::take(&mut flow.taken);
                if let Some(first) = flow.held.front_mut() {
                    first.drain(..taken);
                }
                flow.held_len += bytes.len();
                flow.held.push_front(bytes.clone());
                if flow.need_readable {
                    flow.emit_readable(handle);
                }
            }
        }
        Some(!flow.read_ended && !flow.full())
    });
    match room {
        Some(None) => {
            destroy(handle, perry_ext_net::unshift_after_end());
        }
        Some(Some(room)) => {
            if now {
                emit(handle, &"data".into(), &[buffer_from_bytes(&bytes)]);
            }
            return boolean(room);
        }
        None => {}
    }
    boolean(false)
}

// ── Writing ─────────────────────────────────────────────────────────────────

/// Throws for a chunk that is no string and no view, `undefined` and `null` too.
fn chunk_bytes(chunk: f64, encoding: f64) -> Vec<u8> {
    // SAFETY: both are live values, which the conversion roots.
    unsafe { perry_ext_net::jsvalue_to_encoded_socket_bytes(chunk, encoding) }.unwrap_or_default()
}

/// `(chunk, encoding, callback)`, each of the last two optional; with `end` the
/// chunk too.
fn write_args(args: &[f64], end: bool) -> (Vec<u8>, i64) {
    let scope = RuntimeHandleScope::new();
    let arg = |i: usize| args.get(i).copied().unwrap_or_else(undefined);
    let callback = args.iter().copied().find(|arg| is_closure_value(*arg));
    let callback = callback.map(|callback| scope.root_nanbox_f64(callback));
    let encoding = if is_closure_value(arg(1)) {
        undefined()
    } else {
        arg(1)
    };
    let bytes = if end && (js_is_undefined_or_null(arg(0)) || is_closure_value(arg(0))) {
        Vec::new()
    } else {
        chunk_bytes(arg(0), encoding)
    };
    let callback = callback.and_then(|callback| pointer_addr(callback.get_nanbox_f64()));
    (bytes, callback.unwrap_or(0) as i64)
}

fn write(handle: i64, args: &[f64]) -> f64 {
    let (bytes, callback) = write_args(args, false);
    let accepted = with_flow(handle, |flow| {
        if let Some(refusal) = flow.refuses_bytes() {
            flow.refuse(handle, callback, refusal);
            return None;
        }
        flow.last_write += 1;
        flow.push(flow.last_write, bytes.len(), callback);
        flow.need_drain |= flow.queued >= HIGH_WATER_MARK;
        Some((flow.last_write, flow.queued < HIGH_WATER_MARK))
    });
    let Some((id, below)) = accepted.flatten() else {
        fail_after_end(handle);
        return boolean(false);
    };
    turnloop_server::write(handle, bytes, id);
    boolean(below)
}

fn end(handle: i64, args: &[f64]) -> f64 {
    let (bytes, callback) = write_args(args, true);
    let first = with_flow(handle, |flow| {
        let refusal = match flow.refuses_bytes() {
            Some(ENDED_BY_PEER) if !bytes.is_empty() => Some(AFTER_END),
            Some(refusal) if !bytes.is_empty() => Some(refusal),
            _ => flow.refuses_end(),
        };
        match refusal {
            Some(refusal) => flow.refuse(handle, callback, refusal),
            None => flow.push(END, bytes.len(), callback),
        }
        !std::mem::replace(&mut flow.ended, true)
    });
    if first == Some(true) {
        turnloop_server::end(handle, Some(bytes).filter(|bytes| !bytes.is_empty()));
    }
    fail_after_end(handle);
    nanbox_handle(handle)
}

/// A write after `end()` destroys the socket at once; its callback, which gets
/// the same error, runs later.
fn fail_after_end(handle: i64) {
    let late = with_flow(handle, |flow| {
        let mut refused = flow.writes.iter().filter_map(|w| w.refused);
        let late = refused.find(|refusal| [AFTER_END, ENDED_BY_PEER].contains(refusal));
        late.filter(|_| !flow.destroyed)
    });
    if let Some((code, message)) = late.flatten() {
        destroy(handle, unsafe {
            build_error_object_with_code(message, Some(code))
        });
    }
}

pub(super) fn destroy(handle: i64, error: f64) -> f64 {
    let first = with_flow(handle, |flow| {
        if std::mem::replace(&mut flow.destroyed, true) {
            return false;
        }
        flow.error = (!js_is_undefined_or_null(error)).then_some(error);
        true
    });
    if first == Some(true) {
        turnloop_server::destroy(handle);
    }
    nanbox_handle(handle)
}

/// Every write up to `id` was sent: their callbacks, after the `'drain'` of the
/// last one.
pub(super) unsafe fn on_wrote(handle: i64, id: u64) {
    while let Some((callback, drained)) = with_flow(handle, |flow| {
        let write = flow
            .writes
            .pop_front_if(|w| w.id <= id && w.refused.is_none())?;
        flow.queued -= write.len;
        let drained = flow.queued == 0 && !flow.ended && !flow.destroyed;
        let drained = drained && std::mem::take(&mut flow.need_drain);
        Some((write.callback, drained))
    })
    .flatten()
    {
        let scope = RuntimeHandleScope::new();
        let callback = scope.root_nanbox_f64(boxed(callback));
        if drained {
            notify(handle, &"drain".into(), &[]);
            run_poll_callback_checkpoint();
        }
        call(handle, callback.get_nanbox_f64(), &[null()]);
    }
}

/// Whether `handle` is a closed connection of a server.
pub(super) fn was_accepted(handle: i64) -> bool {
    is_closed_tls_handle(handle) && view(handle, |_| ()).is_some()
}

/// `write()` and `end()` of a closed socket: the callback gets the error in the
/// next tick.
pub(super) fn after_close(handle: i64, method: &str, args: &[f64]) -> f64 {
    let (bytes, callback) = write_args(args, method == "end");
    let ends = method == "end";
    let scope = RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(boxed(callback));
    let refusal = view(handle, |last| match last {
        _ if ends && bytes.is_empty() => last.refuses_end().unwrap_or(DESTROYED_END),
        Flow {
            ended: false,
            finished: false,
            ..
        } => DESTROYED,
        _ if ends => AFTER_END,
        _ => last.after_end(),
    });
    if is_closure_value(callback.get_nanbox_f64()) {
        let (code, message) = refusal.unwrap_or(DESTROYED);
        // SAFETY: both texts are live, and the tick queue roots what it is given.
        unsafe {
            let error = [build_error_object_with_code(message, Some(code))];
            let callback = pointer_addr(callback.get_nanbox_f64()).unwrap_or(0) as i64;
            perry_runtime::builtins::js_queue_next_tick_args(callback, error.as_ptr(), 1);
        }
    }
    if ends {
        nanbox_handle(handle)
    } else {
        boolean(false)
    }
}

/// The write side closed after everything written: `end()`'s callbacks, then
/// `'finish'`.
pub(super) unsafe fn on_finish(handle: i64) {
    with_flow(handle, |flow| flow.finished = true);
    on_wrote(handle, END);
    notify(handle, &"finish".into(), &[]);
}

/// What came too late fails.
pub(super) unsafe fn on_late_write(handle: i64) {
    fail_writes(handle, |write| write.refused.is_some());
}

/// The error that a callback refused a client with. Without a listener of its
/// own the socket does not emit it.
pub(super) fn refusal(handle: i64) -> Option<f64> {
    let heard = listens(handle, &"error".into());
    with_flow(handle, |flow| {
        flow.error_emitted |= !heard;
        flow.error
    })
    .flatten()
}

/// The transport failed: that destroys the socket with this error, unless the
/// program destroyed it first.
pub(super) unsafe fn on_error(handle: i64, failure: &SocketFailure) {
    let scope = RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(match failure {
        SocketFailure::Net(syscall, code) => perry_ext_net::socket_error_value(syscall, code, None),
        SocketFailure::Tls(message, code) => build_error_object_with_code(message, *code),
    });
    let first = with_flow(handle, |flow| {
        if std::mem::replace(&mut flow.destroyed, true) {
            return false;
        }
        flow.error = Some(error.get_nanbox_f64());
        flow.error_emitted = true;
        true
    });
    if first == Some(true) {
        notify(handle, &"error".into(), &[error.get_nanbox_f64()]);
    }
}

/// Before `'close'`: the writes that were not sent, and `destroy()`'s error.
/// The argument of `'close'`: whether the socket failed.
pub(super) unsafe fn on_close(handle: i64) -> f64 {
    with_flow(handle, |flow| flow.destroyed = true);
    fail_writes(handle, |_| true);
    let error = with_flow(handle, |flow| {
        let told = std::mem::replace(&mut flow.error_emitted, true);
        flow.error.filter(|_| !told)
    });
    if let Some(error) = error.flatten() {
        notify(handle, &"error".into(), &[error]);
    }
    boolean(with_flow(handle, |flow| flow.error.is_some()) == Some(true))
}

/// Whether a listener of `'close'` wrote, whose callback is still to run.
pub(super) fn owes_callbacks(handle: i64) -> bool {
    with_flow(handle, |flow| !flow.writes.is_empty()) == Some(true)
}

/// Call the callbacks of these writes with their error, which for a `write()`
/// after `end()` is the socket's.
unsafe fn fail_writes(handle: i64, which: impl Fn(&Write) -> bool) {
    let scope = RuntimeHandleScope::new();
    let mut held = perry_runtime::gc::RootedSlice::new();
    let failed = with_flow(handle, |flow| {
        let (failed, kept) = flow.writes.drain(..).partition::<Vec<_>, _>(&which);
        flow.writes = kept.into();
        failed
            .iter()
            .map(|w| {
                let unsent = if w.id == END {
                    DESTROYED_END
                } else {
                    DESTROYED
                };
                let callback = scope.root_nanbox_f64(boxed(w.callback)).held(&mut held);
                // What was not sent fails with the error of the socket.
                let own = w
                    .refused
                    .is_none_or(|refusal| [AFTER_END, ENDED_BY_PEER].contains(&refusal));
                (callback, w.len, own, w.refused.unwrap_or(unsent))
            })
            .collect::<Vec<_>>()
    });
    for (callback, len, own, (code, message)) in failed.unwrap_or_default() {
        let own = with_flow(handle, |flow| {
            flow.queued -= len;
            flow.error.filter(|_| own)
        });
        let error = own
            .flatten()
            .unwrap_or_else(|| build_error_object_with_code(message, Some(code)));
        let error = scope.root_nanbox_f64(error);
        call(handle, callback.get_nanbox_f64(), &[error.get_nanbox_f64()]);
    }
}

fn boxed(callback: i64) -> f64 {
    match callback {
        0 => undefined(),
        callback => js_nanbox_pointer(callback),
    }
}

unsafe fn call(handle: i64, callback: f64, args: &[f64]) {
    if is_closure_value(callback) {
        let this = JsThis::from_f64(nanbox_handle(handle));
        caught(|| call_value(callback, this, args));
        run_poll_callback_checkpoint();
    }
}

// ── Dispatch ────────────────────────────────────────────────────────────────

pub(super) fn method_name(method: &str) -> Option<&'static [u8]> {
    match method {
        "_perryIteratorState" => Some(b"_perryIteratorState"),
        "_perryIteratorError" => Some(b"_perryIteratorError"),
        "write" => Some(b"write"),
        "end" => Some(b"end"),
        "destroy" => Some(b"destroy"),
        "pause" => Some(b"pause"),
        "resume" => Some(b"resume"),
        "isPaused" => Some(b"isPaused"),
        "read" => Some(b"read"),
        "unshift" => Some(b"unshift"),
        "pipe" => Some(b"pipe"),
        "unpipe" => Some(b"unpipe"),
        _ => None,
    }
}

pub(super) unsafe fn dispatch(handle: i64, method: &str, args: &[f64]) -> f64 {
    let first = args.first().copied().unwrap_or_else(undefined);
    match method {
        "_perryIteratorState" => with_flow(handle, |flow| flow.iterator_state()).unwrap_or(CUT),
        "_perryIteratorError" => with_flow(handle, |flow| flow.error)
            .flatten()
            .unwrap_or_else(undefined),
        "write" => write(handle, args),
        "end" => end(handle, args),
        "destroy" => {
            let scope = RuntimeHandleScope::new();
            let callback = args.get(1).copied().unwrap_or_else(undefined);
            let [callback, error] = [callback, first].map(|value| scope.root_nanbox_f64(value));
            let over = with_flow(handle, |flow| flow.destroyed) == Some(true);
            destroy(handle, first);
            let [callback, error] = [callback, error].map(|value| value.get_nanbox_f64());
            perry_ffi::call_destroy_callback(callback, over, error);
            nanbox_handle(handle)
        }
        "read" => read(handle, first),
        "unshift" => unshift(
            handle,
            first,
            args.get(1).copied().unwrap_or_else(undefined),
        ),
        "pipe" => {
            let options = args.get(1).copied().unwrap_or_else(undefined);
            pipe::pipe(handle, first, options)
        }
        "unpipe" => {
            pipe::unpipe(handle, first);
            nanbox_handle(handle)
        }
        "isPaused" => {
            let paused = |f: &mut Flow| f.paused == Some(true) || f.flowing == Some(false);
            boolean(with_flow(handle, paused) == Some(true))
        }
        "pause" => {
            pause(handle);
            nanbox_handle(handle)
        }
        _ => {
            resume(handle);
            nanbox_handle(handle)
        }
    }
}

pub(super) fn property(handle: i64, name: &str) -> Option<f64> {
    if name == "readyState" {
        let sides = view(handle, |flow| {
            (flow.reads(), flow.refuses_bytes().is_none())
        })?;
        // Its string is allocated without the lock, which a collection takes.
        return Some(nanbox_str(match sides {
            (true, true) => "open",
            (true, false) => "readOnly",
            (false, true) => "writeOnly",
            (false, false) => "closed",
        }));
    }
    if name == "errored" {
        // Read without the lock, for the same reason.
        let error = view(handle, |flow| flow.error)?;
        let error = error.or_else(|| handle_expando_get(handle, CLOSE_ERROR_KEY));
        return Some(error.unwrap_or_else(null));
    }
    view(handle, |flow| match name {
        "readableFlowing" => Some(match flow.flowing {
            Some(flowing) => boolean(flowing),
            None => null(),
        }),
        "readableEnded" => Some(boolean(flow.end_emitted)),
        "readableLength" => Some(flow.held_len as f64),
        "writableLength" => Some(flow.queued as f64),
        "writableNeedDrain" => Some(boolean(flow.need_drain && !flow.ended && !flow.destroyed)),
        "destroyed" | "closed" | "pending" => Some(boolean(flow.destroyed)),
        "readable" => Some(boolean(flow.reads())),
        "writable" => Some(boolean(flow.refuses_bytes().is_none())),
        "writableEnded" => Some(boolean(flow.ended)),
        "writableFinished" => Some(boolean(flow.finished)),
        "readableAborted" => Some(boolean(flow.destroyed && !flow.end_emitted)),
        "readableDidRead" => Some(boolean(flow.did_read)),
        "readableObjectMode" | "writableObjectMode" | "connecting" => Some(boolean(false)),
        "readableHighWaterMark" | "writableHighWaterMark" => Some(HIGH_WATER_MARK as f64),
        "writableCorked" => Some(0.0),
        "readableEncoding" => Some(null()),
        "bytesRead" => Some(flow.received as f64),
        "bytesWritten" => Some(flow.accepted as f64),
        _ => None,
    })
    .flatten()
}
