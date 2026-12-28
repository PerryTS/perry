//! node's read-ahead for a Readable with a `_read` hook (lib/internal/streams/
//! readable.js): `reading` (`ReadableReadInvoked`) is set while a `_read` call
//! has not pushed yet and cleared by every `push()`; `sync`
//! (`ReadableSync`) holds while `_read` runs, so a chunk it pushes is buffered
//! and handed out by the `read()`/`flow()` that called it, after it; and
//! `maybeReadMore` keeps calling `_read` on the next tick while the buffer is
//! below the high-water mark.
use super::*;

/// node's `kSync`: the stream's `_read` is running.
pub(super) fn read_is_sync(stream: f64) -> bool {
    has_truthy_hidden(stream, Slot::ReadableSync)
}

/// node's `kReading`: a `_read` call has not pushed yet.
pub(super) fn read_in_flight(stream: f64) -> bool {
    get_hidden_value(stream, hidden_read_invoked_key()).is_some_and(|v| v.to_bits() == TAG_TRUE)
}

/// Every `push()` (a chunk, an empty chunk, EOF) ends the `_read` call it
/// answers: node's `state.reading = false`. True when one was in flight,
/// which proves the stream has a `_read` hook.
pub(super) fn note_push(stream: f64) -> bool {
    if read_in_flight(stream) {
        set_hidden_value(
            stream,
            hidden_read_invoked_key(),
            f64::from_bits(TAG_UNDEFINED),
        );
        return true;
    }
    false
}

/// The read marker of a stream whose `_read` threw: node's `errored`, which
/// starts no `_read` again and emits no 'data', 'readable' or 'end'. It shows
/// where `autoDestroy: false` keeps the stream. The program's own
/// `emit("error")` does not set it.
const READ_FAILED: f64 = 2.0;
/// The `_read` destroyed the stream without a throw.
const READ_GAVE_UP: f64 = 3.0;

pub(super) fn mark_read_failed(stream: f64) {
    set_hidden_value(stream, hidden_read_invoked_key(), READ_FAILED);
}

/// The running `_read`, if one runs, destroys the stream itself.
pub(super) fn mark_read_gave_up(stream: f64) {
    if read_is_sync(stream) {
        set_hidden_value(stream, hidden_read_invoked_key(), READ_GAVE_UP);
    }
}

pub(super) fn read_failed(stream: f64) -> bool {
    get_hidden_value(stream, hidden_read_invoked_key())
        .is_some_and(|v| v == READ_FAILED || v == READ_GAVE_UP)
}

pub(super) fn read_threw(stream: f64) -> bool {
    get_hidden_value(stream, hidden_read_invoked_key()).is_some_and(|v| v == READ_FAILED)
}

/// A failed `_read` destroys the stream, but node's `flow()` still hands out
/// what is buffered until 'error' or 'close' is emitted.
pub(super) fn has_rest(stream: f64) -> bool {
    read_failed(stream)
        && stream_destroyed(stream)
        && readable_hidden_error(stream).is_none()
        && !has_truthy_hidden(stream, Slot::CloseEmitted)
}

pub(super) fn hand_out_rest(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = || stream.get_nanbox_f64();
    while has_rest(s()) && readable_is_flowing(s()) && pending_readable_chunk_count(s()) > 0 {
        let pending = ensure_hidden_array(s(), hidden_readable_pending_key());
        let pending = raw_ptr_from_value(pending) as *mut crate::array::ArrayHeader;
        let chunk = scope.root_nanbox_f64(crate::array::js_array_shift_f64(pending));
        readable_from_promises::consume_readable_buffered_front(s(), chunk.get_nanbox_f64());
        emit_readable_data_unchecked(s(), chunk.get_nanbox_f64());
        if follow_replaced_state(s()) {
            // The failure left with the old state.
            flow_buffered(s(), true);
        }
    }
}

