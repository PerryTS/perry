//! `ReadableStream.pipeTo` implementation details.

use super::state::{ReaderRef, RsRef, WriterRef, WsRef, rs_rec, with_reader, with_writer, ws_rec};
use super::writable::acquire_writer;
use super::{
    AcquireError, ReadableState, TAG_UNDEFINED, WritableState, acquire_reader, box_promise,
    idalloc, maybe_pull, rejected_type_error, stream_id, stream_value, writable_close_propagating,
    writable_has_backpressure, writable_stream_write,
};
use perry_runtime::{
    ClosureHeader, JSValue, ObjectHeader, Promise, js_nanbox_get_pointer,
    js_object_get_field_by_name, js_promise_new, js_promise_reject, js_promise_resolve,
    js_string_from_bytes,
};

#[derive(Clone, Copy)]
struct PipeLockIds {
    reader_id: usize,
    writer_id: usize,
}

#[derive(Clone, Copy)]
struct PipeState {
    locks: PipeLockIds,
    prevent_close: bool,
    prevent_abort: bool,
    prevent_cancel: bool,
    signal: f64,
    abort_listener: f64,
}

/// pipeTo's AcquireReadableStreamDefaultReader + AcquireWritableStreamDefault-
/// Writer: the same reader and writer records getReader() / getWriter() mint
/// lock the pair for the pipe's life (`release_pipe_locks` releases them). A writable that cannot be locked
/// releases the reader again.
fn acquire_pipe_locks(readable_id: usize, writable_id: usize) -> Result<PipeLockIds, &'static str> {
    let reader = unsafe { acquire_reader(RsRef(readable_id), false) }.map_err(|e| match e {
        AcquireError::Locked => "ReadableStream is locked",
        AcquireError::Missing => "Invalid ReadableStream",
    })?;
    match acquire_writer(WsRef(writable_id)) {
        Ok(writer) => Ok(PipeLockIds {
            reader_id: reader.0,
            writer_id: writer.0,
        }),
        Err(e) => {
            release_pipe_reader(readable_id, reader.0);
            Err(match e {
                AcquireError::Locked => "WritableStream is locked",
                AcquireError::Missing => "Invalid WritableStream",
            })
        }
    }
}

/// ReadableStreamDefaultReaderRelease for a pipe reader: unlock the readable.
/// A second release changes nothing.
fn release_pipe_reader(readable_id: usize, reader_id: usize) {
    if let Some(s) = rs_rec(RsRef(readable_id)).as_deref_mut()
        && s.reader_handle() == Some(reader_id)
    {
        s.set_reader_handle(None);
        s.take_read_requests();
    }
    // The pipe's reader is never handed to JS: unlocking the stream drops
    // the last reference to it.
    with_reader(ReaderRef(reader_id), |r| r.locked = false);
}

/// Release the pipe's reader and writer (ReadableStreamDefaultReaderRelease /
/// WritableStreamDefaultWriterRelease). A duplicate release (close-fulfilled
/// then a late rejection) finds both unlocked and does nothing.
fn release_pipe_locks(readable_id: usize, writable_id: usize, locks: PipeLockIds) {
    release_pipe_reader(readable_id, locks.reader_id);
    if let Some(s) = ws_rec(WsRef(writable_id)).as_deref_mut()
        && s.writer_handle == Some(locks.writer_id)
    {
        s.writer_handle = None;
    }
    with_writer(WriterRef(locks.writer_id), |w| {
        w.locked = false;
        w.shutting_down = true;
    });
}

/// What a pipe step still needs after a call that runs JS (a sink's write,
/// close or abort, a source's cancel): its readable, reader, promise and
/// signal values, rooted across the call and read back (see `state::Held`).
struct HeldPipe<'s> {
    readable: super::state::Held<'s>,
    reader: super::state::Held<'s>,
    promise: perry_runtime::gc::RuntimeHandle<'s>,
    signal: perry_runtime::gc::RuntimeHandle<'s>,
    abort_listener: perry_runtime::gc::RuntimeHandle<'s>,
    /// The writer names the writable.
    _writer: perry_runtime::gc::RuntimeHandle<'s>,
    state: PipeState,
}

type Handler = *const perry_runtime::closure::JsFunctionInfo;

impl<'s> HeldPipe<'s> {
    fn closure(&self, info: Handler, writable_id: usize) -> *mut ClosureHeader {
        self.closure_with_extra(info, writable_id, None)
    }

    fn then(
        &self,
        writable_id: usize,
        target: *mut Promise,
        fulfilled: Option<Handler>,
        rejected: Handler,
    ) {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let target = scope.root_raw_mut_ptr(target);
        let fulfilled = scope.root_raw_mut_ptr(
            fulfilled.map_or(std::ptr::null_mut(), |info| self.closure(info, writable_id)),
        );
        let rejected = self.closure(rejected, writable_id);
        let _ = perry_runtime::promise::js_promise_then(
            target.get_raw_mut_ptr(),
            fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
            rejected,
        );
    }

    fn new(
        scope: &'s perry_runtime::gc::RuntimeHandleScope,
        readable_id: usize,
        promise: *mut Promise,
        state: PipeState,
    ) -> Self {
        Self {
            readable: super::state::Held::new(scope, readable_id),
            reader: super::state::Held::new(scope, state.locks.reader_id),
            promise: scope.root_raw_mut_ptr(promise),
            signal: scope.root_nanbox_f64(state.signal),
            abort_listener: scope.root_nanbox_f64(state.abort_listener),
            _writer: idalloc::pin(scope, state.locks.writer_id),
            state,
        }
    }

    /// The readable, the pipe promise and the state now.
    fn get(&self) -> (usize, *mut Promise, PipeState) {
        let mut state = self.state;
        state.locks.reader_id = self.reader.id();
        state.signal = self.signal.get_nanbox_f64();
        state.abort_listener = self.abort_listener.get_nanbox_f64();
        (self.readable.id(), self.promise.get_raw_mut_ptr(), state)
    }
}

