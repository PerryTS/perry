//! The stream state of an accepted socket: what waits for a reader, and which
//! writes are owed a callback or a `'drain'`.
//!
//! Data stays in `held` until the program reads, and `'end'` stays behind it.
//! The socket's own write side ends after `'end'` was heard, so a reader that
//! comes late still gets every byte.

use super::*;
use perry_runtime::closure::{call_value, JsThis};
use perry_runtime::gc::RuntimeHandleScope;
use perry_runtime::promise::microtasks::run_poll_callback_checkpoint;
use std::collections::VecDeque;

/// Node's `highWaterMark` of a socket, for each direction.
const HIGH_WATER_MARK: usize = 64 * 1024;
/// The largest size `read()` takes, 1 GiB.
const MAX_READ: f64 = 1_073_741_824.0;
/// The callback of `end()`, which follows every write.
const END: u64 = u64::MAX;

#[derive(Default)]
pub(super) struct Flow {
    /// `readableFlowing`: `None` until the program reads or pauses.
    flowing: Option<bool>,
    held: VecDeque<Vec<u8>>,
    /// What the program already took of the first chunk.
    taken: usize,
    held_len: usize,
    /// The largest `read(size)`, which may wait for more than the mark.
    largest_read: usize,
    read_stopped: bool,
    /// The peer ended and `'end'` was not heard yet.
    end_held: bool,
    destroyed: bool,
    ended: bool,
    /// Everything written was sent, `end()` included.
    finished: bool,
    last_write: u64,
    queued: usize,
    need_drain: bool,
    writes: VecDeque<Write>,
    /// The argument of `destroy(error)`.
    error: Option<f64>,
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

impl Flow {
    fn full(&self) -> bool {
        self.held_len >= HIGH_WATER_MARK.max(self.largest_read)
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
        bytes
    }

    fn push(&mut self, id: u64, len: usize, callback: i64) {
        self.queued += len;
        self.writes.push_back(Write {
            id,
            len,
            callback,
            refused: None,
        });
    }

