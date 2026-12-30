use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::iter_result::iterator_result;

const READABLE_ITERATOR_SHAPE_ID: u32 = 0x7FFF_FF60;
const READABLE_ITERATOR_STREAM_KEY: &[u8] = b"__perryReadableIteratorStream";
/// Set when a pull came after `destroy()`.
const READABLE_ITERATOR_LATE_KEY: &[u8] = b"__perryReadableIteratorLate";
const READABLE_ITERATOR_INDEX_KEY: &[u8] = b"__perryReadableIteratorIndex";
/// The answer of the last call that was queued behind another one.
const READABLE_ITERATOR_TAIL_KEY: &[u8] = b"__perryReadableIteratorTail";
const READABLE_ITERATOR_DONE_KEY: &[u8] = b"__perryReadableIteratorDone";
const READABLE_ITERATOR_DESTROY_ON_RETURN_KEY: &[u8] = b"__perryReadableIteratorDestroyOnReturn";
// True-async iterator state (replaces the old block-draining snapshot model).
// The iterator attaches PERSISTENT `data`/`end`/`error` listeners on the stream
// and buffers delivered chunks into this iterator-local queue; `next()` pulls
// from the queue or returns a pending promise resolved by the next event. This
// suspends on the event loop instead of synchronously spinning macrotasks, so
// it neither re-enters unrelated work nor prematurely ends a live stream.
const READABLE_ITERATOR_QUEUE_KEY: &[u8] = b"__perryReadableIteratorQueue";
const READABLE_ITERATOR_PENDING_KEY: &[u8] = b"__perryReadableIteratorPending";
const READABLE_ITERATOR_ENDED_KEY: &[u8] = b"__perryReadableIteratorEnded";
const READABLE_ITERATOR_ERROR_KEY: &[u8] = b"__perryReadableIteratorError";
const READABLE_ITERATOR_ATTACHED_KEY: &[u8] = b"__perryReadableIteratorAttached";
/// See [`left_by_loop`].
const READABLE_LEFT_KEY: &[u8] = b"__perryReadableLeftByLoop";
/// The iterator feeds a stage of `pipeline()` or `compose()`.
const READABLE_ITERATOR_STAGE_KEY: &[u8] = b"__perryReadableIteratorStage";
/// The listener [`hold_error_listener`] gave the iterated stream.
const READABLE_ITERATOR_HOLDS_ERROR_KEY: &[u8] = b"__perryReadableIteratorHoldsError";
/// Marks a readable that is NOT a node:stream Readable — an `fs` read stream or a
/// child's `stdout`/`stderr`. Those keep their own listener registry and stay
/// paused until `resume()` is called on the object itself, so the iterator has to
/// start their flow through the public method rather than node:stream's internal one.
const FOREIGN_READABLE_KEY: &[u8] = b"__perryForeignReadable";
/// #9400: marks a readable whose listener registry is NOT node:stream's — it is
/// reachable only through the object's own `on`/`off` methods. `process.stdin`
/// is the case: its `data`/`end` listeners live in perry-stdlib's readline
/// registry and are fired by the stdin pump, so listeners filed directly into
/// node:stream's hidden listener arrays (what `add_stream_listener_for_event`
/// does) would never be called. With this flag the iterator attaches and
/// detaches through `stream.on(...)` / `stream.off(...)` instead.
const METHOD_LISTENER_READABLE_KEY: &[u8] = b"__perryMethodListenerReadable";
const READABLE_ITERATOR_DATA_CB_KEY: &[u8] = b"__perryReadableIteratorDataCb";
const READABLE_ITERATOR_END_CB_KEY: &[u8] = b"__perryReadableIteratorEndCb";
const READABLE_ITERATOR_CLOSE_CB_KEY: &[u8] = b"__perryReadableIteratorCloseCb";
const READABLE_ITERATOR_ERROR_CB_KEY: &[u8] = b"__perryReadableIteratorErrorCb";

fn readable_iterator_done() -> f64 {
    resolved_promise(iterator_result(f64::from_bits(TAG_UNDEFINED), true))
}

extern "C" fn ns_readable_iterator_chunk_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let outer = crate::closure::closure_capture_ref(closure, 0) as *mut crate::promise::Promise;
    if !outer.is_null() {
        crate::promise::js_promise_resolve(outer, iterator_result(value, false));
    }
    f64::from_bits(TAG_UNDEFINED)
}

use crate::promise::then::finally_cleanup_reject as ns_readable_iterator_chunk_rejected;

/// What [`Slot::SourceRead`] holds: a closure that only keeps the last iterator
/// that read from the source, and the promise of its read that waits. An
/// iterator has one for all its reads.
const READ_ITERATOR: u32 = 0;
const READ_PROMISE: u32 = 1;
/// A `'data'` listener or a pipe is there too. node's loop is a `'readable'`
/// listener, which stops the flow, and each `read()` emits `'data'`. Null when
/// only a direct `read()` came.
const READ_EMITS: u32 = 2;

extern "C" fn no_job(_: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn promise_ptr(value: f64) -> *mut crate::promise::Promise {
    crate::value::js_nanbox_get_pointer(value) as *mut _
}

fn is_waiting(promise: f64) -> bool {
    crate::promise::js_value_is_promise(promise) != 0
        && crate::promise::js_promise_state(promise_ptr(promise)) == 0
}

/// The iterator and the promise of the read that waits for the source. There is
/// one at most: the others are queued behind it.
fn source_read(stream: f64) -> Option<[f64; 2]> {
    let read = get_hidden_value(stream, Slot::SourceRead)?;
    let read = raw_ptr_from_value(read) as *const ClosureHeader;
    let [iterator, read] =
        [READ_ITERATOR, READ_PROMISE].map(|i| js_closure_get_capture_f64(read, i));
    is_waiting(read).then_some([iterator, read])
}

fn read_record(stream: f64) -> Option<*mut ClosureHeader> {
    get_hidden_value(stream, Slot::SourceRead).map(|read| raw_ptr_from_value(read) as *mut _)
}

/// The record of the reads of `iterator`, made when it was not the last to read.
fn own_read_record(iterator: &RuntimeHandle<'_>, stream: &RuntimeHandle<'_>) -> *mut ClosureHeader {
    let s = || stream.get_nanbox_f64();
    if let Some(read) = read_record(s())
        && js_closure_get_capture_f64(read, READ_ITERATOR).to_bits() == iterator.get_nanbox_u64()
    {
        return read;
    }
    let scope = RuntimeHandleScope::new();
    let event = literal_string_value(b"data");
    let emits = stream_listener_count_for_event(s(), event) > 0
        || crate::array::js_array_length(raw_ptr_from_value(pipe_destinations(s())) as *const _)
            > 0;
    let emits = scope.root_nanbox_f64(f64::from_bits(if emits { TAG_TRUE } else { TAG_FALSE }));
    let none = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    let info = crate::fn_info!(no_job, 0);
    let read = rooted_closure(&scope, info, &[iterator, &none, &emits]);
    set_hidden_value(s(), Slot::SourceRead, read.get_nanbox_f64());
    raw_ptr_from_value(read.get_nanbox_f64()) as *mut ClosureHeader
}

/// The promise of a new read of `iterator`, which waits for the source.
fn wait_for_source(iterator: &RuntimeHandle<'_>, stream: &RuntimeHandle<'_>) -> f64 {
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(crate::promise::js_promise_new());
    let read = own_read_record(iterator, stream);
    js_closure_set_capture_f64(read, READ_PROMISE, promise.with_const_ptr(box_pointer));
    promise.with_const_ptr(box_pointer)
}

/// An iterator that is not over is the last one that read the source.
pub(super) fn loop_reads(stream: f64) -> bool {
    read_record(stream)
        .is_some_and(|read| !iterator_is_done(js_closure_get_capture_f64(read, READ_ITERATOR)))
}

/// A `'data'` listener, a pipe or `resume()` came while a loop reads the source.
/// `false` without such a loop: the stream may flow.
pub(super) fn note_data_reader(stream: f64) -> bool {
    let Some(read) = read_record(stream) else {
        return false;
    };
    if iterator_is_done(js_closure_get_capture_f64(read, READ_ITERATOR)) {
        return false;
    }
    js_closure_set_capture_f64(read, READ_EMITS, f64::from_bits(TAG_TRUE));
    if stream_hidden_ended(stream) {
        // node's `resume()` ends with a `read(0)`, which finds the end.
        super::read_more::schedule_read_zero(stream);
    }
    true
}

/// `read()` was called while a loop reads the source.
pub(super) fn note_direct_read(stream: f64) {
    if let Some(read) = read_record(stream)
        && js_closure_get_capture_f64(read, READ_EMITS).to_bits() == TAG_FALSE
    {
        js_closure_set_capture_f64(read, READ_EMITS, f64::from_bits(TAG_NULL));
    }
}

/// The `'data'` of a chunk that a loop took.
fn emit_read_chunk(stream: &RuntimeHandle<'_>, chunk: &RuntimeHandle<'_>) {
    let emits = |read: *mut ClosureHeader| {
        js_closure_get_capture_f64(read, READ_EMITS).to_bits() == TAG_TRUE
    };
    if read_record(stream.get_nanbox_f64()).is_some_and(emits) {
        emit_readable_data_unchecked(stream.get_nanbox_f64(), chunk.get_nanbox_f64());
    }
}

/// The loop is over, and its stream stays: whoever listens gets the rest.
fn leave_source(iterator: f64) {
    let stream = crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY);
    let Some(stream) = get_hidden_value(iterator, stream) else {
        return;
    };
    let Some(read) = read_record(stream) else {
        return;
    };
    if js_closure_get_capture_f64(read, READ_ITERATOR).to_bits() == iterator.to_bits()
        && js_closure_get_capture_f64(read, READ_EMITS).to_bits() == TAG_TRUE
    {
        resume_readable_stream(stream);
    }
}

/// The source gave `chunk`, and nothing is buffered in front of it. `false` when
/// no read waits.
pub(super) fn give_to_waiting_read(stream: f64, chunk: f64) -> bool {
    let Some([iterator, read]) = source_read(stream) else {
        return false;
    };
    let scope = RuntimeHandleScope::new();
    let [chunk, read] = [chunk, read].map(|value| scope.root_nanbox_f64(value));
    let stream = scope.root_nanbox_f64(stream);
    note_yield(iterator);
    mark_disturbed(stream.get_nanbox_f64());
    resolve_pull(promise_ptr(read.get_nanbox_f64()), chunk.get_nanbox_f64());
    emit_read_chunk(&stream, &chunk);
    true
}