#[inline]
fn promise_from_capture(closure: *const ClosureHeader, idx: u32) -> *mut Promise {
    let bits = perry_runtime::closure::js_closure_get_capture_ptr(closure, idx) as u64;
    perry_runtime::value::js_nanbox_get_pointer(f64::from_bits(bits)) as *mut Promise
}

fn capture_f64(closure: *const ClosureHeader, idx: u32) -> f64 {
    let bits = perry_runtime::closure::js_closure_get_capture_ptr(closure, idx) as u64;
    f64::from_bits(bits)
}

fn pipe_state_from_capture(closure: *const ClosureHeader) -> PipeState {
    PipeState {
        locks: PipeLockIds {
            reader_id: stream_id(capture_f64(closure, 3)),
            writer_id: stream_id(capture_f64(closure, 4)),
        },
        prevent_close: perry_runtime::value::js_is_truthy(capture_f64(closure, 5)) != 0,
        prevent_abort: perry_runtime::value::js_is_truthy(capture_f64(closure, 6)) != 0,
        prevent_cancel: perry_runtime::value::js_is_truthy(capture_f64(closure, 7)) != 0,
        signal: capture_f64(closure, 8),
        abort_listener: capture_f64(closure, 9),
    }
}

extern "C" fn readable_stream_pipe_to_microtask(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe {
        let r_id = stream_id(capture_f64(closure, 0));
        let w_id = stream_id(capture_f64(closure, 1));
        let promise = promise_from_capture(closure, 2);
        pipe_step(r_id, w_id, promise, pipe_state_from_capture(closure));
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_stream_pipe_to_read_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    result: f64,
) -> f64 {
    unsafe {
        let r_id = stream_id(capture_f64(closure, 0));
        let w_id = stream_id(capture_f64(closure, 1));
        let promise = promise_from_capture(closure, 2);
        let state = pipe_state_from_capture(closure);
        if pipe_is_over(promise, stream_id(capture_f64(closure, 4))) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        with_writer(WriterRef(state.locks.writer_id), |w| {
            w.pending_read = std::ptr::null_mut();
        });
        match pipe_iter_result(result) {
            Some((true, _)) => finish_pipe(r_id, w_id, promise, state),
            Some((false, value)) => {
                pipe_write_then_continue(r_id, w_id, promise, state, value, false)
            }
            None => abort_destination_and_reject(r_id, w_id, promise, state, result.to_bits()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

// The pipe owns its writer. Its ready hook resumes the pump in the job
// that clears backpressure. The write rejection handler owns failures.
extern "C" fn pipe_ready(
    closure: *const ClosureHeader,
    this: perry_runtime::closure::JsThis,
    _value: f64,
    fulfilled: f64,
) -> f64 {
    if perry_runtime::value::js_is_truthy(fulfilled) != 0 {
        readable_stream_pipe_to_microtask(closure, this);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_stream_pipe_to_write_fulfilled(
    closure: *const ClosureHeader,
    this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    readable_stream_pipe_to_microtask(closure, this)
}

extern "C" fn readable_stream_pipe_to_close_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe {
        let r_id = stream_id(capture_f64(closure, 0));
        let w_id = stream_id(capture_f64(closure, 1));
        let promise = promise_from_capture(closure, 2);
        if perry_runtime::promise::js_promise_state(promise) != 0 {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let state = pipe_state_from_capture(closure);
        resolve_pipe(r_id, w_id, promise, state, TAG_UNDEFINED);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_stream_pipe_to_read_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        let r_id = stream_id(capture_f64(closure, 0));
        let w_id = stream_id(capture_f64(closure, 1));
        let promise = promise_from_capture(closure, 2);
        if pipe_is_over(promise, stream_id(capture_f64(closure, 4))) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        abort_destination_and_reject(
            r_id,
            w_id,
            promise,
            pipe_state_from_capture(closure),
            reason.to_bits(),
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_stream_pipe_to_write_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        let r_id = stream_id(capture_f64(closure, 0));
        let w_id = stream_id(capture_f64(closure, 1));
        let promise = promise_from_capture(closure, 2);
        if pipe_is_over(promise, stream_id(capture_f64(closure, 4))) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        cancel_source_and_reject(
            r_id,
            w_id,
            promise,
            pipe_state_from_capture(closure),
            reason.to_bits(),
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_stream_pipe_to_aborted(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe {
        let writer_id = stream_id(capture_f64(closure, 4));
        if pipe_is_over(promise_from_capture(closure, 2), writer_id) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let closure = scope.root_raw_mut_ptr(closure as *mut ClosureHeader);
        // A chunk the pipe took is written before it ends. The job that writes
        // it is queued already: the abort goes behind it.
        if pending_read_has_chunk(writer_id) {
            with_writer(WriterRef(writer_id), |w| w.aborts_after_read = true);
            perry_runtime::builtins::js_queue_microtask(
                closure.get_raw_mut_ptr::<ClosureHeader>() as i64
            );
            return f64::from_bits(TAG_UNDEFINED);
        }
        let closure = closure.get_raw_mut_ptr::<ClosureHeader>() as *const ClosureHeader;
        let promise = promise_from_capture(closure, 2);
        let r_id = stream_id(capture_f64(closure, 0));
        let w_id = stream_id(capture_f64(closure, 1));
        let state = pipe_state_from_capture(closure);
        // The signal's reason getter is JS.
        let held = HeldPipe::new(&scope, r_id, promise, state);
        let reason = scope.root_nanbox_u64(pipe_signal_reason(state.signal));
        let drained = perry_runtime::fn_info!(pipe_drained_abort_both, 1; with_declared(1));
        if !shutdown_waits(&held, w_id, &reason, drained) {
            let (r_id, promise, state) = held.get();
            abort_both(r_id, w_id, promise, state, reason.get_nanbox_u64());
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// The read the pipe waits for got a chunk, and the pipe has not run since.
unsafe fn pending_read_has_chunk(writer_id: usize) -> bool {
    let read =
        with_writer(WriterRef(writer_id), |w| w.pending_read).unwrap_or(std::ptr::null_mut());
    if perry_runtime::promise::js_promise_state(read) != 1 {
        return false;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(perry_runtime::promise::js_promise_value(read));
    let key = js_string_from_bytes(b"done".as_ptr(), 4);
    let result = js_nanbox_get_pointer(result.get_nanbox_f64()) as *const ObjectHeader;
    let done = js_object_get_field_by_name(result, key);
    perry_runtime::value::js_is_truthy(f64::from_bits(done.bits())) == 0
}

/// The signal aborted: both streams end. The abort and the cancel run JS, so
/// the pipe's values, the reason and the first action are rooted across them.
unsafe fn abort_both(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
    reason: u64,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = HeldPipe::new(&scope, readable_id, promise, state);
    let reason_root = scope.root_nanbox_u64(reason);
    let mut abort_action = None;
    if !state.prevent_abort && writable_can_abort(writable_id) {
        abort_action = Some(
            scope.root_raw_mut_ptr(super::js_writable_stream_abort_inner(
                stream_value(writable_id),
                f64::from_bits(reason),
                true,
            )),
        );
    }
    let mut cancel_action = None;
    let r_id = held.readable.id();
    if !state.prevent_cancel && readable_can_cancel(r_id) {
        cancel_action = Some(super::js_readable_stream_cancel_inner(
            stream_value(r_id),
            f64::from_bits(reason_root.get_nanbox_u64()),
            true,
        ));
    }
    let (r_id, promise, state) = held.get();
    let mut actions = [std::ptr::null_mut(); 2];
    let mut action_count = 0;
    for action in abort_action
        .map(|a| a.get_raw_mut_ptr::<Promise>())
        .into_iter()
        .chain(cancel_action)
    {
        actions[action_count] = action;
        action_count += 1;
    }
    let reason = reason_root.get_nanbox_u64();
    wait_for_shutdown_actions(
        r_id,
        writable_id,
        promise,
        state,
        reason,
        &actions[..action_count],
    );
}

/// The pipe settled, or its shutdown began: the pump and a second reason to
/// shut down have nothing left to do.
fn pipe_is_over(promise: *mut Promise, writer_id: usize) -> bool {
    perry_runtime::promise::js_promise_state(promise) != 0
        || with_writer(WriterRef(writer_id), |w| w.shutting_down) != Some(false)
}

/// Begin the shutdown. Its action waits for the chunks the pipe wrote: true
/// when `drained`, which captures `reason`, runs it later. A write that fails
/// meanwhile rejects the pipe instead.
unsafe fn shutdown_waits(
    held: &HeldPipe<'_>,
    writable_id: usize,
    reason: &perry_runtime::gc::RuntimeHandle<'_>,
    drained: Handler,
) -> bool {
    let writer = WriterRef(held.state.locks.writer_id);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let last = with_writer(writer, |w| {
        w.shutting_down = true;
        scope.root_raw_mut_ptr(w.last_write)
    });
    let Some(last) = last.filter(|last| !last.get_raw_mut_ptr::<Promise>().is_null()) else {
        return false;
    };
    // A failed write also ends a wait that has not begun.
    if !writable_can_abort(writable_id)
        || perry_runtime::promise::js_promise_state(last.get_raw_mut_ptr()) == 1
    {
        return false;
    }
    let drained =
        scope.root_raw_mut_ptr(held.closure_with_extra(drained, writable_id, Some(reason)));
    let rejected = held.closure_with_extra(
        perry_runtime::fn_info!(readable_stream_pipe_to_shutdown_rejected, 1; with_declared(1)),
        writable_id,
        Some(reason),
    );
    perry_runtime::promise::js_promise_then(
        last.get_raw_mut_ptr(),
        drained.get_raw_mut_ptr::<ClosureHeader>(),
        rejected,
    );
    true
}

/// Read the pipe back from a closure [`shutdown_waits`] made, and run `act`.
unsafe fn after_drain(
    closure: *const ClosureHeader,
    act: unsafe fn(usize, usize, *mut Promise, PipeState, u64),
) -> f64 {
    act(
        stream_id(capture_f64(closure, 0)),
        stream_id(capture_f64(closure, 1)),
        promise_from_capture(closure, 2),
        pipe_state_from_capture(closure),
        capture_f64(closure, 10).to_bits(),
    );
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn pipe_drained_finish(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe { after_drain(closure, resolve_pipe) }
}

extern "C" fn pipe_drained_abort_destination(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe { after_drain(closure, abort_destination) }
}

extern "C" fn pipe_drained_abort_both(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe { after_drain(closure, abort_both) }
}

unsafe fn resolve_pipe(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
    _reason: u64,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = HeldPipe::new(&scope, readable_id, promise, state);
    cleanup_pipe_signal(&held);
    let (readable_id, promise, state) = held.get();
    release_pipe_locks(readable_id, writable_id, state.locks);
    js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED));
}

enum PipeReadStep {
    Chunk(u64),
    Done,
    Pending,
    Error(u64),
}

unsafe fn pipe_next_read(readable_id: usize) -> PipeReadStep {
    match rs_rec(RsRef(readable_id)).as_deref_mut() {
        Some(s) => {
            if let Some(c) = s.pop_chunk() {
                PipeReadStep::Chunk(c)
            } else if s.state == ReadableState::Closed {
                PipeReadStep::Done
            } else if s.state == ReadableState::Errored {
                PipeReadStep::Error(s.error_value())
            } else {
                PipeReadStep::Pending
            }
        }
        None => PipeReadStep::Done,
    }
}

unsafe fn pipe_step(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
) {
    if pipe_is_over(promise, state.locks.writer_id) {
        return;
    }
    if let Some(reason) = writable_pipe_error(writable_id) {
        cancel_source_and_reject(readable_id, writable_id, promise, state, reason);
        return;
    }
    match pipe_next_read(readable_id) {
        PipeReadStep::Chunk(chunk) => {
            pipe_write_then_continue(readable_id, writable_id, promise, state, chunk, true);
        }
        PipeReadStep::Done => {
            finish_pipe(readable_id, writable_id, promise, state);
        }
        PipeReadStep::Error(reason) => {
            abort_destination_and_reject(readable_id, writable_id, promise, state, reason);
        }
        PipeReadStep::Pending => {
            wait_for_next_read(readable_id, writable_id, promise, state);
        }
    }
}

unsafe fn finish_pipe(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = HeldPipe::new(&scope, readable_id, promise, state);
    if state.prevent_close {
        let none = scope.root_nanbox_u64(TAG_UNDEFINED);
        let drained = perry_runtime::fn_info!(pipe_drained_finish, 1; with_declared(1));
        if !shutdown_waits(&held, writable_id, &none, drained) {
            let (readable_id, promise, state) = held.get();
            resolve_pipe(readable_id, writable_id, promise, state, TAG_UNDEFINED);
        }
        return;
    }

    // The close queues behind the writes. It can run the sink's close() (JS).
    with_writer(WriterRef(state.locks.writer_id), |w| w.shutting_down = true);
    let close = scope.root_raw_mut_ptr(writable_close_propagating(writable_id));
    let reason = scope.root_nanbox_u64(TAG_UNDEFINED);
    let fulfilled = scope.root_raw_mut_ptr(held.closure(
        perry_runtime::fn_info!(readable_stream_pipe_to_close_fulfilled, 1; with_declared(1)),
        writable_id,
    ));
    let rejected = held.closure_with_extra(
        perry_runtime::fn_info!(readable_stream_pipe_to_shutdown_rejected, 1; with_declared(1)),
        writable_id,
        Some(&reason),
    );
    perry_runtime::promise::js_promise_then(
        close.get_raw_mut_ptr(),
        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
        rejected,
    );
}

unsafe fn reject_pipe(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
    reason: u64,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = HeldPipe::new(&scope, readable_id, promise, state);
    let reason = scope.root_nanbox_u64(reason);
    cleanup_pipe_signal(&held);
    let (readable_id, promise, state) = held.get();
    release_pipe_locks(readable_id, writable_id, state.locks);
    js_promise_reject(promise, reason.get_nanbox_f64());
}

/// The source errored: the destination aborts once it wrote the chunks it has.
unsafe fn abort_destination_and_reject(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
    reason: u64,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = HeldPipe::new(&scope, readable_id, promise, state);
    let reason = scope.root_nanbox_u64(reason);
    let drained = perry_runtime::fn_info!(pipe_drained_abort_destination, 1; with_declared(1));
    if !shutdown_waits(&held, writable_id, &reason, drained) {
        let (readable_id, promise, state) = held.get();
        let reason = reason.get_nanbox_u64();
        abort_destination(readable_id, writable_id, promise, state, reason);
    }
}

unsafe fn abort_destination(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
    reason: u64,
) {
    if !state.prevent_abort && writable_can_abort(writable_id) {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let held = HeldPipe::new(&scope, readable_id, promise, state);
        let reason_root = scope.root_nanbox_u64(reason);
        let action = super::js_writable_stream_abort_inner(
            stream_value(writable_id),
            f64::from_bits(reason),
            true,
        );
        let (readable_id, promise, state) = held.get();
        let reason = reason_root.get_nanbox_u64();
        wait_for_shutdown_actions(readable_id, writable_id, promise, state, reason, &[action]);
        return;
    }
    reject_pipe(readable_id, writable_id, promise, state, reason);
}

/// The destination ended: nothing is left to wait for there.
unsafe fn cancel_source_and_reject(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
    reason: u64,
) {
    with_writer(WriterRef(state.locks.writer_id), |w| w.shutting_down = true);
    if !state.prevent_cancel && readable_can_cancel(readable_id) {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let held = HeldPipe::new(&scope, readable_id, promise, state);
        let reason_root = scope.root_nanbox_u64(reason);
        let action = super::js_readable_stream_cancel_inner(
            stream_value(readable_id),
            f64::from_bits(reason),
            true,
        );
        let (readable_id, promise, state) = held.get();
        let reason = reason_root.get_nanbox_u64();
        wait_for_shutdown_actions(readable_id, writable_id, promise, state, reason, &[action]);
        return;
    }
    reject_pipe(readable_id, writable_id, promise, state, reason);
}

extern "C" fn readable_stream_pipe_to_shutdown_fulfilled(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _value: f64,
) -> f64 {
    unsafe {
        let promise = promise_from_capture(closure, 2);
        if perry_runtime::promise::js_promise_state(promise) != 0 {
            return f64::from_bits(TAG_UNDEFINED);
        }
        reject_pipe(
            stream_id(capture_f64(closure, 0)),
            stream_id(capture_f64(closure, 1)),
            promise,
            pipe_state_from_capture(closure),
            capture_f64(closure, 10).to_bits(),
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn readable_stream_pipe_to_shutdown_rejected(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    unsafe {
        let promise = promise_from_capture(closure, 2);
        if perry_runtime::promise::js_promise_state(promise) != 0 {
            return f64::from_bits(TAG_UNDEFINED);
        }
        reject_pipe(
            stream_id(capture_f64(closure, 0)),
            stream_id(capture_f64(closure, 1)),
            promise,
            pipe_state_from_capture(closure),
            reason.to_bits(),
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

unsafe fn wait_for_shutdown_actions(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
    reason: u64,
    actions: &[*mut Promise],
) {
    if actions.is_empty() {
        reject_pipe(readable_id, writable_id, promise, state, reason);
        return;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = HeldPipe::new(&scope, readable_id, promise, state);
    let reason = scope.root_nanbox_u64(reason);
    let action = if actions.len() == 1 {
        actions[0]
    } else {
        let actions: perry_runtime::gc::RootedSlice<'_> =
            actions.iter().map(|p| scope.root_raw_mut_ptr(*p)).collect();
        let values = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(actions.len() as u32));
        for action in actions.iter() {
            perry_runtime::js_array_push(
                values.get_raw_mut_ptr(),
                JSValue::pointer(action.get_raw_mut_ptr::<u8>()),
            );
        }
        perry_runtime::promise::js_promise_all(values.get_raw_mut_ptr())
    };
    let action = scope.root_raw_mut_ptr(action);
    let fulfilled = scope.root_raw_mut_ptr(held.closure_with_extra(
        perry_runtime::fn_info!(readable_stream_pipe_to_shutdown_fulfilled, 1; with_declared(1)),
        writable_id,
        Some(&reason),
    ));
    let rejected = held.closure_with_extra(
        perry_runtime::fn_info!(readable_stream_pipe_to_shutdown_rejected, 1; with_declared(1)),
        writable_id,
        Some(&reason),
    );
    let _ = perry_runtime::promise::js_promise_then(
        action.get_raw_mut_ptr(),
        fulfilled.get_raw_mut_ptr::<ClosureHeader>(),
        rejected,
    );
}

fn readable_can_cancel(readable_id: usize) -> bool {
    rs_rec(RsRef(readable_id))
        .as_deref()
        .map(|stream| stream.state == ReadableState::Readable)
        .unwrap_or(false)
}

fn writable_can_abort(writable_id: usize) -> bool {
    ws_rec(WsRef(writable_id))
        .as_deref()
        .map(|stream| stream.state == WritableState::Writable)
        .unwrap_or(false)
}

unsafe fn writable_pipe_error(writable_id: usize) -> Option<u64> {
    let state = ws_rec(WsRef(writable_id))
        .as_deref()
        .map(|stream| (stream.state, stream.error_value, stream.close_requested()));
    match state {
        Some((WritableState::Erroring | WritableState::Errored, reason, _)) => Some(reason),
        Some((_, _, true)) | Some((WritableState::Closed, ..)) => {
            Some(super::make_type_error_with_code(
                "Invalid state: WritableStream is closed",
                "ERR_INVALID_STATE",
            ))
        }
        _ => None,
    }
}

unsafe fn schedule_pipe_step(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
) {
    let closure = pipe_closure(
        perry_runtime::fn_info!(readable_stream_pipe_to_microtask, 0; with_declared(0)),
        readable_id,
        writable_id,
        promise,
        state,
    );
    perry_runtime::builtins::js_queue_microtask(closure as i64);
}

/// Write `chunk`, then read on. The source may want another chunk when this
/// one was `queued`: its `pull()` can end the pipe, so the write goes first.
unsafe fn pipe_write_then_continue(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
    chunk: u64,
    queued: bool,
) {
    // The write runs the sink's write() (JS).
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = HeldPipe::new(&scope, readable_id, promise, state);
    let write = scope.root_raw_mut_ptr(writable_stream_write(
        writable_id,
        state.locks.writer_id,
        f64::from_bits(chunk),
    ));
    with_writer(WriterRef(state.locks.writer_id), |w| {
        w.last_write = write.get_raw_mut_ptr()
    });
    if queued {
        maybe_pull(held.readable.id());
    }
    let ends = pipe_is_over(held.promise.get_raw_mut_ptr(), state.locks.writer_id)
        || with_writer(WriterRef(state.locks.writer_id), |w| w.aborts_after_read) == Some(true);
    let status = perry_runtime::promise::js_promise_state(write.get_raw_mut_ptr());
    let (empty, open) = rs_rec(RsRef(held.readable.id()))
        .map(|s| (s.chunks_empty(), s.state == ReadableState::Readable))
        .unwrap_or((true, false));

    // The next read waits for room in the sink's queue alone, not for this
    // write. The last write gates shutdown.
    let mut resume = !ends && status == 0 && (open || !empty);
    let mut parked = false;
    if resume && writable_has_backpressure(writable_id) {
        // Allocate before borrowing the ready pointer.
        let completion = scope.root_raw_mut_ptr(held.closure(
            perry_runtime::fn_info!(pipe_ready, 2; with_declared(2)),
            writable_id,
        ));
        let ready = super::js_writer_ready(stream_value(state.locks.writer_id));
        parked = perry_runtime::promise::try_attach_step_completion(
            ready,
            completion.get_raw_mut_ptr::<ClosureHeader>(),
        );
        resume = false;
    }
    let fulfilled = (!parked && !resume).then(|| {
        perry_runtime::fn_info!(readable_stream_pipe_to_write_fulfilled, 1; with_declared(1))
    });
    held.then(
        writable_id,
        write.get_raw_mut_ptr(),
        fulfilled,
        perry_runtime::fn_info!(readable_stream_pipe_to_write_rejected, 1; with_declared(1)),
    );
    if resume {
        let (readable_id, promise, state) = held.get();
        // Park immediately so the next tee delivery finds a waiting read.
        // Yield between buffered writes to avoid bunching them in one job.
        if empty && open {
            wait_for_next_read(readable_id, writable_id, promise, state);
        } else {
            schedule_pipe_step(readable_id, writable_id, promise, state);
        }
    }
}

unsafe fn wait_for_next_read(
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = HeldPipe::new(&scope, readable_id, promise, state);
    let read = scope.root_raw_mut_ptr(js_promise_new());
    if let Some(s) = rs_rec(RsRef(held.readable.id())).as_deref_mut() {
        if s.state == ReadableState::Readable {
            s.push_read_request(read.get_raw_mut_ptr());
        } else if s.state == ReadableState::Closed {
            let result = pipe_iter_result_object(TAG_UNDEFINED, true);
            js_promise_resolve(read.get_raw_mut_ptr(), f64::from_bits(result));
        } else {
            js_promise_reject(read.get_raw_mut_ptr(), f64::from_bits(s.error_value()));
        }
    } else {
        let result = pipe_iter_result_object(TAG_UNDEFINED, true);
        js_promise_resolve(read.get_raw_mut_ptr(), f64::from_bits(result));
    }
    with_writer(WriterRef(state.locks.writer_id), |w| {
        w.pending_read = read.get_raw_mut_ptr();
    });
    held.then(
        writable_id,
        read.get_raw_mut_ptr(),
        Some(perry_runtime::fn_info!(readable_stream_pipe_to_read_fulfilled, 1; with_declared(1))),
        perry_runtime::fn_info!(readable_stream_pipe_to_read_rejected, 1; with_declared(1)),
    );
    maybe_pull(held.readable.id());
}

unsafe fn pipe_iter_result(result: f64) -> Option<(bool, u64)> {
    let jsval = JSValue::from_bits(result.to_bits());
    if !jsval.is_pointer() {
        return None;
    }
    let obj = js_nanbox_get_pointer(result) as *const ObjectHeader;
    if obj.is_null() {
        return None;
    }
    let done_key = js_string_from_bytes(b"done".as_ptr(), 4);
    let value_key = js_string_from_bytes(b"value".as_ptr(), 5);
    let done = js_object_get_field_by_name(obj, done_key);
    let value = js_object_get_field_by_name(obj, value_key);
    Some((
        perry_runtime::value::js_is_truthy(f64::from_bits(done.bits())) != 0,
        value.bits(),
    ))
}

unsafe fn pipe_iter_result_object(value_bits: u64, done: bool) -> u64 {
    perry_runtime::iter_result::make_iter_result(JSValue::from_bits(value_bits), done).to_bits()
}

fn pipe_closure(
    info: *const perry_runtime::closure::JsFunctionInfo,
    readable_id: usize,
    writable_id: usize,
    promise: *mut Promise,
    state: PipeState,
) -> *mut perry_runtime::ClosureHeader {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    HeldPipe::new(&scope, readable_id, promise, state).closure(info, writable_id)
}

impl HeldPipe<'_> {
    fn closure_with_extra(
        &self,
        info: Handler,
        writable_id: usize,
        reason: Option<&perry_runtime::gc::RuntimeHandle<'_>>,
    ) -> *mut ClosureHeader {
        #[cfg(test)]
        super::pipe_gc::collect_at(super::pipe_gc::Point::PipeClosure);
        let closure =
            perry_runtime::closure::js_closure_alloc(info, if reason.is_some() { 11 } else { 10 });
        let (readable_id, promise, state) = self.get();
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            0,
            stream_value(readable_id).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            1,
            stream_value(writable_id).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            2,
            box_promise(promise).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            3,
            stream_value(state.locks.reader_id).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            4,
            stream_value(state.locks.writer_id).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            5,
            (if state.prevent_close { 1.0 } else { 0.0f64 }).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            6,
            (if state.prevent_abort { 1.0 } else { 0.0f64 }).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            7,
            (if state.prevent_cancel { 1.0 } else { 0.0f64 }).to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            8,
            state.signal.to_bits() as i64,
        );
        perry_runtime::closure::js_closure_set_capture_ptr(
            closure,
            9,
            state.abort_listener.to_bits() as i64,
        );
        if let Some(reason) = reason {
            perry_runtime::closure::js_closure_set_capture_ptr(
                closure,
                10,
                reason.get_nanbox_u64() as i64,
            );
        }
        closure
    }
}

/// Acquire both locks before starting the pump. A buffered chunk enters
/// the writer queue in this turn, even if the sink is still starting.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_pipe_to(
    readable_handle: f64,
    writable_handle: f64,
    options: f64,
) -> *mut Promise {
    // The option getters are JS and may move the readable (a GC object) and
    // the options object: both are rooted across them, and every option is
    // read before the locks are taken, in node's (and WebIDL's) order:
    // preventAbort, preventCancel, preventClose, signal.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let readable = super::state::Held::new(&scope, stream_id(readable_handle));
    let options = scope.root_nanbox_f64(options);
    let prevent_abort = pipe_option_truthy(options.get_nanbox_f64(), b"preventAbort");
    let prevent_cancel = pipe_option_truthy(options.get_nanbox_f64(), b"preventCancel");
    let prevent_close = pipe_option_truthy(options.get_nanbox_f64(), b"preventClose");
    let signal = scope.root_nanbox_f64(pipe_option_value(options.get_nanbox_f64(), b"signal"));
    let w_id = stream_id(writable_handle);

    if signal.get_nanbox_f64().to_bits() != TAG_UNDEFINED
        && pipe_signal_ptr(signal.get_nanbox_f64()).is_none()
    {
        return rejected_type_error("The options.signal property must be an AbortSignal");
    }

    let locks = match acquire_pipe_locks(readable.id(), w_id) {
        Ok(locks) => locks,
        Err(message) => return rejected_type_error(message),
    };
    if let Some(s) = rs_rec(RsRef(readable.id())).as_deref_mut() {
        s.disturbed = true;
    }
    // From here every allocation (the promise, the abort listener, its event
    // name, the listener's registration) can move the readable, its reader,
    // the signal, the promise and the listener: each is read back from its
    // root. (The writer is a band id.)
    let reader = super::state::Held::new(&scope, locks.reader_id);
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::PromiseBirth);
    let promise = scope.root_raw_mut_ptr(js_promise_new());
    let state = |abort_listener: f64| PipeState {
        locks: PipeLockIds {
            reader_id: reader.id(),
            writer_id: locks.writer_id,
        },
        prevent_close,
        prevent_abort,
        prevent_cancel,
        signal: signal.get_nanbox_f64(),
        abort_listener,
    };
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let mut listener = None;
    if pipe_signal_ptr(signal.get_nanbox_f64()).is_some() {
        let abort = js_string_from_bytes(b"abort".as_ptr(), 5);
        let abort = scope.root_nanbox_u64(JSValue::string_ptr(abort).bits());
        let closure = scope.root_raw_mut_ptr(pipe_closure(
            perry_runtime::fn_info!(readable_stream_pipe_to_aborted, 0; with_declared(0)),
            readable.id(),
            w_id,
            promise.get_raw_mut_ptr(),
            state(undefined),
        ));
        let closure_ptr = closure.get_raw_mut_ptr::<ClosureHeader>();
        let abort_listener = JSValue::pointer(closure_ptr as *const u8).bits();
        perry_runtime::closure::js_closure_set_capture_ptr(closure_ptr, 9, abort_listener as i64);
        if let Some(signal_ptr) = pipe_signal_ptr(signal.get_nanbox_f64()) {
            perry_runtime::event_target_hook_slots::js_abort_signal_add_listener(
                signal_ptr,
                abort.get_nanbox_f64(),
                f64::from_bits(abort_listener),
            );
        }
        if pipe_signal_ptr(signal.get_nanbox_f64()).is_some_and(|signal_ptr| {
            perry_runtime::event_target_hook_slots::js_abort_signal_is_aborted(signal_ptr) != 0
        }) {
            // The abort and the cancel run JS: the returned promise is rooted.
            readable_stream_pipe_to_aborted(
                closure.get_raw_mut_ptr::<ClosureHeader>(),
                perry_runtime::closure::JsThis::UNDEFINED,
            );
            return promise.get_raw_mut_ptr();
        }
        listener = Some(closure);
    }
    let state = state(listener.map_or(undefined, |closure| {
        f64::from_bits(JSValue::pointer(closure.get_raw_mut_ptr::<u8>()).bits())
    }));

    // A destination that errors cancels the source at once, also while the
    // pipe waits for a chunk that may never come.
    let held = HeldPipe::new(&scope, readable.id(), promise.get_raw_mut_ptr(), state);
    held.then(
        w_id,
        super::js_writer_closed(stream_value(locks.writer_id)),
        None,
        perry_runtime::fn_info!(readable_stream_pipe_to_write_rejected, 1; with_declared(1)),
    );
    let (r_id, pipe, state) = held.get();

    // Shutdown waits for pending writes (a promise job even for an empty
    // stream). A ready sink's write or size algorithm can run JS immediately.
    if rs_rec(RsRef(r_id)).is_some_and(|s| !s.chunks_empty()) {
        pipe_step(r_id, w_id, pipe, state);
    } else {
        schedule_pipe_step(r_id, w_id, pipe, state);
    }
    promise.get_raw_mut_ptr()
}

unsafe fn pipe_signal_ptr(signal: f64) -> Option<*mut ObjectHeader> {
    let ptr = perry_runtime::event_target_hook_slots::js_abort_signal_resolve_ptr(signal);
    (!ptr.is_null()).then_some(ptr)
}

unsafe fn pipe_signal_reason(signal: f64) -> u64 {
    let reason = perry_runtime::value::js_get_property(signal, b"reason".as_ptr() as i64, 6);
    if reason.to_bits() == TAG_UNDEFINED {
        perry_runtime::event_target_hook_slots::js_abort_error_value().to_bits()
    } else {
        reason.to_bits()
    }
}

unsafe fn cleanup_pipe_signal(held: &HeldPipe<'_>) {
    if held.state.abort_listener.to_bits() == TAG_UNDEFINED {
        return;
    }
    let abort = js_string_from_bytes(b"abort".as_ptr(), 5);
    let (_, _, state) = held.get();
    let Some(signal_ptr) = pipe_signal_ptr(state.signal) else {
        return;
    };
    let abort_value = f64::from_bits(JSValue::string_ptr(abort).bits());
    perry_runtime::event_target_hook_slots::js_abort_signal_remove_listener(
        signal_ptr,
        abort_value,
        state.abort_listener,
    );
}

pub(super) unsafe fn pipe_option_truthy(options: f64, name: &[u8]) -> bool {
    let value = pipe_option_value(options, name);
    perry_runtime::value::js_is_truthy(value) != 0
}

unsafe fn pipe_option_value(options: f64, name: &[u8]) -> f64 {
    perry_runtime::value::js_get_property(options, name.as_ptr() as i64, name.len() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streams::{alloc_readable, alloc_writable};

    extern "C" fn pending_abort_action(
        closure: *const ClosureHeader,
        _this: perry_runtime::closure::JsThis,
        _reason: f64,
    ) -> f64 {
        let promise = perry_runtime::closure::closure_capture_ref(closure, 0) as *mut Promise;
        box_promise(promise)
    }

    #[test]
    fn buffered_pipe_queues_its_first_write_before_start_settles() {
        let _serial = crate::streams::tests::serial_guard();
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let sink = unsafe {
            crate::streams::js_writable_stream_new(undefined, undefined, undefined, undefined, 1.0)
        };
        let source = alloc_readable(0, 0, 0, 1.0);
        {
            let mut s = rs_rec(RsRef(source)).unwrap();
            s.push_chunk(42.0_f64.to_bits(), 1.0);
            s.state = ReadableState::Closed;
        }
        let pipe = unsafe { js_readable_stream_pipe_to(stream_value(source), sink, undefined) };
        assert!(rs_rec(RsRef(source)).unwrap().chunks_empty());
        {
            let writer = ws_rec(WsRef(stream_id(sink))).unwrap();
            assert_eq!(writer.write_queue.len(), 1);
            assert_eq!(writer.write_queue[0].0, 42.0_f64.to_bits());
        }
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let pipe = scope.root_raw_mut_ptr(pipe);
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(
            perry_runtime::promise::js_promise_state(pipe.get_raw_mut_ptr()),
            1
        );
    }

    #[test]
    fn pipe_locks_are_real_reader_and_writer_records_released_once() {
        use crate::streams::state::{with_reader, with_writer};
        let _serial = crate::streams::tests::serial_guard();
        let readable = alloc_readable(0, 0, 0, 1.0);
        let writable = alloc_writable(0, 0, 0, 1.0);
        let locks = acquire_pipe_locks(readable, writable).unwrap();
        assert_eq!(
            with_reader(ReaderRef(locks.reader_id), |r| (r.stream_handle, r.locked)),
            Some((readable, true))
        );
        assert_eq!(
            with_writer(WriterRef(locks.writer_id), |w| (w.stream_handle, w.locked)),
            Some((writable, true))
        );
        assert_eq!(
            acquire_pipe_locks(readable, writable).err(),
            Some("ReadableStream is locked")
        );
        release_pipe_locks(readable, writable, locks);
        // A stale duplicate release (close-fulfilled then a late rejection)
        // finds both released.
        release_pipe_locks(readable, writable, locks);
        assert_eq!(
            with_reader(ReaderRef(locks.reader_id), |r| r.locked),
            Some(false)
        );
        assert_eq!(
            with_writer(WriterRef(locks.writer_id), |w| w.locked),
            Some(false)
        );
        assert!(rs_rec(RsRef(readable)).unwrap().reader_handle().is_none());
        assert!(ws_rec(WsRef(writable)).unwrap().writer_handle.is_none());
    }

    #[test]
    fn source_error_respects_prevent_abort() {
        let _serial = crate::streams::tests::serial_guard();
        for prevent_abort in [false, true] {
            let readable = alloc_readable(0, 0, 0, 1.0);
            let writable = alloc_writable(0, 0, 0, 1.0);
            let locks = acquire_pipe_locks(readable, writable).unwrap();
            let promise = js_promise_new();
            let state = PipeState {
                locks,
                prevent_close: false,
                prevent_abort,
                prevent_cancel: false,
                signal: f64::from_bits(TAG_UNDEFINED),
                abort_listener: f64::from_bits(TAG_UNDEFINED),
            };

            unsafe {
                abort_destination_and_reject(readable, writable, promise, state, TAG_UNDEFINED)
            };

            if prevent_abort {
                assert_eq!(perry_runtime::promise::js_promise_state(promise), 2);
            } else {
                assert_eq!(perry_runtime::promise::js_promise_state(promise), 0);
                assert_eq!(
                    rs_rec(RsRef(readable)).as_deref().unwrap().reader_handle(),
                    Some(locks.reader_id)
                );
                assert_eq!(
                    ws_rec(WsRef(writable)).as_deref().unwrap().writer_handle,
                    Some(locks.writer_id)
                );
                perry_runtime::promise::js_promise_run_microtasks();
                assert_eq!(perry_runtime::promise::js_promise_state(promise), 2);
                assert!(
                    rs_rec(RsRef(readable))
                        .as_deref()
                        .unwrap()
                        .reader_handle()
                        .is_none()
                );
                assert!(
                    ws_rec(WsRef(writable))
                        .as_deref()
                        .unwrap()
                        .writer_handle
                        .is_none()
                );
            }
            let writable_state = ws_rec(WsRef(writable)).as_deref().unwrap().state;
            assert!(if prevent_abort {
                writable_state == WritableState::Writable
            } else {
                writable_state == WritableState::Errored
            });
        }
    }

    #[test]
    fn pipe_keeps_locks_until_async_abort_settles() {
        let _serial = crate::streams::tests::serial_guard();
        let action = js_promise_new();
        let callback = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(pending_abort_action, 1; with_declared(1)),
            1,
        );
        perry_runtime::closure::closure_set_capture_ref(callback, 0, action as i64);
        let readable = alloc_readable(0, 0, 0, 1.0);
        let writable = alloc_writable(0, 0, callback as i64, 1.0);
        let locks = acquire_pipe_locks(readable, writable).unwrap();
        let promise = js_promise_new();
        let state = PipeState {
            locks,
            prevent_close: false,
            prevent_abort: false,
            prevent_cancel: false,
            signal: f64::from_bits(TAG_UNDEFINED),
            abort_listener: f64::from_bits(TAG_UNDEFINED),
        };

        unsafe { abort_destination_and_reject(readable, writable, promise, state, TAG_UNDEFINED) };
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(perry_runtime::promise::js_promise_state(promise), 0);
        assert_eq!(
            rs_rec(RsRef(readable)).as_deref().unwrap().reader_handle(),
            Some(locks.reader_id)
        );
        assert_eq!(
            ws_rec(WsRef(writable)).as_deref().unwrap().writer_handle,
            Some(locks.writer_id)
        );

        js_promise_resolve(action, f64::from_bits(TAG_UNDEFINED));
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(perry_runtime::promise::js_promise_state(promise), 2);
        assert!(
            rs_rec(RsRef(readable))
                .as_deref()
                .unwrap()
                .reader_handle()
                .is_none()
        );
        assert!(
            ws_rec(WsRef(writable))
                .as_deref()
                .unwrap()
                .writer_handle
                .is_none()
        );
    }
}