    fn refuses_bytes(&self) -> Option<Refusal> {
        match self {
            Flow {
                destroyed: true, ..
            } => Some(DESTROYED),
            Flow { ended: true, .. } => Some(AFTER_END),
            _ => None,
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
        if let Some(error) = &mut self.error {
            visitor.visit_nanbox_f64_slot(error);
        }
    }

    pub(super) fn release(&mut self, freed: &perry_runtime::arena::thread_exit::FreedRanges) {
        self.writes.retain(|w| !freed.holds_i64(w.callback));
        self.error.take_if(|error| freed.holds_value(*error));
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

pub(super) fn null() -> f64 {
    f64::from_bits(JSValue::null().bits())
}

fn boolean(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

/// Deliver what is held in a turn of its own, as Node's `resume()` does.
fn schedule(handle: i64) {
    push_tls_event(PendingTlsEvent::SocketFlow(handle));
}

// ── Reading ─────────────────────────────────────────────────────────────────

/// A listener for `name` was added: `'data'` starts the flow unless the program
/// paused it, and `'readable'` takes it over.
pub(super) fn listener_added(handle: i64, name: &EventName) {
    let data = *name == "data".into();
    if !data && *name != "readable".into() {
        return;
    }
    let changed = with_flow(handle, |flow| {
        if data && flow.flowing == Some(false) {
            return false;
        }
        flow.flowing = Some(data);
        !flow.held.is_empty()
    });
    if changed == Some(true) {
        schedule(handle);
    }
}

pub(super) fn resume(handle: i64) {
    if with_flow(handle, |flow| flow.flowing = Some(true)).is_some() {
        schedule(handle);
    }
}

fn pause(handle: i64) {
    with_flow(handle, |flow| flow.flowing = Some(false));
}

/// `'data'`, or keep it until the program reads.
pub(super) unsafe fn on_data(handle: i64, bytes: Vec<u8>) {
    let kept = with_flow(handle, |flow| {
        if flow.destroyed {
            return None;
        }
        if flow.flowing == Some(true) && flow.held.is_empty() {
            return Some(Some(bytes));
        }
        flow.held_len += bytes.len();
        flow.held.push_back(bytes);
        if flow.full() && !flow.read_stopped {
            flow.read_stopped = true;
            turnloop_server::read(handle, false);
        }
        Some(None)
    });
    match kept.flatten() {
        Some(Some(bytes)) => {
            notify(handle, &"data".into(), &[buffer_from_bytes(&bytes)]);
        }
        Some(None) => {
            notify(handle, &"readable".into(), &[]);
        }
        None => {}
    }
}

/// The peer ended: a last `'readable'`, for a reader that waited for more.
pub(super) unsafe fn on_end(handle: i64) {
    let open = with_flow(handle, |flow| {
        flow.end_held = true;
        !flow.destroyed
    });
    if open == Some(true) {
        notify(handle, &"readable".into(), &[]);
        run_poll_callback_checkpoint();
        end_if_read(handle);
    }
}

/// `'end'`, once nothing is held.
unsafe fn end_if_read(handle: i64) {
    let heard = with_flow(handle, |flow| {
        let heard = flow.end_held && flow.held.is_empty() && !flow.destroyed;
        flow.end_held &= !heard;
        heard
    });
    if heard == Some(true) {
        notify(handle, &"end".into(), &[]);
        // What a tick or a microtask of a listener writes is sent too.
        run_poll_callback_checkpoint();
        turnloop_server::after_end(handle);
    }
}

/// Everything held goes to the reader for as long as it keeps reading.
pub(super) unsafe fn on_flow(handle: i64) {
    loop {
        let next = with_flow(handle, |flow| {
            let ready = flow.flowing == Some(true) && !flow.destroyed && !flow.held.is_empty();
            ready.then(|| flow.take(flow.first_chunk()))
        });
        let Some(bytes) = next.flatten() else { break };
        notify(handle, &"data".into(), &[buffer_from_bytes(&bytes)]);
        run_poll_callback_checkpoint();
    }
    let held = with_flow(handle, |flow| {
        read_again(handle, flow);
        !flow.held.is_empty() && !flow.destroyed
    });
    if held == Some(true) {
        notify(handle, &"readable".into(), &[]);
    } else {
        end_if_read(handle);
    }
}

fn read_again(handle: i64, flow: &mut Flow) {
    if flow.read_stopped && !flow.full() {
        flow.read_stopped = false;
        turnloop_server::read(handle, true);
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
    let taken = with_flow(handle, |flow| {
        let size = size.unwrap_or_else(|| flow.first_chunk());
        flow.largest_read = flow.largest_read.max(size);
        let size = match size {
            // What is left after the end is all there will be.
            size if size > flow.held_len && !flow.end_held => 0,
            size => size.min(flow.held_len),
        };
        let bytes = flow.take(size);
        read_again(handle, flow);
        (bytes, flow.end_held && flow.held.is_empty())
    });
    let Some((bytes, end)) = taken.filter(|(bytes, _)| !bytes.is_empty()) else {
        return null();
    };
    if end {
        schedule(handle);
    }
    let scope = RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(buffer_from_bytes(&bytes));
    emit(handle, &"data".into(), &[chunk.get_nanbox_f64()]);
    chunk.get_nanbox_f64()
}

// ── Writing ─────────────────────────────────────────────────────────────────

fn chunk_bytes(chunk: f64, encoding: f64) -> Vec<u8> {
    if js_is_undefined_or_null(chunk) || is_closure_value(chunk) {
        return Vec::new();
    }
    perry_runtime::validators::refuse_key_chunk(chunk);
    // SAFETY: both are live values, which the conversion roots.
    unsafe { perry_ext_net::jsvalue_to_encoded_socket_bytes(chunk, encoding) }.unwrap_or_default()
}

/// `(chunk, encoding, callback)`, each of the last two optional.
fn write_args(args: &[f64]) -> (Vec<u8>, i64) {
    let scope = RuntimeHandleScope::new();
    let arg = |i: usize| args.get(i).copied().unwrap_or_else(undefined);
    let callback = args.iter().copied().find(|arg| is_closure_value(*arg));
    let callback = callback.map(|callback| scope.root_nanbox_f64(callback));
    let encoding = if is_closure_value(arg(1)) {
        undefined()
    } else {
        arg(1)
    };
    let bytes = chunk_bytes(arg(0), encoding);
    let callback = callback.and_then(|callback| pointer_addr(callback.get_nanbox_f64()));
    (bytes, callback.unwrap_or(0) as i64)
}

fn write(handle: i64, args: &[f64]) -> f64 {
    let (bytes, callback) = write_args(args);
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
        return boolean(false);
    };
    turnloop_server::write(handle, bytes, id);
    boolean(below)
}

fn end(handle: i64, args: &[f64]) -> f64 {
    let (bytes, callback) = write_args(args);
    let first = with_flow(handle, |flow| {
        let refusal = match flow.refuses_bytes() {
            Some(refusal) if !bytes.is_empty() => Some(refusal),
            _ if flow.finished => Some(FINISHED),
            _ => flow.destroyed.then_some(DESTROYED),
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
    nanbox_handle(handle)
}

fn destroy(handle: i64, error: f64) -> f64 {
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
        call(handle, callback.get_nanbox_f64(), &[]);
    }
}

/// The write side closed after everything written: `end()`'s callbacks, then
/// `'finish'`.
pub(super) unsafe fn on_finish(handle: i64) {
    with_flow(handle, |flow| flow.finished = true);
    on_wrote(handle, END);
    notify(handle, &"finish".into(), &[]);
}

/// What came too late fails, and a `write()` after `end()` fails the socket.
pub(super) unsafe fn on_late_write(handle: i64) {
    if let Some(error) = fail_writes(handle, |write| write.refused.is_some()) {
        destroy(handle, error);
    }
}

/// Before `'close'`: the writes that were not sent, and `destroy()`'s error.
pub(super) unsafe fn on_close(handle: i64) {
    with_flow(handle, |flow| flow.destroyed = true);
    fail_writes(handle, |_| true);
    if let Some(error) = with_flow(handle, |flow| flow.error.take()).flatten() {
        notify(handle, &"error".into(), &[error]);
    }
}

/// Whether a listener of `'close'` wrote, whose callback is still to run.
pub(super) fn owes_callbacks(handle: i64) -> bool {
    with_flow(handle, |flow| !flow.writes.is_empty()) == Some(true)
}

/// Call the callbacks of these writes with their error. Returns the one of a
/// `write()` after `end()`.
unsafe fn fail_writes(handle: i64, which: impl Fn(&Write) -> bool) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let failed = with_flow(handle, |flow| {
        let (failed, kept) = flow.writes.drain(..).partition::<Vec<_>, _>(&which);
        flow.writes = kept.into();
        failed
            .iter()
            .map(|w| (scope.root_nanbox_f64(boxed(w.callback)), w.len, w.refused))
            .collect::<Vec<_>>()
    })?;
    let mut after_end = None;
    for (callback, len, refused) in failed {
        with_flow(handle, |flow| flow.queued -= len);
        let (code, message) = refused.unwrap_or(DESTROYED);
        let error = scope.root_nanbox_f64(build_error_object_with_code(message, Some(code)));
        if refused == Some(AFTER_END) {
            after_end = Some(error);
        }
        call(handle, callback.get_nanbox_f64(), &[error.get_nanbox_f64()]);
    }
    after_end.map(|error| error.get_nanbox_f64())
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
        "write" => Some(b"write"),
        "end" => Some(b"end"),
        "destroy" => Some(b"destroy"),
        "pause" => Some(b"pause"),
        "resume" => Some(b"resume"),
        "isPaused" => Some(b"isPaused"),
        "read" => Some(b"read"),
        _ => None,
    }
}

pub(super) unsafe fn dispatch(handle: i64, method: &str, args: &[f64]) -> f64 {
    let first = args.first().copied().unwrap_or_else(undefined);
    match method {
        "write" => write(handle, args),
        "end" => end(handle, args),
        "destroy" => destroy(handle, first),
        "read" => read(handle, first),
        "isPaused" => boolean(with_flow(handle, |f| f.flowing) == Some(Some(false))),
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
    with_flow(handle, |flow| match name {
        "readableFlowing" => Some(match flow.flowing {
            Some(flowing) => boolean(flowing),
            None => null(),
        }),
        "readableLength" => Some(flow.held_len as f64),
        "writableLength" => Some(flow.queued as f64),
        "writableNeedDrain" => Some(boolean(flow.need_drain && !flow.ended && !flow.destroyed)),
        "destroyed" => Some(boolean(flow.destroyed)),
        _ => None,
    })
    .flatten()
}