/// The same for a stream whose chunks go through its buffer and its decoder.
pub(super) fn read_for_waiting_read(stream: f64) {
    let Some([_, read]) = source_read(stream) else {
        return;
    };
    let scope = RuntimeHandleScope::new();
    let read = scope.root_nanbox_f64(read);
    let stream = scope.root_nanbox_f64(stream);
    let chunk = read_stream_available_default(stream.get_nanbox_f64());
    if chunk.to_bits() != TAG_NULL && is_waiting(read.get_nanbox_f64()) {
        give_to_waiting_read(stream.get_nanbox_f64(), chunk);
    }
}

/// The source ended after `destroy()`, which counts while node would not have
/// closed the stream yet.
pub(super) fn end_after_destroy(stream: f64) {
    if source_can_still_end(stream) {
        mark_readable_eof(stream);
    }
    settle_at_close(stream);
}

/// The stream is destroyed. A read that waits for a source that can still end
/// goes on waiting, and any other one is settled behind `'close'`.
pub(super) fn note_destroyed(stream: f64) {
    if source_read(stream).is_none() {
        return;
    }
    if has_truthy_hidden(stream, hidden_ended_key()) || !source_can_still_end(stream) {
        queue_settle(stream);
    }
}

fn queue_settle(stream: f64) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let tick = rooted_closure(&scope, crate::fn_info!(settle_job, 0), &[&stream]);
    let tick = raw_ptr_from_value(tick.get_nanbox_f64()) as i64;
    // The queue that has the `'close'`, as `destroy_state` chose it.
    if super::read_more::read_failed(stream.get_nanbox_f64()) {
        crate::builtins::js_queue_next_tick(tick);
    } else {
        crate::builtins::js_queue_microtask(tick);
    }
}

extern "C" fn settle_job(closure: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
    if super::destroy_state::waits_for_flow(js_closure_get_capture_f64(closure, 0)) {
        // As the 'close' does.
        crate::builtins::js_queue_next_tick(closure as i64);
    } else {
        settle_at_close(js_closure_get_capture_f64(closure, 0));
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `eos` when the stream closes: the end that came before counts, unless
/// a chunk is left or `destroy()` gave an error.
fn settle_at_close(stream: f64) {
    if has_truthy_hidden(stream, hidden_ended_key())
        && !readable_chunks_nonempty(stream)
        && errored_value(stream).is_none()
    {
        end_waiting_read(stream);
    } else {
        cut_waiting_read(stream);
    }
}

/// The stream was destroyed before the source answered.
pub(super) fn cut_waiting_read(stream: f64) {
    let Some(read) = source_read(stream) else {
        return;
    };
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let [iterator, read] = read.map(|value| scope.root_nanbox_f64(value));
    iterator_mark_done(iterator.get_nanbox_f64());
    iterator_set_stream_ended(iterator.get_nanbox_f64());
    let reason =
        errored_value(stream.get_nanbox_f64()).unwrap_or_else(pipeline_premature_close_error);
    crate::promise::js_promise_reject(promise_ptr(read.get_nanbox_f64()), reason);
}

/// EOF came to a stream that a loop reads. `'end'` is a tick, behind the chunk
/// that the loop just got, and a loop that reads alone gets it with its next
/// read. `false` when no loop reads.
pub(super) fn end_read_at_eof(stream: f64) -> bool {
    let waits = source_read(stream).is_some();
    if !waits && !loop_reads(stream) {
        return false;
    }
    let alone = read_record(stream)
        .is_some_and(|read| js_closure_get_capture_f64(read, READ_EMITS).to_bits() == TAG_FALSE);
    if waits {
        mark_disturbed(stream);
    }
    if waits || !alone && !readable_chunks_nonempty(stream) {
        schedule_readable_end_next_tick(stream);
    }
    true
}

/// The stream is at its end: so is the read that waits.
pub(super) fn end_waiting_read(stream: f64) {
    let Some(read) = source_read(stream) else {
        return;
    };
    let scope = RuntimeHandleScope::new();
    let [iterator, read] = read.map(|value| scope.root_nanbox_f64(value));
    iterator_mark_done(iterator.get_nanbox_f64());
    iterator_set_stream_ended(iterator.get_nanbox_f64());
    let answer = iterator_result(f64::from_bits(TAG_UNDEFINED), true);
    crate::promise::js_promise_resolve(promise_ptr(read.get_nanbox_f64()), answer);
    release_error_listener(iterator.get_nanbox_f64());
}

/// The last answer that `iterator` still has to give, apart from the pulls of
/// its listeners.
fn last_answer(iterator: f64, stream: f64) -> Option<f64> {
    // Asked for every chunk, so the stream's slot goes before the name.
    if has_truthy_hidden(stream, Slot::IteratorCallsQueued)
        || !super::state_record::has_record(stream)
    {
        let tail = crate::runtime_state_key!(READABLE_ITERATOR_TAIL_KEY);
        if let Some(tail) = get_hidden_value(iterator, tail).filter(|tail| is_waiting(*tail)) {
            return Some(tail);
        }
    }
    source_read(stream)
        .filter(|[reads, _]| reads.to_bits() == iterator.to_bits())
        .map(|[_, read]| read)
}

/// node's iterator is a generator: a call waits for the one before it.
fn queue_behind(iterator: f64, last: f64, call: *const crate::closure::JsFunctionInfo) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let last = scope.root_nanbox_f64(last);
    let stream = crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY);
    if let Some(stream) = get_hidden_value(iterator.get_nanbox_f64(), stream) {
        set_hidden_value(stream, Slot::IteratorCallsQueued, f64::from_bits(TAG_TRUE));
    }
    let then = scope.root_nanbox_f64(box_pointer(crate::promise::js_promise_new() as *const u8));
    let call = rooted_closure(&scope, call, &[&iterator, &then]);
    let call = || raw_ptr_from_value(call.get_nanbox_f64()) as *const ClosureHeader;
    crate::promise::js_promise_attach_handlers(promise_ptr(last.get_nanbox_f64()), call(), call());
    set_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_TAIL_KEY),
        then.get_nanbox_f64(),
    );
    then.get_nanbox_f64()
}

/// Settle the promise of a queued call with `answer`, the promise of its turn.
/// A source that still reads answers it directly: a promise that adopts
/// another settles later, and the chunk would come after a `'close'`.
fn answer_turn(closure: *const ClosureHeader, answer: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let closure = scope.root_nanbox_f64(box_pointer(closure as *const u8));
    let capture = |i| {
        let closure = raw_ptr_from_value(closure.get_nanbox_f64()) as *const ClosureHeader;
        js_closure_get_capture_f64(closure, i)
    };
    let answer = scope.root_nanbox_f64(answer);
    let stream = crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY);
    let read = get_hidden_value(capture(0), stream)
        .and_then(read_record)
        .filter(|read| {
            js_closure_get_capture_f64(*read, READ_PROMISE).to_bits() == answer.get_nanbox_u64()
        });
    if let Some(read) = read {
        js_closure_set_capture_f64(read, READ_PROMISE, capture(1));
    } else {
        crate::promise::js_promise_resolve_with_promise(
            promise_ptr(capture(1)),
            promise_ptr(answer.get_nanbox_f64()),
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Wrap a yielded chunk in a resolved `{value,done:false}` promise. A chunk that
/// is itself a Promise (e.g. `Readable.from([Promise.resolve(x)])` whose element
/// reached the queue unresolved) is awaited so the consumer sees the settled
/// value — matching Node's async-iterator semantics.
fn readable_iterator_chunk_result(value: f64) -> f64 {
    if crate::promise::js_value_is_promise(value) == 0 {
        return resolved_promise(iterator_result(value, false));
    }

    let inner = crate::value::js_nanbox_get_pointer(value) as *mut crate::promise::Promise;
    let outer = crate::promise::js_promise_new();
    let fulfill = js_closure_alloc(
        crate::fn_info!(ns_readable_iterator_chunk_fulfilled, 1; with_declared(1)),
        1,
    );
    let reject = js_closure_alloc(
        crate::fn_info!(ns_readable_iterator_chunk_rejected, 1; with_declared(1)),
        1,
    );
    crate::closure::closure_set_capture_ref(fulfill, 0, outer as i64);
    crate::closure::closure_set_capture_ref(reject, 0, outer as i64);
    crate::promise::js_promise_attach_handlers(inner, fulfill, reject);
    box_pointer(outer as *const u8)
}

fn destroy_on_return_from_options(opts: f64) -> bool {
    !matches!(
        get_hidden_value(opts, crate::runtime_state_key!(b"destroyOnReturn")),
        Some(value) if value.to_bits() == TAG_FALSE
    )
}

fn iterator_destroys_on_return(iterator: f64) -> bool {
    get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_DESTROY_ON_RETURN_KEY),
    )
    .is_none_or(|value| crate::value::js_is_truthy(value) != 0)
}

fn iterator_has_yielded(iterator: f64) -> bool {
    get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_INDEX_KEY),
    )
    .and_then(jsvalue_as_f64)
    .is_some_and(|index| index > 0.0)
}

/// Record that a chunk has been handed to the consumer (drives
/// `iterator_has_yielded`, which gates `return()`'s destroyOnReturn teardown).
fn note_yield(iterator: f64) {
    if !iterator_has_yielded(iterator) {
        set_hidden_value(
            iterator,
            crate::runtime_state_key!(READABLE_ITERATOR_INDEX_KEY),
            1.0,
        );
    }
}

fn iterator_is_done(iterator: f64) -> bool {
    get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_DONE_KEY),
    )
    .is_some_and(|v| crate::value::js_is_truthy(v) != 0)
}

fn iterator_mark_done(iterator: f64) {
    set_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_DONE_KEY),
        f64::from_bits(TAG_TRUE),
    );
}

// ── iterator-local queue / pending-slot / state accessors ──────────────────

fn iterator_enqueue(iterator: f64, chunk: f64) {
    let existing = get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_QUEUE_KEY),
    )
    .filter(|v| is_array_like_value(*v))
    .unwrap_or_else(|| box_pointer(crate::array::js_array_alloc(0) as *const u8));
    let arr = raw_ptr_from_value(existing) as *mut crate::array::ArrayHeader;
    let arr = crate::array::js_array_push_f64(arr, chunk);
    set_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_QUEUE_KEY),
        box_pointer(arr as *const u8),
    );
}

fn iterator_dequeue(iterator: f64) -> Option<f64> {
    let value = get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_QUEUE_KEY),
    )?;
    if !is_array_like_value(value) {
        return None;
    }
    let arr = raw_ptr_from_value(value) as *mut crate::array::ArrayHeader;
    if crate::array::js_array_length(arr) == 0 {
        return None;
    }
    Some(crate::array::js_array_shift_f64(arr))
}

// Pending pulls are held in a FIFO queue (an iterator-local array of boxed
// promise pointers), NOT a single slot: concurrent `next()` calls made while
// the chunk queue is empty each get their own promise, settled in call order
// as `data`/`end`/`error`/`return` arrive. A single slot would overwrite the
// first promise (leaving it pending forever) on the second `next()`.
//
// Invariant: a pending pull is only ever enqueued while the chunk queue is
// empty (see `ns_readable_iterator_next`), so a non-empty pending queue implies
// nothing is buffered, and vice versa.

