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
/// The callback of `end()`, which follows every write.
const END: u64 = u64::MAX;

#[derive(Default)]
pub(super) struct Flow {
    /// `readableFlowing`: `None` until the program reads or pauses.
    flowing: Option<bool>,
    held: VecDeque<Vec<u8>>,
    held_len: usize,
    read_stopped: bool,
    /// The peer ended and `'end'` waits for `held`.
    end_held: bool,
    destroyed: bool,
    ended: bool,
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
    /// Refused because the write side had ended.
    late: bool,
}

impl Flow {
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
        if flow.held_len >= HIGH_WATER_MARK && !flow.read_stopped {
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

/// `'end'`, once nothing is held.
pub(super) unsafe fn on_end(handle: i64) {
    let heard = with_flow(handle, |flow| {
        flow.end_held = !flow.held.is_empty();
        !flow.end_held && !flow.destroyed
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
            let ready = flow.flowing == Some(true) && !flow.destroyed;
            let bytes = ready.then(|| flow.held.pop_front()).flatten();
            flow.held_len -= bytes.as_ref().map_or(0, Vec::len);
            bytes
        });
        let Some(bytes) = next.flatten() else { break };
        notify(handle, &"data".into(), &[buffer_from_bytes(&bytes)]);
        run_poll_callback_checkpoint();
    }
    let left = with_flow(handle, |flow| {
        if flow.held.is_empty() {
            read_again(handle, flow);
        }
        (!flow.held.is_empty(), flow.end_held)
    });
    match left {
        Some((true, _)) => {
            notify(handle, &"readable".into(), &[]);
        }
        Some((false, true)) => on_end(handle),
        _ => {}
    }
}

fn read_again(handle: i64, flow: &mut Flow) {
    if std::mem::take(&mut flow.read_stopped) {
        turnloop_server::read(handle, true);
    }
}

/// `socket.read([size])`.
unsafe fn read(handle: i64, size: f64) -> f64 {
    let taken = with_flow(handle, |flow| {
        let all = flow.held.make_contiguous().concat();
        let size = if size.is_nan() {
            all.len()
        } else {
            size as usize
        };
        // What is left after the end is all there will be.
        if all.is_empty() || size == 0 || (size > all.len() && !flow.end_held) {
            return None;
        }
        let rest = all[size.min(all.len())..].to_vec();
        flow.held_len = rest.len();
        flow.held.clear();
        if !rest.is_empty() {
            flow.held.push_back(rest);
            return Some((all[..size].to_vec(), false));
        }
        read_again(handle, flow);
        Some((all, flow.end_held))
    });
    let Some((bytes, end)) = taken.flatten() else {
        return f64::from_bits(JSValue::null().bits());
    };
    if end {
        schedule(handle);
    }
    buffer_from_bytes(&bytes)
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
        let late = flow.ended || flow.destroyed;
        flow.last_write += 1;
        let len = if late { 0 } else { bytes.len() };
        flow.writes.push_back(Write {
            id: flow.last_write,
            len,
            callback,
            late: flow.ended && !flow.destroyed,
        });
        flow.queued += len;
        flow.need_drain |= !late && flow.queued >= HIGH_WATER_MARK;
        (late, flow.last_write, flow.queued < HIGH_WATER_MARK)
    });
    match accepted {
        // Its callback gets the error in a later turn.
        Some((true, ..)) => {
            push_tls_event(PendingTlsEvent::SocketLateWrite(handle));
            boolean(false)
        }
        Some((false, id, below)) => {
            turnloop_server::write(handle, bytes, id);
            boolean(below)
        }
        None => boolean(false),
    }
}

fn end(handle: i64, args: &[f64]) -> f64 {
    let (bytes, callback) = write_args(args);
    let first = with_flow(handle, |flow| {
        if callback != 0 {
            flow.writes.push_back(Write {
                id: END,
                len: 0,
                callback,
                late: false,
            });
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
        flow.held.clear();
        flow.held_len = 0;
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
        let write = flow.writes.pop_front_if(|w| w.id <= id && !w.late)?;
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
    on_wrote(handle, END);
    notify(handle, &"finish".into(), &[]);
}

/// A `write()` after `end()` fails, and the socket with it.
pub(super) unsafe fn on_late_write(handle: i64) {
    let late = fail_writes(
        handle,
        |write| write.late,
        ("ERR_STREAM_WRITE_AFTER_END", "write after end"),
    );
    if let Some(error) = late {
        destroy(handle, error);
    }
    if with_flow(handle, |flow| flow.destroyed) == Some(true) {
        fail_unsent(handle);
    }
}

unsafe fn fail_unsent(handle: i64) {
    fail_writes(
        handle,
        |_| true,
        (
            "ERR_STREAM_DESTROYED",
            "Cannot call write after a stream was destroyed",
        ),
    );
}

/// Before `'close'`: the writes that were not sent, and `destroy()`'s error.
pub(super) unsafe fn on_close(handle: i64) {
    fail_unsent(handle);
    if let Some(error) = with_flow(handle, |flow| flow.error.take()).flatten() {
        notify(handle, &"error".into(), &[error]);
    }
}

/// Call the callbacks of these writes with an error, which it returns if there
/// was such a write.
unsafe fn fail_writes(
    handle: i64,
    which: impl Fn(&Write) -> bool,
    (code, message): (&str, &str),
) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let failed = with_flow(handle, |flow| {
        let (failed, kept) = flow.writes.drain(..).partition::<VecDeque<_>, _>(&which);
        flow.writes = kept;
        failed
            .iter()
            .map(|w| scope.root_nanbox_f64(boxed(w.callback)))
            .collect::<Vec<_>>()
    })
    .filter(|failed| !failed.is_empty())?;
    let error = scope.root_nanbox_f64(build_error_object_with_code(message, Some(code)));
    for callback in failed {
        call(handle, callback.get_nanbox_f64(), &[error.get_nanbox_f64()]);
    }
    Some(error.get_nanbox_f64())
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
            None => f64::from_bits(JSValue::null().bits()),
        }),
        "readableLength" => Some(flow.held_len as f64),
        "writableLength" => Some(flow.queued as f64),
        "writableNeedDrain" => Some(boolean(flow.need_drain)),
        "destroyed" => Some(boolean(flow.destroyed)),
        _ => None,
    })
    .flatten()
}