/// The resume tick of a Readable destroyed since. It comes before the 'close'
/// in node, so `flow()` still hands out the buffer.
pub(super) fn hand_out_destroyed(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = || stream.get_nanbox_f64();
    while readable_is_flowing(s()) && pending_readable_chunk_count(s()) > 0 {
        let pending = ensure_hidden_array(s(), hidden_readable_pending_key());
        let pending = raw_ptr_from_value(pending) as *mut crate::array::ArrayHeader;
        let chunk = scope.root_nanbox_f64(crate::array::js_array_shift_f64(pending));
        readable_from_promises::consume_readable_buffered_front(s(), chunk.get_nanbox_f64());
        emit_readable_data_unchecked(s(), chunk.get_nanbox_f64());
    }
}

pub(super) fn high_water_mark(stream: f64) -> f64 {
    get_hidden_value(stream, hidden_hwm_key()).unwrap_or_else(|| default_hwm(false))
}

/// node's `read(n)` lets the buffer hold what it asks for: the next power of two.
pub(super) fn raise_high_water_mark(stream: f64, size: f64) {
    const MAX: f64 = 1073741824.0;
    if size > high_water_mark(stream) {
        let raised = (size.min(MAX) as u32).next_power_of_two();
        set_hidden_value(stream, hidden_hwm_key(), f64::from(raised));
    }
}

pub(super) fn buffered(stream: f64) -> f64 {
    get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0)
}

/// node's `read()` deciding to call `_read` before it takes `taking` units
/// from the buffer: not while reading, ended, destroyed or constructing, and
/// only while what stays buffered is below the high-water mark (or nothing
/// is buffered). Calls it when so, and answers whether it did. A stream with no
/// `_read` hook keeps the default read (`invoke_read_once`'s not-implemented
/// error).
pub(super) fn read_ahead(stream: f64, taking: f64) -> bool {
    if has_read_hook(stream) {
        let length = buffered(stream);
        if length != 0.0 && length - taking >= high_water_mark(stream) {
            return false;
        }
    }
    invoke_read_once(stream);
    true
}

/// The units `read()` with no size takes: the head chunk (one in object
/// mode), or nothing when the buffer is empty.
pub(super) fn head_units(stream: f64) -> f64 {
    let Some(chunks) = readable_hidden_chunks(stream).filter(|v| is_array_like_value(*v)) else {
        return 0.0;
    };
    let arr = raw_ptr_from_value(chunks) as *const crate::array::ArrayHeader;
    if crate::array::js_array_length(arr) == 0 {
        return 0.0;
    }
    chunk_units(stream, crate::array::js_array_get_f64(arr, 0))
}

/// One chunk's share of the buffered length.
pub(super) fn chunk_units(stream: f64, chunk: f64) -> f64 {
    if readable_object_mode(stream) {
        1.0
    } else {
        super::readable_chunk_len(stream, chunk) as f64
    }
}