/// Append a pending pull to the back of the FIFO queue.
fn iterator_push_pending(iterator: f64, promise: *mut crate::promise::Promise) {
    let existing = get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_PENDING_KEY),
    )
    .filter(|v| is_array_like_value(*v))
    .unwrap_or_else(|| box_pointer(crate::array::js_array_alloc(0) as *const u8));
    let arr = raw_ptr_from_value(existing) as *mut crate::array::ArrayHeader;
    let arr = crate::array::js_array_push_f64(arr, box_pointer(promise as *const u8));
    set_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_PENDING_KEY),
        box_pointer(arr as *const u8),
    );
}

/// Take the oldest pending pull off the front of the FIFO queue, or `None`
/// when no `next()` is currently awaiting.
fn iterator_shift_pending(iterator: f64) -> Option<*mut crate::promise::Promise> {
    let value = get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_PENDING_KEY),
    )?;
    if !is_array_like_value(value) {
        return None;
    }
    let arr = raw_ptr_from_value(value) as *mut crate::array::ArrayHeader;
    if crate::array::js_array_length(arr) == 0 {
        return None;
    }
    let boxed = crate::array::js_array_shift_f64(arr);
    let p = crate::value::js_nanbox_get_pointer(boxed) as *mut crate::promise::Promise;
    (!p.is_null()).then_some(p)
}

/// Whether any `next()` is currently awaiting a chunk.
fn iterator_has_pending(iterator: f64) -> bool {
    get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_PENDING_KEY),
    )
    .filter(|v| is_array_like_value(*v))
    .is_some_and(|v| {
        let arr = raw_ptr_from_value(v) as *mut crate::array::ArrayHeader;
        crate::array::js_array_length(arr) != 0
    })
}

/// Resolve every outstanding pending pull with `{done:true}` (used on `end` and
/// `return()`), so a queued `next()` is never left unresolved.
fn iterator_resolve_all_pending_done(iterator: f64) {
    while let Some(p) = iterator_shift_pending(iterator) {
        crate::promise::js_promise_resolve(p, iterator_result(f64::from_bits(TAG_UNDEFINED), true));
    }
}

/// On `error`, reject the oldest outstanding pull with the error, then resolve
/// the rest with `{done:true}` — mirrors an async generator, whose in-flight
/// pull observes the throw while later-queued pulls see the now-finished
/// iterator. Every pull is settled; none is dropped.
fn iterator_reject_all_pending(iterator: f64, reason: f64) {
    if let Some(first) = iterator_shift_pending(iterator) {
        crate::promise::js_promise_reject(first, reason);
    }
    iterator_resolve_all_pending_done(iterator);
}

fn iterator_stream_ended(iterator: f64) -> bool {
    has_truthy_hidden(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_ENDED_KEY),
    )
}

fn iterator_set_stream_ended(iterator: f64) {
    set_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_ENDED_KEY),
        f64::from_bits(TAG_TRUE),
    );
}

/// `destroy()` came before 'end'. node's iterator takes no chunk from such a
/// stream, not even a buffered one: it waits for 'error' or 'close'. Asked for
/// every chunk, so the stream's flag goes first: it is a slot of its record,
/// and what the iterator keeps is looked up by name.
fn iterator_source_was_cut(iterator: f64, stream: f64) -> bool {
    stream_destroyed(stream) && !iterator_stream_ended(iterator)
}

fn iterator_stored_error(iterator: f64) -> Option<f64> {
    get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_ERROR_KEY),
    )
}

fn iterator_set_error(iterator: f64, err: f64) {
    set_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_ERROR_KEY),
        err,
    );
}

// ── persistent stream-event listeners feeding the iterator ─────────────────

/// Readable streams that are bare handles, not objects: the accepted sockets of
/// a TLS server. perry-stdlib owns them, so it registers the predicate.
static READABLE_HANDLE_PREDICATE: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn js_register_readable_handle_predicate(f: unsafe extern "C" fn(i64) -> i32) {
    READABLE_HANDLE_PREDICATE.store(f as *mut (), std::sync::atomic::Ordering::Relaxed);
}

/// A handle-band value that perry-stdlib says is a readable stream. It has no
/// hidden fields; its listeners go through its own `on`/`off`.
pub(crate) fn is_readable_handle(value: f64) -> bool {
    let bits = value.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::HANDLE_TAG && bits >> 48 != 0x7FFD {
        return false;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::value::addr_class::is_handle_band(raw) {
        return false;
    }
    let p = READABLE_HANDLE_PREDICATE.load(std::sync::atomic::Ordering::Relaxed);
    if p.is_null() {
        return false;
    }
    let f: unsafe extern "C" fn(i64) -> i32 = unsafe { std::mem::transmute(p) };
    unsafe { f(raw as i64) != 0 }
}

/// `for await` over a readable handle: the node:stream iterator, with its
/// listeners attached through the handle's `on`/`off`.
pub(crate) fn readable_handle_async_iterator(value: f64) -> Option<f64> {
    is_readable_handle(value).then(|| build_readable_async_iterator(value, true))
}

fn uses_method_listeners(stream: f64) -> bool {
    has_truthy_hidden(
        stream,
        crate::runtime_state_key!(METHOD_LISTENER_READABLE_KEY),
    ) || is_method_readable(stream)
}

/// A readable without node:stream state: a [`is_readable_handle`] one, or the
/// bare handle of an http client response. Its listeners and its flow go
/// through its own methods.
fn is_method_readable(value: f64) -> bool {
    let bits = value.to_bits();
    is_readable_handle(value)
        || (bits & crate::value::TAG_MASK == crate::value::HANDLE_TAG
            && !crate::value::addr_class::is_stream_id_band(
                (bits & crate::value::POINTER_MASK) as usize,
            ))
}

pub(super) fn is_foreign_readable(stream: f64) -> bool {
    has_truthy_hidden(stream, crate::runtime_state_key!(FOREIGN_READABLE_KEY))
}

/// Pause/resume an event-backed readable through both stream models. Foreign
/// sources such as `fs.ReadStream` do not carry node:stream's private flowing
/// flag, so the internal helper alone is a no-op for them; their public method
/// owns the actual producer. Keeping that source paused whenever no iterator
/// pull is waiting gives `Readable.toWeb()` one-file-chunk backpressure instead
/// of eagerly buffering the complete file on its first read (#9616).
fn call_foreign_flow_method(stream: f64, method: crate::runtime_state_key::NamedStateKey) {
    if !is_foreign_readable(stream) && !is_method_readable(stream) && !is_net_socket(stream) {
        return;
    }
    unsafe {
        method.call_value(stream, std::ptr::null(), 0);
    }
}

fn pause_iterator_source(stream: f64) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    pause_readable_stream(stream.get_nanbox_f64());
    call_foreign_flow_method(stream.get_nanbox_f64(), crate::runtime_state_key!(b"pause"));
}

fn resume_iterator_source(stream: f64) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    if super::state_record::loop_reads_the_rest(stream.get_nanbox_f64()) {
        return;
    }
    flow_readable_stream(stream.get_nanbox_f64());
    call_foreign_flow_method(
        stream.get_nanbox_f64(),
        crate::runtime_state_key!(b"resume"),
    );
}

/// Its flow is in its own payload, not in node:stream's state.
pub(crate) fn is_net_socket(value: f64) -> bool {
    crate::native_payload::attached_family_class_id(value)
        == Some(crate::native_class_ids::NET_SOCKET)
}

fn iterator_from_listener(closure: *const ClosureHeader) -> f64 {
    js_closure_get_capture_f64(closure, 0)
}

/// Resolve the waiting `next()` whose promise is `pending` with the same
/// awaited-chunk handling the queued path (`readable_iterator_chunk_result`)
/// uses, so a promise-valued chunk settles to its value instead of leaking as
/// `{ value: Promise, done:false }`. `js_promise_resolve` does not assimilate
/// thenables, so a promise chunk is adopted via
/// `js_promise_resolve_with_promise`.
fn resolve_pull(pending: *mut crate::promise::Promise, chunk: f64) {
    if crate::promise::js_value_is_promise(chunk) == 0 {
        crate::promise::js_promise_resolve(pending, iterator_result(chunk, false));
    } else {
        let result = readable_iterator_chunk_result(chunk);
        let inner = crate::value::js_nanbox_get_pointer(result) as *mut crate::promise::Promise;
        crate::promise::js_promise_resolve_with_promise(pending, inner);
    }
}

/// The stream failed or closed. When its readable side has a state given since
/// `destroy()`, node's loop goes on with what that holds, so the pulls that
/// wait get it first, the oldest one the first chunk.
fn hand_out_rest_to_pulls(iterator: &RuntimeHandle<'_>) {
    let Some(stream) = get_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
    ) else {
        return;
    };
    follow_replaced_state(stream);
    if !has_writable_side(stream) {
        return;
    }
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    // The read can run user code.
    while super::state_record::readable_side_renewed(stream.get_nanbox_f64())
        && readable_chunks_nonempty(stream.get_nanbox_f64())
        && iterator_has_pending(iterator.get_nanbox_f64())
    {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let chunk = read_stream_with_size_arg(stream.get_nanbox_f64(), undefined);
        if chunk.to_bits() == TAG_NULL {
            return;
        }
        let chunk = scope.root_nanbox_f64(chunk);
        note_yield(iterator.get_nanbox_f64());
        match iterator_shift_pending(iterator.get_nanbox_f64()) {
            Some(pending) => resolve_pull(pending, chunk.get_nanbox_f64()),
            None => iterator_enqueue(iterator.get_nanbox_f64(), chunk.get_nanbox_f64()),
        }
    }
}

/// `data` listener: resolve a waiting `next()` or buffer the chunk.
extern "C" fn ns_readable_iter_on_data(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let iterator = iterator_from_listener(closure);
    if iterator_is_done(iterator) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
    );
    if stream.is_some_and(|stream| {
        iterator_source_was_cut(iterator, stream) && !read_more::has_rest(stream)
    }) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(iterator);
    let stream = stream.map(|stream| scope.root_nanbox_f64(stream));
    if let Some(pending) = iterator_shift_pending(iterator) {
        note_yield(iterator);
        resolve_pull(pending, chunk);
    } else {
        iterator_enqueue(iterator, chunk);
    }
    if let Some(stream) = stream {
        if iterator_has_pending(rooted.get_nanbox_f64()) {
            resume_iterator_source(stream.get_nanbox_f64());
        } else {
            pause_iterator_source(stream.get_nanbox_f64());
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `end` listener: a waiting `next()` resolves to `{done:true}`; otherwise the
/// end is recorded so a later `next()` (after the queue drains) reports done.
extern "C" fn ns_readable_iter_on_end(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let iterator = iterator_from_listener(closure);
    iterator_set_stream_ended(iterator);
    if iterator_is_done(iterator) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // Outstanding pulls imply an empty chunk queue (invariant): finish the
    // iterator and resolve every waiter with `{done:true}`. With no waiters,
    // buffered chunks are still delivered by later `next()` calls, which then
    // observe the ended flag.
    if iterator_has_pending(iterator) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let iterator = scope.root_nanbox_f64(iterator);
        finish_iteration(iterator.get_nanbox_f64());
        iterator_resolve_all_pending_done(iterator.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// The iterator read its stream to the end. A stream that does not destroy
/// itself then stays open, so its later errors are the program's to handle.
fn finish_iteration(iterator: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    iterator_mark_done(iterator.get_nanbox_f64());
    iterator_remove_listeners(iterator.get_nanbox_f64());
    let stream = get_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
    );
    if stream.is_some_and(|stream| !stream_auto_destroy_enabled(stream)) {
        release_error_listener(iterator.get_nanbox_f64());
    }
}

/// `error` listener: reject a waiting `next()` or store the error for the next
/// pull.
extern "C" fn ns_readable_iter_on_error(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let iterator = iterator_from_listener(closure);
    if iterator_is_done(iterator) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let reason = scope.root_nanbox_f64(reason);
    iterator_set_error(iterator.get_nanbox_f64(), reason.get_nanbox_f64());
    hand_out_rest_to_pulls(&iterator);
    if iterator_has_pending(iterator.get_nanbox_f64()) {
        iterator_mark_done(iterator.get_nanbox_f64());
        iterator_remove_listeners(iterator.get_nanbox_f64());
        iterator_reject_all_pending(iterator.get_nanbox_f64(), reason.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// node queues 'end' in the `read()` that finds nothing behind the last chunk,
/// so before the 'close' of a `destroy()` that comes in the same tick. The
/// chunks of an array have such an end only for a pull that came in time.
fn had_ended_when_closed(iterator: f64, stream: f64) -> bool {
    if readable_chunks_nonempty(stream) {
        return false;
    }
    let late = crate::runtime_state_key!(READABLE_ITERATOR_LATE_KEY);
    let from_array = get_hidden_value(stream, Slot::ReadableLivePush)
        .is_some_and(|live| live.to_bits() == TAG_FALSE);
    has_truthy_hidden(stream, hidden_ended_key())
        || from_array && !has_truthy_hidden(iterator, late)
}

extern "C" fn ns_readable_iter_on_close(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator_from_listener(closure));
    if iterator_is_done(iterator.get_nanbox_f64()) {
        // As in node, the listener for 'error' stays on the stream it destroyed.
        return f64::from_bits(TAG_UNDEFINED);
    }
    if !iterator_is_done(iterator.get_nanbox_f64())
        && !iterator_stream_ended(iterator.get_nanbox_f64())
        && iterator_stored_error(iterator.get_nanbox_f64()).is_none()
    {
        let stream = get_hidden_value(
            iterator.get_nanbox_f64(),
            crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
        );
        let errored = stream.and_then(errored_value);
        if errored.is_none()
            && iterator_has_pending(iterator.get_nanbox_f64())
            && stream.is_some_and(|s| had_ended_when_closed(iterator.get_nanbox_f64(), s))
        {
            return ns_readable_iter_on_end(closure, crate::closure::JsThis::UNDEFINED);
        }
        // The loop is between two chunks of a state given since `destroy()`,
        // and `next()` ends it after the last one.
        if errored.is_none()
            && !iterator_has_pending(iterator.get_nanbox_f64())
            && stream.is_some_and(|s| {
                has_writable_side(s) && super::state_record::loop_reads_the_rest(s)
            })
        {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let reason = errored.unwrap_or_else(pipeline_premature_close_error);
        let reason = scope.root_nanbox_f64(reason);
        iterator_set_error(iterator.get_nanbox_f64(), reason.get_nanbox_f64());
        hand_out_rest_to_pulls(&iterator);
        if iterator_has_pending(iterator.get_nanbox_f64()) {
            iterator_mark_done(iterator.get_nanbox_f64());
            iterator_remove_listeners(iterator.get_nanbox_f64());
            iterator_reject_all_pending(iterator.get_nanbox_f64(), reason.get_nanbox_f64());
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

fn attach_iterator_listener(
    iterator: f64,
    stream: f64,
    event: &[u8],
    info: *const crate::closure::JsFunctionInfo,
    store_key: &'static [u8],
) {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let stream = scope.root_nanbox_f64(stream);
    let cb = js_closure_alloc(info, 1);
    js_closure_set_capture_f64(cb, 0, iterator.get_nanbox_f64());
    let cb = scope.root_nanbox_f64(box_pointer(cb as *const u8));
    let key = hidden_key(store_key);
    set_hidden_value(iterator.get_nanbox_f64(), key, cb.get_nanbox_f64());
    if uses_method_listeners(stream.get_nanbox_f64()) {
        call_stream_listener_method(
            stream.get_nanbox_f64(),
            crate::runtime_state_key!(b"on"),
            event,
            cb.get_nanbox_f64(),
        );
        return;
    }
    let event = string_value(event);
    add_stream_listener_for_event(stream.get_nanbox_f64(), event, cb.get_nanbox_f64());
}

/// `stream.<method>(event, cb)` through the object's own dispatch, for a stream
/// whose listener registry is not node:stream's (see
/// [`METHOD_LISTENER_READABLE_KEY`]).
fn call_stream_listener_method(
    stream: f64,
    method: crate::runtime_state_key::NamedStateKey,
    event: &[u8],
    cb_value: f64,
) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let cb_value = scope.root_nanbox_f64(cb_value);
    let event = string_value(event);
    let args = [event, cb_value.get_nanbox_f64()];
    unsafe {
        method.call_value(stream.get_nanbox_f64(), args.as_ptr(), args.len());
    }
}

/// What [`READABLE_ITERATOR_ATTACHED_KEY`] holds when the pulls call `read()`.
const READS_BUFFER: f64 = 2.0;

/// node's loop takes its chunks with `read()`, which joins what a stream with an
/// encoding has buffered, and needs no flow. Streams of another make only have
/// their events.
fn gives_by_read(stream: f64) -> bool {
    !uses_method_listeners(stream)
        && !is_foreign_readable(stream)
        && !is_net_socket(stream)
        && !super::state_record::loop_reads_the_rest(stream)
}

fn iterator_reads_buffer(iterator: f64) -> bool {
    let attached = crate::runtime_state_key!(READABLE_ITERATOR_ATTACHED_KEY);
    get_hidden_value(iterator, attached).is_some_and(|v| v.to_bits() == READS_BUFFER.to_bits())
}

/// `readable` listener: node's loop awakes in a microtask and reads there. A read
/// in the event itself would let `'end'` pass the last chunk.
extern "C" fn ns_readable_iter_on_readable(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let iterator = iterator_from_listener(closure);
    if iterator_has_pending(iterator) {
        let scope = RuntimeHandleScope::new();
        let iterator = scope.root_nanbox_f64(iterator);
        let job = rooted_closure(&scope, crate::fn_info!(read_for_pulls, 0), &[&iterator]);
        crate::builtins::js_queue_microtask(raw_ptr_from_value(job.get_nanbox_f64()) as i64);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// The pulls that wait take what is buffered.
extern "C" fn read_for_pulls(closure: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator_from_listener(closure));
    let key = crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY);
    let Some(stream) = get_hidden_value(iterator.get_nanbox_f64(), key) else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    let stream = scope.root_nanbox_f64(stream);
    while !iterator_is_done(iterator.get_nanbox_f64())
        && iterator_has_pending(iterator.get_nanbox_f64())
        && !stream_destroyed(stream.get_nanbox_f64())
    {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let chunk = read_and_emit(stream.get_nanbox_f64(), undefined);
        if chunk.to_bits() == TAG_NULL {
            break;
        }
        let chunk = scope.root_nanbox_f64(chunk);
        note_yield(iterator.get_nanbox_f64());
        // A 'data' listener can have taken the pulls back.
        match iterator_shift_pending(iterator.get_nanbox_f64()) {
            Some(pending) => resolve_pull(pending, chunk.get_nanbox_f64()),
            None => iterator_enqueue(iterator.get_nanbox_f64(), chunk.get_nanbox_f64()),
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Attach the persistent listeners on the first `next()`. Idempotent (guarded by
/// the ATTACHED flag). An iterator that reads the buffer leaves the stream out of
/// flowing mode, its 'readable' listener asks for the first chunk; any other
/// starts the flow. Nothing is delivered synchronously here: both only schedule
/// jobs, so this never re-enters the event loop.
fn iterator_ensure_attached(iterator: f64, stream: f64) {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let stream = scope.root_nanbox_f64(stream);
    if has_truthy_hidden(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_ATTACHED_KEY),
    ) {
        return;
    }
    set_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_ATTACHED_KEY),
        f64::from_bits(TAG_TRUE),
    );

    // `next()` reads the buffer of such a stream, and a flow would empty it.
    if gives_by_read(stream.get_nanbox_f64()) {
        set_hidden_value(
            iterator.get_nanbox_f64(),
            crate::runtime_state_key!(READABLE_ITERATOR_ATTACHED_KEY),
            READS_BUFFER,
        );
        let loop_reads = f64::from_bits(TAG_TRUE);
        set_hidden_value(stream.get_nanbox_f64(), Slot::LoopReadsBuffer, loop_reads);
        attach_iterator_listener(
            iterator.get_nanbox_f64(),
            stream.get_nanbox_f64(),
            b"readable",
            crate::fn_info!(ns_readable_iter_on_readable, 0; with_declared(0)),
            READABLE_ITERATOR_DATA_CB_KEY,
        );
    } else if !super::state_record::loop_reads_the_rest(stream.get_nanbox_f64()) {
        attach_iterator_listener(
            iterator.get_nanbox_f64(),
            stream.get_nanbox_f64(),
            b"data",
            crate::fn_info!(ns_readable_iter_on_data, 1; with_declared(1)),
            READABLE_ITERATOR_DATA_CB_KEY,
        );
    }
    attach_iterator_listener(
        iterator.get_nanbox_f64(),
        stream.get_nanbox_f64(),
        b"end",
        crate::fn_info!(ns_readable_iter_on_end, 0; with_declared(0)),
        READABLE_ITERATOR_END_CB_KEY,
    );
    attach_iterator_listener(
        iterator.get_nanbox_f64(),
        stream.get_nanbox_f64(),
        b"error",
        crate::fn_info!(ns_readable_iter_on_error, 1; with_declared(1)),
        READABLE_ITERATOR_ERROR_CB_KEY,
    );

    attach_iterator_listener(
        iterator.get_nanbox_f64(),
        stream.get_nanbox_f64(),
        b"close",
        crate::fn_info!(ns_readable_iter_on_close, 0; with_declared(0)),
        READABLE_ITERATOR_CLOSE_CB_KEY,
    );

    // Attaching the iterator does not disturb the stream (#11212): the chunks
    // it later hands out do, through the `'data'` / `read()` paths.

    if is_readable_handle(stream.get_nanbox_f64()) {
        let state = unsafe {
            crate::runtime_state_key!(b"_perryIteratorState").call_value(
                stream.get_nanbox_f64(),
                std::ptr::null(),
                0,
            )
        };
        if state == 1.0 {
            iterator_set_stream_ended(iterator.get_nanbox_f64());
            return;
        }
        if state == 2.0 {
            let reason = pipeline_premature_close_error();
            iterator_set_error(iterator.get_nanbox_f64(), reason);
            return;
        }
        if state == 3.0 {
            let reason = unsafe {
                crate::runtime_state_key!(b"_perryIteratorError").call_value(
                    stream.get_nanbox_f64(),
                    std::ptr::null(),
                    0,
                )
            };
            iterator_set_error(iterator.get_nanbox_f64(), reason);
            return;
        }
    }

    // Already-terminal-before-attach: no future event will reach our listeners,
    // so seed the terminal state directly. A destroyed stream hands out no more
    // chunks, and a listener that threw may have kept 'close' from being emitted.
    if (stream_destroyed(stream.get_nanbox_f64())
        || !readable_chunks_nonempty(stream.get_nanbox_f64()))
        && let Some(err) = readable_hidden_error(stream.get_nanbox_f64())
    {
        iterator_set_error(iterator.get_nanbox_f64(), err);
        return;
    }
    // A `net.Socket` (child pipes included) keeps its EOF in its own payload
    // state, which only its public `readableEnded` getter exposes.
    if stream_destroyed(stream.get_nanbox_f64())
        && !has_truthy_hidden(stream.get_nanbox_f64(), hidden_end_emitted_key())
        && !readable_side_flag(
            stream.get_nanbox_f64(),
            super::state_view::STREAM_CLOSE_EMITTED_KEY,
        )
    {
        // 'error' and 'close' are still to come, and the listeners are there.
        // Only a stream with `emitClose: false` may emit neither.
        if !stream_emit_close_enabled(stream.get_nanbox_f64()) {
            if errored_value(stream.get_nanbox_f64()).is_none() {
                let reason = pipeline_premature_close_error();
                iterator_set_error(iterator.get_nanbox_f64(), reason);
            } else if readable_side_flag(stream.get_nanbox_f64(), Slot::Closed) {
                // `_destroy` is done and may have dropped the error: settle as
                // on 'close', after the 'error' that is queued if it did not.
                let on_close = crate::runtime_state_key!(READABLE_ITERATOR_CLOSE_CB_KEY);
                if let Some(listener) = get_hidden_value(iterator.get_nanbox_f64(), on_close) {
                    crate::builtins::js_queue_microtask(raw_ptr_from_value(listener) as i64);
                }
            }
        }
        return;
    }
    if source_closed_before_end(stream.get_nanbox_f64()) {
        let reason = pipeline_premature_close_error();
        iterator_set_error(iterator.get_nanbox_f64(), reason);
        return;
    }
    if has_truthy_hidden(stream.get_nanbox_f64(), hidden_end_emitted_key())
        || stream_destroyed(stream.get_nanbox_f64())
        || crate::value::js_is_truthy(
            crate::runtime_state_key!(b"readableEnded").read_value(stream.get_nanbox_f64()),
        ) != 0
    {
        iterator_set_stream_ended(iterator.get_nanbox_f64());
        return;
    }
    // A closed socket has emitted its last event, and its 'close' set no
    // node:stream state that the checks above could see.
    if is_net_socket(stream.get_nanbox_f64())
        && crate::value::js_is_truthy(
            crate::runtime_state_key!(b"closed").read_value(stream.get_nanbox_f64()),
        ) != 0
    {
        let reason = pipeline_premature_close_error();
        iterator_set_error(iterator.get_nanbox_f64(), reason);
        return;
    }

    // Start flow: delivers any already-buffered chunks via `data` (on the
    // resume/drain microtask) and schedules `end` if the source is finite.
    if !iterator_reads_buffer(iterator.get_nanbox_f64()) {
        resume_iterator_source(stream.get_nanbox_f64());
    }
}

fn remove_iterator_listener(
    iterator: f64,
    stream: f64,
    event: &[u8],
    store_key: crate::runtime_state_key::NamedStateKey,
) {
    if let Some(cb_value) = get_hidden_value(iterator, store_key) {
        if uses_method_listeners(stream) {
            call_stream_listener_method(stream, crate::runtime_state_key!(b"off"), event, cb_value);
            set_hidden_value(
                iterator,
                hidden_key(store_key.bytes),
                f64::from_bits(TAG_UNDEFINED),
            );
            return;
        }
        let scope = RuntimeHandleScope::new();
        let iterator = scope.root_nanbox_f64(iterator);
        let stream = scope.root_nanbox_f64(stream);
        let cb_value = scope.root_nanbox_f64(cb_value);
        let event = string_value(event);
        remove_stream_listener_for_event(stream.get_nanbox_f64(), event, cb_value.get_nanbox_f64());
        set_hidden_value(
            iterator.get_nanbox_f64(),
            hidden_key(store_key.bytes),
            f64::from_bits(TAG_UNDEFINED),
        );
    }
}

/// Remove the listener that brings the chunks.
fn remove_chunk_listener(iterator: f64, stream: f64) {
    let event: &[u8] = if iterator_reads_buffer(iterator) {
        b"readable"
    } else {
        b"data"
    };
    let key = crate::runtime_state_key!(READABLE_ITERATOR_DATA_CB_KEY);
    remove_iterator_listener(iterator, stream, event, key);
}

fn iterator_remove_listeners(iterator: f64) {
    let Some(stream) = get_hidden_value(
        iterator,
        crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
    ) else {
        return;
    };
    remove_chunk_listener(iterator, stream);
    remove_iterator_listener(
        iterator,
        stream,
        b"end",
        crate::runtime_state_key!(READABLE_ITERATOR_END_CB_KEY),
    );
    remove_iterator_listener(
        iterator,
        stream,
        b"error",
        crate::runtime_state_key!(READABLE_ITERATOR_ERROR_CB_KEY),
    );
    remove_iterator_listener(
        iterator,
        stream,
        b"close",
        crate::runtime_state_key!(READABLE_ITERATOR_CLOSE_CB_KEY),
    );
}

/// Run microtasks until the promise a source's `return()` gave settles.
/// Answers whether it is still pending. They run user code, which can move the
/// promise, so every round reads its address again.
pub(super) fn settle_iterator_return_value(value: f64) -> bool {
    if crate::promise::js_value_is_promise(value) == 0 {
        return false;
    }
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let pending = || {
        let promise = crate::value::js_nanbox_get_pointer(value.get_nanbox_f64())
            as *const crate::promise::Promise;
        !promise.is_null() && unsafe { (*promise).state } == crate::promise::PromiseState::Pending
    };
    for _ in 0..10_000 {
        if !pending() || crate::promise::js_promise_run_microtasks() == 0 {
            break;
        }
    }
    pending()
}

pub(super) fn call_source_iterator_return(stream: f64) {
    let Some(source_iterator) = get_hidden_value(stream, READABLE_SOURCE_ITERATOR_KEY) else {
        return;
    };
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let source_iterator = scope.root_nanbox_f64(source_iterator);
    let returned = scope.root_nanbox_f64(unsafe {
        crate::runtime_state_key!(b"return").call_value(
            source_iterator.get_nanbox_f64(),
            std::ptr::null(),
            0,
        )
    });
    let is_promise = crate::promise::js_value_is_promise(returned.get_nanbox_f64()) != 0;
    if !is_promise {
        returned.set_nanbox_f64(resolved_promise(f64::from_bits(TAG_UNDEFINED)));
    }
    // Before the microtasks below, which can already bring the end.
    let returned_value = returned.get_nanbox_f64();
    set_hidden_value(stream.get_nanbox_f64(), Slot::SourceReturn, returned_value);
    if is_promise {
        settle_iterator_return_value(returned.get_nanbox_f64());
    }
    let ended = has_truthy_hidden(stream.get_nanbox_f64(), hidden_end_emitted_key());
    if !ended && source_can_still_end(stream.get_nanbox_f64()) {
        let next = rooted_closure(&scope, crate::fn_info!(source_returned, 1), &[&stream]);
        // A rejection goes on to the promise this makes, and is reported there.
        crate::promise::js_promise_then(
            raw_ptr_from_value(returned.get_nanbox_f64()) as *mut _,
            raw_ptr_from_value(next.get_nanbox_f64()) as *const ClosureHeader,
            std::ptr::null(),
        );
    }
}

/// node closes a destroyed `Readable.from` two ticks after `return()` of the
/// source fulfilled: the callback of `_destroy` is the first, 'close' the
/// second. The end that the source gives before that is the end of the stream.
fn source_can_still_end(stream: f64) -> bool {
    get_hidden_value(stream, Slot::SourceReturn).is_some_and(|returned| {
        let promise = crate::value::js_nanbox_get_pointer(returned) as *mut _;
        crate::promise::js_value_is_promise(returned) != 0
            && crate::promise::js_promise_state(promise) != 2
    })
}

fn queue_source_tick(closure: *const ClosureHeader, info: *const crate::closure::JsFunctionInfo) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let tick = rooted_closure(&scope, info, &[&stream]);
    crate::builtins::js_queue_next_tick(raw_ptr_from_value(tick.get_nanbox_f64()) as i64);
}

extern "C" fn source_returned(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _result: f64,
) -> f64 {
    queue_source_tick(closure, crate::fn_info!(source_destroyed, 0));
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn source_destroyed(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    queue_source_tick(closure, crate::fn_info!(source_closed, 0));
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn source_closed(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let stream = js_closure_get_capture_f64(closure, 0);
    set_hidden_value(stream, Slot::SourceReturn, undefined);
    settle_at_close(js_closure_get_capture_f64(closure, 0));
    undefined
}

extern "C" fn ns_readable_iterator_next(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(this_value(closure, this));
    let stream = get_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
    );
    let last = stream.and_then(|stream| {
        last_answer(iterator.get_nanbox_f64(), stream).or_else(|| {
            // Behind all that another iterator asked for before.
            let [other, _] = source_read(stream)?;
            if iterator_is_done(iterator.get_nanbox_f64()) {
                return None;
            }
            last_answer(other, stream)
        })
    });
    if let Some(last) = last {
        let next = crate::fn_info!(next_in_turn, 1);
        return queue_behind(iterator.get_nanbox_f64(), last, next);
    }
    next_now(iterator.get_nanbox_f64(), stream)
}

extern "C" fn next_in_turn(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _settled: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let turn = scope.root_nanbox_f64(box_pointer(closure as *const u8));
    let iterator = js_closure_get_capture_f64(closure, 0);
    let stream = crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY);
    let answer = next_now(iterator, get_hidden_value(iterator, stream));
    answer_turn(
        raw_ptr_from_value(turn.get_nanbox_f64()) as *const ClosureHeader,
        answer,
    )
}

fn next_now(iterator: f64, stream: Option<f64>) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    if iterator_is_done(iterator.get_nanbox_f64()) {
        return readable_iterator_done();
    }
    let Some(stream) = stream else {
        return readable_iterator_done();
    };
    // The loop body can give the stream another state.
    follow_replaced_state(stream);
    let stream = scope.root_nanbox_f64(stream);

    // An iterator that has read the source goes on so.
    let reads = read_record(stream.get_nanbox_f64()).is_some_and(|read| {
        js_closure_get_capture_f64(read, READ_ITERATOR).to_bits() == iterator.get_nanbox_u64()
    });
    // A Duplex that still takes writes is read through its events.
    if reads
        || constructors::reads_a_source(stream.get_nanbox_f64())
            && (!has_writable_side(stream.get_nanbox_f64())
                || writable_side_ended(stream.get_nanbox_f64()))
            && !has_truthy_hidden(
                iterator.get_nanbox_f64(),
                crate::runtime_state_key!(READABLE_ITERATOR_ATTACHED_KEY),
            )
    {
        return next_of_source(&iterator, &stream, reads);
    }

    // First pull: attach persistent listeners + start flow. Listeners deliver
    // asynchronously (resume schedules microtasks), so nothing arrives
    // synchronously here — no event-loop re-entrancy.
    iterator_ensure_attached(iterator.get_nanbox_f64(), stream.get_nanbox_f64());

    // A chunk is already buffered → resolve immediately.
    let cut = iterator_source_was_cut(iterator.get_nanbox_f64(), stream.get_nanbox_f64());
    if !cut {
        if let Some(chunk) = iterator_dequeue(iterator.get_nanbox_f64()) {
            note_yield(iterator.get_nanbox_f64());
            return readable_iterator_chunk_result(chunk);
        }
        if iterator_reads_buffer(iterator.get_nanbox_f64())
            && !iterator_has_pending(iterator.get_nanbox_f64())
        {
            let undefined = f64::from_bits(TAG_UNDEFINED);
            let chunk = read_and_emit(stream.get_nanbox_f64(), undefined);
            if chunk.to_bits() != TAG_NULL {
                let chunk = scope.root_nanbox_f64(chunk);
                note_yield(iterator.get_nanbox_f64());
                return readable_iterator_chunk_result(chunk.get_nanbox_f64());
            }
        }
    }

    let closed = super::state_record::loop_reads_the_rest(stream.get_nanbox_f64());
    let replaced = closed || super::state_record::sides_differ(stream.get_nanbox_f64());
    // node's iterator is a generator: a pull behind one that waits waits too.
    if replaced && iterator_has_pending(iterator.get_nanbox_f64()) {
        return wait_for_chunk(&iterator, &stream, cut);
    }
    // A stream with one live side is not `destroyed` in node, and its loop first
    // reads what a destroyed state still holds.
    let half = cut && replaced && !writable_destroyed(stream.get_nanbox_f64());
    // So does one whose `_read` failed, until its 'error' is emitted.
    let rest = cut && super::read_more::has_rest(stream.get_nanbox_f64());
    if (closed || half || rest) && readable_chunks_nonempty(stream.get_nanbox_f64()) {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let chunk = read_stream_with_size_arg(stream.get_nanbox_f64(), undefined);
        if chunk.to_bits() != TAG_NULL {
            let chunk = scope.root_nanbox_f64(chunk);
            note_yield(iterator.get_nanbox_f64());
            return readable_iterator_chunk_result(chunk.get_nanbox_f64());
        }
    }

    // node's iterator also asks the writable side of a stream that was given
    // another state: its error rejects the loop, and once destroyed it lets the
    // loop end after what is buffered, as no 'end' has to come.
    if replaced && (cut || !readable_chunks_nonempty(stream.get_nanbox_f64())) {
        let error = writable_errored_value(stream.get_nanbox_f64())
            .or_else(|| iterator_stored_error(iterator.get_nanbox_f64()));
        if error.is_some()
            || super::state_record::readable_side_renewed(stream.get_nanbox_f64())
            || closed && stream_hidden_ended(stream.get_nanbox_f64())
        {
            let error = error.map(|err| scope.root_nanbox_f64(err));
            // node's last `read()`, which finds nothing, still ends the stream.
            if !cut && stream_hidden_ended(stream.get_nanbox_f64()) {
                schedule_readable_end_next_tick(stream.get_nanbox_f64());
            }
            iterator_mark_done(iterator.get_nanbox_f64());
            iterator_remove_listeners(iterator.get_nanbox_f64());
            // The loop's end destroys its stream, which still has one live side.
            if !has_writable_side(stream.get_nanbox_f64()) {
                destroy_stream(stream.get_nanbox_f64(), f64::from_bits(TAG_UNDEFINED));
            }
            return error.map_or_else(readable_iterator_done, |err| {
                rejected_promise(err.get_nanbox_f64())
            });
        }
    }

    if !readable_chunks_nonempty(stream.get_nanbox_f64())
        && let Some(err) = readable_hidden_error(stream.get_nanbox_f64())
    {
        iterator_mark_done(iterator.get_nanbox_f64());
        iterator_remove_listeners(iterator.get_nanbox_f64());
        return rejected_promise(err);
    }

    // A stored error surfaces (once) as a rejection, then the iterator is done.
    if let Some(err) = iterator_stored_error(iterator.get_nanbox_f64()) {
        iterator_mark_done(iterator.get_nanbox_f64());
        iterator_remove_listeners(iterator.get_nanbox_f64());
        return rejected_promise(err);
    }

    // The stream has ended and the queue is drained → done.
    if iterator_stream_ended(iterator.get_nanbox_f64()) {
        finish_iteration(iterator.get_nanbox_f64());
        return readable_iterator_done();
    }

    wait_for_chunk(&iterator, &stream, cut)
}

/// node's loop on a stream that reads a source: `read()`, which asks the source
/// for the chunk behind the one it takes, or else the wait for a chunk.
fn next_of_source(iterator: &RuntimeHandle<'_>, stream: &RuntimeHandle<'_>, reads: bool) -> f64 {
    // The read of another iterator waits: the source has one at a time.
    if let Some([_, read]) = source_read(stream.get_nanbox_f64()) {
        let next = crate::fn_info!(next_in_turn, 1);
        return queue_behind(iterator.get_nanbox_f64(), read, next);
    }
    if !reads {
        // This path attaches no listeners, and a source that fails destroys the
        // stream with its error.
        let held = crate::runtime_state_key!(READABLE_ITERATOR_HOLDS_ERROR_KEY);
        if !has_truthy_hidden(iterator.get_nanbox_f64(), held) {
            let listener = hold_error_listener(stream.get_nanbox_f64());
            set_hidden_value(iterator.get_nanbox_f64(), held, listener);
        }
        own_read_record(iterator, stream);
        if readable_is_flowing(stream.get_nanbox_f64()) {
            // Whoever made it flow gets the 'data' of these reads instead.
            let stopped = f64::from_bits(TAG_FALSE);
            set_hidden_value(stream.get_nanbox_f64(), Slot::ReadableFlowing, stopped);
        }
    }
    let s = || stream.get_nanbox_f64();
    let [source, ended] = read_slots(s(), [READABLE_SOURCE_ITERATOR_KEY, hidden_ended_key()]);
    if source.to_bits() != TAG_UNDEFINED
        && ended.to_bits() != TAG_TRUE
        && !stream_destroyed(s())
        && !readable_chunks_nonempty(s())
    {
        // The chunk goes to the read past the buffer, at once or later.
        let scope = RuntimeHandleScope::new();
        let promise = scope.root_nanbox_f64(wait_for_source(iterator, stream));
        readable_from_iterator::pull(s());
        // The source ended behind this chunk, inside the same `_read`.
        if crate::promise::js_promise_state(promise_ptr(promise.get_nanbox_f64())) != 0
            && stream_hidden_ended(s())
            && !readable_chunks_nonempty(s())
        {
            schedule_readable_end_next_tick(s());
        }
        return promise.get_nanbox_f64();
    }
    if !stream_destroyed(stream.get_nanbox_f64()) {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let chunk = read_stream_with_size_arg(stream.get_nanbox_f64(), undefined);
        if chunk.to_bits() != TAG_NULL {
            let scope = RuntimeHandleScope::new();
            let chunk = scope.root_nanbox_f64(chunk);
            note_yield(iterator.get_nanbox_f64());
            emit_read_chunk(stream, &chunk);
            return readable_iterator_chunk_result(chunk.get_nanbox_f64());
        }
    }
    if stream_destroyed(s())
        && !has_truthy_hidden(s(), Slot::CloseEmitted)
        && (errored_value(s()).is_some() || !source_can_still_end(s()))
    {
        // `'error'` and `'close'` are on their way, and come first.
        let promise = wait_for_source(iterator, stream);
        let scope = RuntimeHandleScope::new();
        let promise = scope.root_nanbox_f64(promise);
        queue_settle(s());
        return promise.get_nanbox_f64();
    }
    answer_of_over_stream(iterator, stream).unwrap_or_else(|| wait_for_source(iterator, stream))
}

/// Nothing available yet: hand back a pending promise that the next
/// `data`/`end`/`error` event settles. Concurrent `next()` calls each enqueue
/// their own promise (FIFO) — none is overwritten or dropped.
fn wait_for_chunk(iterator: &RuntimeHandle<'_>, stream: &RuntimeHandle<'_>, cut: bool) -> f64 {
    let scope = RuntimeHandleScope::new();
    let promise = crate::promise::js_promise_new();
    let promise = scope.root_raw_mut_ptr(promise);
    let first = !iterator_has_pending(iterator.get_nanbox_f64());
    promise.with_mut_ptr(|p| iterator_push_pending(iterator.get_nanbox_f64(), p));
    if cut && first {
        let late = crate::runtime_state_key!(READABLE_ITERATOR_LATE_KEY);
        set_hidden_value(iterator.get_nanbox_f64(), late, f64::from_bits(TAG_TRUE));
    } else if !cut && !iterator_reads_buffer(iterator.get_nanbox_f64()) {
        resume_iterator_source(stream.get_nanbox_f64());
    }
    promise.with_const_ptr(box_pointer)
}

/// What a stream that is over answers without its source: the end that it got,
/// or what cut it.
fn answer_of_over_stream(iterator: &RuntimeHandle<'_>, stream: &RuntimeHandle<'_>) -> Option<f64> {
    let destroyed = stream_destroyed(stream.get_nanbox_f64());
    let ended = has_truthy_hidden(stream.get_nanbox_f64(), hidden_ended_key())
        && !readable_chunks_nonempty(stream.get_nanbox_f64());
    if !destroyed && !has_truthy_hidden(stream.get_nanbox_f64(), hidden_end_emitted_key()) {
        // The `read()` that found nothing has scheduled 'end', if it is due.
        return None;
    }
    iterator_mark_done(iterator.get_nanbox_f64());
    iterator_set_stream_ended(iterator.get_nanbox_f64());
    let error = errored_value(stream.get_nanbox_f64());
    if ended && error.is_none() {
        release_error_listener(iterator.get_nanbox_f64());
        return Some(readable_iterator_done());
    }
    Some(rejected_promise(
        error.unwrap_or_else(pipeline_premature_close_error),
    ))
}

extern "C" fn ns_readable_iterator_return(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(this_value(closure, this));
    // It waits for the calls before it, and for the pulls of the listeners.
    let stream = get_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
    );
    let last = stream
        .and_then(|stream| last_answer(iterator.get_nanbox_f64(), stream))
        .or_else(|| {
            if !iterator_has_pending(iterator.get_nanbox_f64()) {
                return None;
            }
            let pending = crate::runtime_state_key!(READABLE_ITERATOR_PENDING_KEY);
            let queue = get_hidden_value(iterator.get_nanbox_f64(), pending)?;
            let queue = raw_ptr_from_value(queue) as *mut crate::array::ArrayHeader;
            let count = crate::array::js_array_length(queue);
            Some(crate::array::js_array_get_f64(queue, count - 1))
        });
    if let Some(last) = last {
        let call = crate::fn_info!(return_in_turn, 1);
        return queue_behind(iterator.get_nanbox_f64(), last, call);
    }
    return_now(iterator.get_nanbox_f64())
}

fn return_now(iterator: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let already_done = iterator_is_done(iterator.get_nanbox_f64());
    let attached = has_truthy_hidden(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_ATTACHED_KEY),
    );
    let aborting =
        !already_done && attached && iterator_destroys_on_return(iterator.get_nanbox_f64());
    iterator_mark_done(iterator.get_nanbox_f64());
    if aborting {
        // Keep the existing error/close listeners until destroy completes.
        // An iterator's own AbortError is handled during generator cleanup.
        if let Some(stream) = get_hidden_value(
            iterator.get_nanbox_f64(),
            crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
        ) {
            let stream = scope.root_nanbox_f64(stream);
            remove_chunk_listener(iterator.get_nanbox_f64(), stream.get_nanbox_f64());
            remove_iterator_listener(
                iterator.get_nanbox_f64(),
                stream.get_nanbox_f64(),
                b"end",
                crate::runtime_state_key!(READABLE_ITERATOR_END_CB_KEY),
            );
        }
    } else {
        iterator_remove_listeners(iterator.get_nanbox_f64());
    }
    iterator_resolve_all_pending_done(iterator.get_nanbox_f64());
    if !already_done
        && (iterator_has_yielded(iterator.get_nanbox_f64()) || attached)
        && iterator_destroys_on_return(iterator.get_nanbox_f64())
    {
        if let Some(stream) = get_hidden_value(
            iterator.get_nanbox_f64(),
            crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
        ) {
            let stream = scope.root_nanbox_f64(stream);
            let reason = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
            // A stage may leave its input early: that is no error of the pipeline.
            let stage = crate::runtime_state_key!(READABLE_ITERATOR_STAGE_KEY);
            if !is_finished(stream.get_nanbox_f64())
                && !has_truthy_hidden(iterator.get_nanbox_f64(), stage)
            {
                reason.set_nanbox_f64(crate::event_target::abort::js_abort_error_value());
                let left = crate::runtime_state_key!(READABLE_LEFT_KEY);
                set_hidden_value(stream.get_nanbox_f64(), left, f64::from_bits(TAG_TRUE));
            }
            let held = crate::runtime_state_key!(READABLE_ITERATOR_HOLDS_ERROR_KEY);
            if !aborting && !has_truthy_hidden(iterator.get_nanbox_f64(), held) {
                // `_destroy` can fail, which only the loop could have heard.
                hold_error_listener(stream.get_nanbox_f64());
            }
            if is_net_socket(stream.get_nanbox_f64()) {
                let destroy = crate::runtime_state_key!(b"destroy");
                unsafe { destroy.call_value(stream.get_nanbox_f64(), &reason.get_nanbox_f64(), 1) };
            } else {
                destroy_read_stream(stream.get_nanbox_f64(), reason.get_nanbox_f64());
            }
        }
    } else {
        release_error_listener(iterator.get_nanbox_f64());
        leave_source(iterator.get_nanbox_f64());
    }
    readable_iterator_done()
}

/// node's `isFinished`: neither side has anything left to do.
fn is_finished(stream: f64) -> bool {
    has_truthy_hidden(stream, hidden_end_emitted_key())
        && (!has_writable_side(stream) || writable_side_ended(stream))
}

/// A loop left `stream` before its end. Its 'error' and 'close' are a tick in
/// node, behind what the loop's own end wakes.
pub(super) fn left_by_loop(stream: f64) -> bool {
    has_truthy_hidden(stream, crate::runtime_state_key!(READABLE_LEFT_KEY))
}

extern "C" fn return_in_turn(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _result: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let turn = scope.root_nanbox_f64(box_pointer(closure as *const u8));
    let iterator = js_closure_get_capture_f64(closure, 0);
    let answer = return_now(iterator);
    answer_turn(
        raw_ptr_from_value(turn.get_nanbox_f64()) as *const ClosureHeader,
        answer,
    )
}

extern "C" fn ns_readable_iterator_self(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    this_value(closure, this)
}

pub(super) extern "C" fn ns_async_iterator(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    build_readable_async_iterator(this_value(closure, this), true)
}

pub(super) extern "C" fn ns_iterator1(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    opts: f64,
) -> f64 {
    build_readable_async_iterator(
        this_value(closure, this),
        destroy_on_return_from_options(opts),
    )
}

fn install_async_iterator_symbol(target: f64, info: *const crate::closure::JsFunctionInfo) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let async_iterator = crate::symbol::well_known_symbol("asyncIterator");
    if async_iterator.is_null() {
        return;
    }
    let closure = scope.root_raw_mut_ptr(js_closure_alloc(info, 1));
    closure.with_mut_ptr(|closure| {
        js_closure_set_capture_ptr(closure, 0, target.get_nanbox_f64().to_bits() as i64)
    });
    let symbol_value = box_pointer(async_iterator as *const u8);
    closure.with_const_ptr(|closure| unsafe {
        crate::symbol::js_object_set_symbol_property(
            target.get_nanbox_f64(),
            symbol_value,
            box_pointer(closure),
        );
    });
}

fn set_rooted_iterator_value(iterator: &RuntimeHandle<'_>, key_bytes: &'static [u8], value: f64) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_string_ptr(hidden_key(key_bytes));
    key.with_mut_ptr(|key| {
        set_hidden_value(iterator.get_nanbox_f64(), key, value.get_nanbox_f64())
    });
}

pub(super) fn build_readable_async_iterator(stream: f64, destroy_on_return: bool) -> f64 {
    follow_replaced_state(stream);
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let methods = [
        (
            "next",
            crate::fn_info!(ns_readable_iterator_next, 0; with_declared(0)),
        ),
        (
            "return",
            crate::fn_info!(ns_readable_iterator_return, 0; with_declared(0)),
        ),
    ];
    let obj = build_object(&methods, READABLE_ITERATOR_SHAPE_ID + methods.len() as u32);
    let iterator = scope.root_nanbox_f64(box_pointer(obj as *const u8));
    set_rooted_iterator_value(
        &iterator,
        READABLE_ITERATOR_STREAM_KEY,
        stream.get_nanbox_f64(),
    );
    set_rooted_iterator_value(&iterator, READABLE_ITERATOR_INDEX_KEY, 0.0);
    set_rooted_iterator_value(
        &iterator,
        READABLE_ITERATOR_DONE_KEY,
        f64::from_bits(TAG_FALSE),
    );
    set_rooted_iterator_value(
        &iterator,
        READABLE_ITERATOR_DESTROY_ON_RETURN_KEY,
        f64::from_bits(if destroy_on_return {
            TAG_TRUE
        } else {
            TAG_FALSE
        }),
    );
    install_async_iterator_symbol(
        iterator.get_nanbox_f64(),
        crate::fn_info!(ns_readable_iterator_self, 0; with_declared(0)),
    );
    iterator.get_nanbox_f64()
}

/// Whether a Readable can have chunks beyond its buffer: every one but a
/// `Readable.from(array)`, whose buffer is its whole content.
pub(crate) fn is_live_readable(stream: f64) -> bool {
    get_hidden_value(stream, hidden_readable_flag_key()).is_some()
        && (get_hidden_value(stream, READABLE_SOURCE_ITERATOR_KEY).is_some()
            || get_hidden_value(stream, hidden_readable_live_push_key())
                .is_none_or(|live| live.to_bits() != TAG_FALSE))
}

/// The async iterator of a live Readable. The chunks buffered now are not the
/// stream: a consumer that takes them for it loses what comes later.
///
/// The source keeps an `'error'` listener from here on, as node's `eos()`
/// leaves one: its error reaches whoever reads the iterator.
pub(crate) fn live_readable_iterator(stream: f64) -> Option<f64> {
    is_live_readable(stream)
        .then(|| held_readable_iterator(stream))
        .flatten()
}

/// The async iterator of any `node:stream` Readable, with the `'error'`
/// listener that node's `eos()` leaves on the source.
pub(crate) fn held_readable_iterator(stream: f64) -> Option<f64> {
    get_hidden_value(stream, hidden_readable_flag_key())?;
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let listener = scope.root_nanbox_f64(hold_error_listener(stream.get_nanbox_f64()));
    let iterator = build_readable_async_iterator(stream.get_nanbox_f64(), true);
    let iterator = scope.root_nanbox_f64(iterator);
    let held = listener.get_nanbox_f64();
    set_rooted_iterator_value(&iterator, READABLE_ITERATOR_HOLDS_ERROR_KEY, held);
    let stage = crate::runtime_state_key!(READABLE_ITERATOR_STAGE_KEY);
    set_hidden_value(iterator.get_nanbox_f64(), stage, f64::from_bits(TAG_TRUE));
    Some(iterator.get_nanbox_f64())
}

/// Give `stream` an `'error'` listener, as node's `eos()` does for a stream it
/// iterates: the error rejects the iterator, so it is not an unhandled event.
pub(super) fn hold_error_listener(stream: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let info = crate::fn_info!(live_source_error, 1; with_declared(1));
    let listener = scope.root_nanbox_f64(box_pointer(js_closure_alloc(info, 0) as *const u8));
    let event = scope.root_nanbox_f64(string_value(b"error"));
    add_stream_listener_for_event(
        stream.get_nanbox_f64(),
        event.get_nanbox_f64(),
        listener.get_nanbox_f64(),
    );
    listener.get_nanbox_f64()
}

/// Take back the listener of [`hold_error_listener`]: the iterator is over and
/// its stream is not destroyed, so a later error is the program's to handle.
fn release_error_listener(iterator: f64) {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let held = crate::runtime_state_key!(READABLE_ITERATOR_HOLDS_ERROR_KEY);
    let stream = get_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(READABLE_ITERATOR_STREAM_KEY),
    );
    // The 'error' of a stream that has failed is still to come.
    let stream = stream.filter(|stream| errored_value(*stream).is_none());
    if let Some(stream) = stream.filter(|_| has_truthy_hidden(iterator.get_nanbox_f64(), held)) {
        remove_iterator_listener(iterator.get_nanbox_f64(), stream, b"error", held);
    }
}

extern "C" fn live_source_error(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _reason: f64,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

/// Install node:stream's async iterator on a readable that is *not* a node:stream
/// Readable (an `fs` read stream, a child's `stdout`/`stderr`). The iterator is
/// event-driven — it attaches persistent `data`/`end`/`error` listeners and settles
/// one promise per pull — so it drives any emitter-backed readable, provided the
/// source forwards its events into node:stream's registry (see
/// `node_stream::emit_to_stream_listeners`) and can be resumed via `resume()`.
pub(crate) fn install_foreign_readable_async_iterator_symbol(stream: f64) {
    mark_foreign_readable(stream);
    install_readable_async_iterator_symbol(stream);
}

/// Mark a Readable whose bytes arrive through events, not node:stream's chunk
/// buffer, so `Readable.toWeb()` and iteration wait for them.
pub(crate) fn mark_foreign_readable(stream: f64) {
    set_hidden_value(
        stream,
        crate::runtime_state_key!(FOREIGN_READABLE_KEY),
        f64::from_bits(TAG_TRUE),
    );
}

/// Record a foreign source's real EOF before invoking its end listeners. An
/// iterator first pulled after that event cannot rely on seeing it again.
#[cfg(not(unix))]
pub(crate) fn mark_foreign_readable_ended(stream: f64) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    set_hidden_value(
        stream.get_nanbox_f64(),
        STREAM_END_EMITTED_KEY,
        f64::from_bits(TAG_TRUE),
    );
    set_hidden_value(
        stream.get_nanbox_f64(),
        STREAM_ENDED_KEY,
        f64::from_bits(TAG_TRUE),
    );
    for (key, bits) in [
        (b"readable".as_slice(), TAG_FALSE),
        (b"readableEnded".as_slice(), TAG_TRUE),
    ] {
        let key = scope.root_string_ptr(hidden_key(key));
        key.with_mut_ptr(|key| {
            set_hidden_value(stream.get_nanbox_f64(), key, f64::from_bits(bits))
        });
    }
}

pub(crate) fn install_readable_async_iterator_symbol(stream: f64) {
    install_async_iterator_symbol(
        stream,
        crate::fn_info!(#[realm(realm_decl! { "node:stream.Readable.prototype[\"@@asyncIterator\"]", provider = closure, receiver = undefined; "process.stdin[\"@@asyncIterator\"]", provider = closure, capture = [ref(process.stdin)]; })] export crate::node_stream::async_iterator::ns_async_iterator, 0; with_declared(0)),
    );
}

/// #9400: make a readable that owns its own listener registry async-iterable —
/// `process.stdin`. Like [`install_foreign_readable_async_iterator_symbol`] it
/// starts the flow through the object's public `resume()`, and additionally
/// routes listener attach/detach through the object's `on`/`off` methods.
///
/// Without this, `for await (const chunk of process.stdin)` threw "not async
/// iterable" (the symbol was simply absent), which is how claude-code's
/// `--input-format stream-json` reader — `for await (let _ of this.input)` over
/// `process.stdin` — produced no output at all and still exited 0.
pub(crate) fn install_method_listener_readable_async_iterator_symbol(stream: f64) {
    set_hidden_value(
        stream,
        crate::runtime_state_key!(METHOD_LISTENER_READABLE_KEY),
        f64::from_bits(TAG_TRUE),
    );
    install_foreign_readable_async_iterator_symbol(stream);
}

// The foreign readable under test is child_process's pre-socket stdout.
#[cfg(all(test, not(unix)))]
mod foreign_eof_tests;

#[cfg(test)]
mod public_eof_tests;

#[cfg(test)]
mod fifo_pending_tests {
    use super::*;

    fn new_iterator() -> f64 {
        // A dummy stream value is fine: these tests drive the pending-queue
        // helpers/handler directly and never flow the stream.
        build_readable_async_iterator(f64::from_bits(TAG_UNDEFINED), true)
    }

    fn result_field(promise: *mut crate::promise::Promise, field: &'static [u8]) -> f64 {
        let boxed = unsafe { (*promise).value };
        let obj = crate::value::js_nanbox_get_pointer(boxed) as *const crate::object::ObjectHeader;
        crate::object::js_object_get_field_by_name_f64(obj, hidden_key(field))
    }

    #[test]
    fn pending_pulls_settle_in_fifo_order_on_data() {
        let stream = readable_from_chunks(crate::array::js_array_alloc(0));
        let iterator = build_readable_async_iterator(stream, true);
        let p1 = crate::promise::js_promise_new();
        let p2 = crate::promise::js_promise_new();
        // Two `next()` pulls made while the queue is empty: both must be
        // retained. Pre-fix the single slot dropped p1 on the second push,
        // leaving its promise pending forever.
        iterator_push_pending(iterator, p1);
        iterator_push_pending(iterator, p2);

        let data_cb = js_closure_alloc(
            crate::fn_info!(ns_readable_iter_on_data, 1; with_declared(1)),
            1,
        );
        js_closure_set_capture_f64(data_cb, 0, iterator);

        set_readable_flowing(stream, f64::from_bits(TAG_TRUE));
        ns_readable_iter_on_data(data_cb, crate::closure::JsThis::UNDEFINED, 1.0);
        assert!(readable_is_flowing(stream));
        ns_readable_iter_on_data(data_cb, crate::closure::JsThis::UNDEFINED, 2.0);
        assert!(readable_is_paused(stream));

        assert_eq!(
            unsafe { (*p1).state },
            crate::promise::PromiseState::Fulfilled
        );
        assert_eq!(
            unsafe { (*p2).state },
            crate::promise::PromiseState::Fulfilled
        );
        assert_eq!(result_field(p1, b"value"), 1.0);
        assert_eq!(result_field(p2, b"value"), 2.0);
        // Queue fully drained.
        assert!(iterator_shift_pending(iterator).is_none());
    }

    #[test]
    fn return_settles_every_outstanding_pull_done() {
        let iterator = new_iterator();
        let p1 = crate::promise::js_promise_new();
        let p2 = crate::promise::js_promise_new();
        iterator_push_pending(iterator, p1);
        iterator_push_pending(iterator, p2);

        // `return()`/`end` must resolve BOTH waiters with {done:true}, never
        // drop one unsettled.
        iterator_resolve_all_pending_done(iterator);

        assert_eq!(
            unsafe { (*p1).state },
            crate::promise::PromiseState::Fulfilled
        );
        assert_eq!(
            unsafe { (*p2).state },
            crate::promise::PromiseState::Fulfilled
        );
        assert!(crate::value::js_is_truthy(result_field(p1, b"done")) != 0);
        assert!(crate::value::js_is_truthy(result_field(p2, b"done")) != 0);
        assert!(iterator_shift_pending(iterator).is_none());
    }

    #[test]
    fn error_rejects_oldest_pull_and_finishes_rest() {
        let iterator = new_iterator();
        let p1 = crate::promise::js_promise_new();
        let p2 = crate::promise::js_promise_new();
        iterator_push_pending(iterator, p1);
        iterator_push_pending(iterator, p2);

        // Oldest pull observes the error; later pulls see the finished iterator.
        iterator_reject_all_pending(iterator, 7.0);

        assert_eq!(
            unsafe { (*p1).state },
            crate::promise::PromiseState::Rejected
        );
        assert_eq!(unsafe { (*p1).reason }, 7.0);
        assert_eq!(
            unsafe { (*p2).state },
            crate::promise::PromiseState::Fulfilled
        );
        assert!(crate::value::js_is_truthy(result_field(p2, b"done")) != 0);
    }

    #[test]
    fn a_failed_source_rejects_the_read_that_waits_and_destroys_the_stream() {
        let scope = RuntimeHandleScope::new();
        let stream = readable_from_chunks(crate::array::js_array_alloc(0));
        let stream = scope.root_nanbox_f64(stream);
        let iterator = build_readable_async_iterator(stream.get_nanbox_f64(), true);
        let iterator = scope.root_nanbox_f64(iterator);
        let read = scope.root_nanbox_f64(wait_for_source(&iterator, &stream));

        readable_from_iterator::fail(&stream, 7.0);

        assert!(iterator_is_done(iterator.get_nanbox_f64()));
        assert!(stream_destroyed(stream.get_nanbox_f64()));
        let promise = promise_ptr(read.get_nanbox_f64());
        assert_eq!(
            unsafe { (*promise).state },
            crate::promise::PromiseState::Rejected
        );
        assert_eq!(unsafe { (*promise).reason }, 7.0);
    }

    #[test]
    fn a_waiting_read_takes_the_chunk_of_the_source_past_the_buffer() {
        crate::pheap::scan::test_force_scan();
        let scope = RuntimeHandleScope::new();
        let stream = readable_from_chunks(crate::array::js_array_alloc(0));
        let stream = scope.root_nanbox_f64(stream);
        let iterator = build_readable_async_iterator(stream.get_nanbox_f64(), true);
        let iterator = scope.root_nanbox_f64(iterator);
        assert!(!give_to_waiting_read(stream.get_nanbox_f64(), 1.0));

        for value in [1.0, 2.0] {
            let read = scope.root_nanbox_f64(wait_for_source(&iterator, &stream));
            crate::gc::js_gc_collect();
            assert!(give_to_waiting_read(stream.get_nanbox_f64(), value));
            assert!(!give_to_waiting_read(stream.get_nanbox_f64(), 9.0));
            let promise = promise_ptr(read.get_nanbox_f64());
            assert_eq!(result_field(promise, b"value"), value);
        }
        assert!(!readable_chunks_nonempty(stream.get_nanbox_f64()));
    }
}