/// node's `maybeReadMore`: after a push, keep reading on the next tick while
/// the buffer is below the high-water mark (or a flowing stream drained it).
/// `answered` is [`note_push`]'s answer for this push.
pub(super) fn maybe_read_more(stream: f64, answered: bool) {
    if has_truthy_hidden(stream, Slot::ReadableReadingMore)
        || read_in_flight(stream)
        || has_truthy_hidden(stream, Slot::ConstructPending)
        || !(answered || has_read_hook(stream))
    {
        return;
    }
    set_hidden_value(stream, Slot::ReadableReadingMore, f64::from_bits(TAG_TRUE));
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let tick = js_closure_alloc(crate::fn_info!(maybe_read_more_tick, 0), 1);
    js_closure_set_capture_f64(tick, 0, stream.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(tick as i64);
}

extern "C" fn maybe_read_more_tick(c: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 0));
    follow_replaced_state(stream.get_nanbox_f64());
    let s = &stream;
    // `_read` is user code: re-read every state word after it.
    while !read_in_flight(s.get_nanbox_f64())
        && !stream_hidden_ended(s.get_nanbox_f64())
        && !stream_destroyed(s.get_nanbox_f64())
    {
        let length = buffered(s.get_nanbox_f64());
        if !(length < high_water_mark(s.get_nanbox_f64())
            || (readable_is_flowing(s.get_nanbox_f64()) && length == 0.0))
        {
            break;
        }
        // `read(0)`. A chunk that the decoder holds back whole is progress too.
        let held = held_readable_len(s.get_nanbox_f64());
        invoke_read_once(s.get_nanbox_f64());
        if buffered(s.get_nanbox_f64()) == length && held_readable_len(s.get_nanbox_f64()) == held {
            break;
        }
    }
    set_hidden_value(
        s.get_nanbox_f64(),
        Slot::ReadableReadingMore,
        f64::from_bits(TAG_FALSE),
    );
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `on('readable')` with nothing buffered: `read(0)` on the next tick.
pub(super) fn schedule_read_zero(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let tick = js_closure_alloc(crate::fn_info!(read_zero_tick, 0), 1);
    js_closure_set_capture_f64(tick, 0, stream.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(tick as i64);
}

extern "C" fn read_zero_tick(c: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
    let stream = js_closure_get_capture_f64(c, 0);
    follow_replaced_state(stream);
    let (length, limit) = (buffered(stream), high_water_mark(stream));
    if length <= 0.0 && stream_hidden_ended(stream) {
        schedule_readable_end_next_tick(stream);
        return f64::from_bits(TAG_UNDEFINED);
    }
    // node's `read(0)` starts no `_read` on a full buffer: one left in flight
    // would keep the consumer's next `read()` from restarting the source.
    let full = length > 0.0 && length >= limit;
    if !full && !read_in_flight(stream) {
        invoke_read_once(stream);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// A chunk a synchronous `_read` pushed into a flowing stream waits in the
/// buffer; node's `emitReadable_` then `flow()`s it on the next tick unless
/// the `read()` that called `_read` hands it out first.
pub(super) fn schedule_flow(stream: f64) {
    if has_truthy_hidden(stream, Slot::ReadableFlowScheduled) {
        return;
    }
    set_hidden_value(
        stream,
        Slot::ReadableFlowScheduled,
        f64::from_bits(TAG_TRUE),
    );
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let tick = js_closure_alloc(crate::fn_info!(flow_tick, 0), 1);
    js_closure_set_capture_f64(tick, 0, stream.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(tick as i64);
}

extern "C" fn flow_tick(c: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
    let stream = js_closure_get_capture_f64(c, 0);
    follow_replaced_state(stream);
    set_hidden_value(
        stream,
        Slot::ReadableFlowScheduled,
        f64::from_bits(TAG_FALSE),
    );
    if has_rest(stream) {
        hand_out_rest(stream);
    } else {
        flush_pending_readable_chunks(stream);
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn schedule_readable_event(stream: f64) {
    if get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0) <= 0.0
        || !readable_chunks_nonempty(stream)
    {
        return;
    }
    queue_readable_event(stream);
}

pub(super) fn queue_readable_event(stream: f64) {
    if has_truthy_hidden(stream, hidden_readable_scheduled_key()) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let event = literal_string_value(b"readable");
    if stream_listener_count_for_event(stream.get_nanbox_f64(), event) == 0 {
        return;
    }
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_readable_scheduled_key(),
        f64::from_bits(TAG_TRUE),
    );
    // node's `emitReadable`: the event fires from the next-tick queue, ahead
    // of promise jobs and in order with the stream's other ticks.
    let closure = js_closure_alloc(crate::fn_info!(ns_readable_event_microtask, 0), 1);
    js_closure_set_capture_ptr(closure, 0, stream.get_nanbox_u64() as i64);
    crate::builtins::js_queue_next_tick(closure as i64);
}

pub(super) fn cancel_readable_event(stream: f64) {
    set_hidden_value(
        stream,
        hidden_readable_scheduled_key(),
        f64::from_bits(TAG_FALSE),
    );
}
