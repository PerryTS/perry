//! The source of a `Readable.from()`, read as node's `from.js` does: a `_read`
//! asks the iterator for chunks until `push()` says that the buffer is full, so
//! one chunk is ready ahead for whoever reads next. An iterator that is not
//! async answers inside that `_read`.
use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

// What the `_read` closure of a stream with a source keeps. It lives as long as
// the stream, so a chunk needs no closure of its own.
const ON_RESULT: u32 = 0;
const ON_FAILURE: u32 = 1;
/// Undefined for an async iterator.
const SYNC: u32 = 2;
pub(super) const READ_CAPTURES: u32 = 3;

/// `SYNC` of an iterator whose results are not promises.
const VALUES: f64 = 1.0;
/// The same after it gave a promise as a value: node awaits every one from
/// there on.
const PROMISED_VALUES: f64 = 2.0;

/// Make `source` what the `_read` closure of `stream` reads.
pub(super) fn attach(stream: &RuntimeHandle<'_>, source: f64, is_async: bool) {
    let scope = RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let s = || stream.get_nanbox_f64();
    let result = crate::fn_info!(source_answered, 1; with_declared(1));
    let result = rooted_closure(&scope, result, &[stream]);
    let failure = crate::fn_info!(source_failed, 1; with_declared(1));
    let failure = rooted_closure(&scope, failure, &[stream]);
    let Some(read) = read_closure(s()) else {
        return;
    };
    js_closure_set_capture_f64(read, ON_RESULT, result.get_nanbox_f64());
    js_closure_set_capture_f64(read, ON_FAILURE, failure.get_nanbox_f64());
    if !is_async {
        js_closure_set_capture_f64(read, SYNC, VALUES);
    }
    set_hidden_value(s(), READABLE_SOURCE_ITERATOR_KEY, source.get_nanbox_f64());
    // Only the end of the source ends the stream, never an empty buffer.
    mark_readable_live_push(s());
}

/// The source of a new stream. One that decodes or checks its chunks starts
/// `item_by_item`, never from an array, see [`read_items_alone`].
pub(super) fn normalize_readable_from_input(
    iterable: f64,
    item_by_item: bool,
) -> NormalizedReadableInput {
    let input = normalize_readable_input(iterable);
    if !item_by_item || input.source_iterator.is_some() {
        return input;
    }
    normalized_live_iterator(crate::symbol::js_get_iterator(input.chunks), false)
}

/// A stream with an encoding reads its array item by item: the decoder keeps a
/// split character from one item to the next, and a `read()` joins whatever is
/// buffered, which must be no more than node has read by then.
pub(super) fn read_items_alone(stream: &RuntimeHandle<'_>) {
    let s = || stream.get_nanbox_f64();
    if !constructors::reads_a_source(s())
        || get_hidden_value(s(), READABLE_SOURCE_ITERATOR_KEY).is_some()
        || !readable_chunks_nonempty(s())
        || stream_destroyed(s())
    {
        return;
    }
    let Some(chunks) = readable_hidden_chunks(s()).filter(|chunks| is_array_like_value(*chunks))
    else {
        return;
    };
    let scope = RuntimeHandleScope::new();
    let items = scope.root_nanbox_f64(crate::symbol::js_get_iterator(chunks));
    // A new list: the items stay in the one that the iterator reads.
    let none = rooted_empty_array(&scope);
    set_hidden_value(s(), hidden_chunks_key(), none.get_nanbox_f64());
    set_hidden_value(s(), hidden_buffered_key(), 0.0);
    clear_pending_readable_chunks(s());
    attach(stream, items.get_nanbox_f64(), false);
    let event = literal_string_value(b"readable");
    if readable_is_flowing(s()) || stream_listener_count_for_event(s(), event) > 0 {
        read_more::schedule_read_zero(s());
    }
}

fn read_closure(stream: f64) -> Option<*mut ClosureHeader> {
    get_hidden_value(stream, hidden_read_key()).map(|read| raw_ptr_from_value(read) as *mut _)
}

fn is_async(stream: f64) -> bool {
    read_closure(stream)
        .is_none_or(|read| js_closure_get_capture_f64(read, SYNC).to_bits() != VALUES.to_bits())
}

fn pending_key() -> Slot {
    readable_from_promises::hidden_readable_from_promise_pending_key()
}

fn set_pending(stream: &RuntimeHandle<'_>, pending: bool) {
    let pending = f64::from_bits(if pending { TAG_TRUE } else { TAG_FALSE });
    set_hidden_value(stream.get_nanbox_f64(), pending_key(), pending);
}

/// node's `_read` of a `from()`: a call that still waits for the source goes on
/// by itself.
pub(super) fn pull(stream: f64) {
    if stream_hidden_ended(stream)
        || stream_destroyed(stream)
        || has_truthy_hidden(stream, pending_key())
    {
        return;
    }
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    set_pending(&stream, true);
    ask(&stream);
}

/// Ask the source until the buffer is full, or until an answer has to come.
fn ask(stream: &RuntimeHandle<'_>) {
    let s = || stream.get_nanbox_f64();
    loop {
        let (Some(source), Some(read)) = (
            get_hidden_value(s(), READABLE_SOURCE_ITERATOR_KEY),
            read_closure(s()),
        ) else {
            return;
        };
        let mode = js_closure_get_capture_f64(read, SYNC);
        let scope = RuntimeHandleScope::new();
        let step = catch_pipeline_throw(|| unsafe {
            crate::runtime_state_key!(b"next").call_value(source, std::ptr::null(), 0)
        });
        let answer = match step {
            Ok(answer) => scope.root_nanbox_f64(answer),
            Err(reason) => return fail_in_read(stream, reason),
        };
        // An object with a `next()` alone does not say what it gives.
        if mode.to_bits() == TAG_UNDEFINED
            || crate::promise::js_value_is_promise(answer.get_nanbox_f64()) != 0
        {
            return wait_for(stream, &answer, None);
        }
        let value = match step_of(&answer) {
            Step::Value(value) => scope.root_nanbox_f64(value),
            Step::Done => return finish(stream),
            Step::Invalid(error) => return fail_in_read(stream, error),
        };
        value.set_nanbox_f64(crate::promise::adapt_foreign_promise_value(
            value.get_nanbox_f64(),
        ));
        let promised = crate::promise::js_value_is_promise(value.get_nanbox_f64()) != 0;
        if promised || mode == PROMISED_VALUES {
            if let Some(read) = read_closure(s()) {
                js_closure_set_capture_f64(read, SYNC, PROMISED_VALUES);
            }
            async_iterator::read_for_waiting_read(s());
            let info = crate::fn_info!(value_fulfilled, 1; with_declared(1));
            let fulfilled = rooted_closure(&scope, info, &[stream]);
            return wait_for(stream, &value, Some(&fulfilled));
        }
        if !take(stream, value.get_nanbox_f64()) {
            set_pending(stream, false);
            async_iterator::read_for_waiting_read(s());
            // The `read()` that runs this takes the chunk only after it.
            return read_more::maybe_read_more(s(), true);
        }
    }
}

/// Go on when `answer`, a promise or not, is fulfilled.
fn wait_for(
    stream: &RuntimeHandle<'_>,
    answer: &RuntimeHandle<'_>,
    fulfilled: Option<&RuntimeHandle<'_>>,
) {
    let scope = RuntimeHandleScope::new();
    let answer = crate::promise::adapt_foreign_promise_value(answer.get_nanbox_f64());
    let promise = if crate::promise::js_value_is_promise(answer) != 0 {
        crate::value::js_nanbox_get_pointer(answer) as *mut crate::promise::Promise
    } else {
        crate::promise::js_promise_resolved(answer)
    };
    let promise = scope.root_raw_mut_ptr(promise);
    let Some(read) = read_closure(stream.get_nanbox_f64()) else {
        return;
    };
    let fulfilled = fulfilled.map_or_else(
        || js_closure_get_capture_f64(read, ON_RESULT),
        |fulfilled| fulfilled.get_nanbox_f64(),
    );
    let failed = js_closure_get_capture_f64(read, ON_FAILURE);
    promise.with_mut_ptr(|promise| {
        crate::promise::js_promise_attach_handlers(
            promise,
            raw_ptr_from_value(fulfilled) as *mut ClosureHeader,
            raw_ptr_from_value(failed) as *mut ClosureHeader,
        )
    });
}

enum Step {
    Value(f64),
    Done,
    Invalid(f64),
}

fn step_of(result: &RuntimeHandle<'_>) -> Step {
    let mut step = Step::Done;
    // A getter of the result can throw.
    let thrown = catch_pipeline_throw(|| {
        step = read_step(result);
        f64::from_bits(TAG_UNDEFINED)
    });
    thrown.map_or_else(Step::Invalid, |_| step)
}

fn read_step(result: &RuntimeHandle<'_>) -> Step {
    let Some(object) = object_ptr_from_value(result.get_nanbox_f64()) else {
        let message = literal_string_value(b"Iterator result is not an object");
        let kind = crate::error::ERROR_KIND_TYPE_ERROR;
        let error = crate::error::js_error_new_kind_from_value(kind, message);
        return Step::Invalid(box_pointer(error.cast()));
    };
    let done = unsafe { crate::runtime_state_key!(b"done").read_object(object) };
    if crate::value::js_is_truthy(done) != 0 {
        return Step::Done;
    }
    let object = object_ptr_from_value(result.get_nanbox_f64()).unwrap();
    Step::Value(unsafe { crate::runtime_state_key!(b"value").read_object(object) })
}

/// node's `push(value)`, whose answer says whether to ask for the next one. A
/// loop that waits gets the chunk without the buffer in between.
fn take(stream: &RuntimeHandle<'_>, value: f64) -> bool {
    let s = || stream.get_nanbox_f64();
    if stream_destroyed(s()) {
        // Dropped: a read that waits is settled behind the 'close'.
        return false;
    }
    if value.to_bits() == TAG_NULL {
        if let Err(error) = catch_pipeline_throw(|| throw_writable_null_chunk()) {
            fail(stream, error);
        }
        return false;
    }
    read_more::note_push(s());
    let limit = read_more::high_water_mark(s());
    if readable_object_mode(s()) && readable_encoding_tag(s()).is_none() {
        if async_iterator::give_to_waiting_read(s(), value) {
            // In node the chunk is still in the buffer now. The `read()` that
            // takes it asks on, except when an iterator that is not async
            // answers inside that very `read()`.
            return limit > if is_async(s()) { 0.0 } else { 1.0 };
        }
        append_readable_output_chunk(s(), value);
    } else {
        let Some(value) = checked_push_chunk(stream, value) else {
            return false;
        };
        push_value(s(), value, UTF8_TAG);
        // The `read()` around a source that is not async takes it afterwards.
        if is_async(s()) {
            async_iterator::read_for_waiting_read(s());
        }
    }
    let length = read_more::buffered(s());
    length < limit || length == 0.0
}

/// node's `push(null)`.
fn finish(stream: &RuntimeHandle<'_>) {
    set_pending(stream, false);
    if stream_destroyed(stream.get_nanbox_f64()) {
        async_iterator::end_after_destroy(stream.get_nanbox_f64());
    } else {
        async_iterator::read_for_waiting_read(stream.get_nanbox_f64());
        push_chunk(stream.get_nanbox_f64(), f64::from_bits(TAG_NULL));
    }
}

/// The source failed inside `_read`, so the reader still gets what is buffered.
fn fail_in_read(stream: &RuntimeHandle<'_>, reason: f64) {
    let scope = RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    async_iterator::read_for_waiting_read(stream.get_nanbox_f64());
    if read_more::read_is_sync(stream.get_nanbox_f64()) {
        read_more::mark_read_failed(stream.get_nanbox_f64());
    }
    fail(stream, reason.get_nanbox_f64());
}

pub(super) fn fail(stream: &RuntimeHandle<'_>, reason: f64) {
    let scope = RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    set_pending(stream, false);
    // Does nothing on a stream that is destroyed: what that said stays.
    destroy_stream(stream.get_nanbox_f64(), reason.get_nanbox_f64());
    async_iterator::cut_waiting_read(stream.get_nanbox_f64());
}

extern "C" fn source_answered(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    result: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let result = scope.root_nanbox_f64(result);
    match step_of(&result) {
        Step::Value(value) => go_on(&stream, value),
        Step::Done => finish(&stream),
        Step::Invalid(error) => fail(&stream, error),
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn value_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    go_on(&stream, value);
    f64::from_bits(TAG_UNDEFINED)
}

fn go_on(stream: &RuntimeHandle<'_>, value: f64) {
    if take(stream, value) {
        ask(stream);
    } else {
        set_pending(stream, false);
    }
}

extern "C" fn source_failed(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    fail(&stream, reason);
    f64::from_bits(TAG_UNDEFINED)
}

/// A `read()` on a paused stream took a chunk of an array. node's `read()` calls
/// `_read` for the next one, whose arrival is the next 'readable'; here the
/// buffer holds every item already.
pub(super) fn chunk_taken(stream: f64) {
    if constructors::reads_a_source(stream)
        && get_hidden_value(stream, READABLE_SOURCE_ITERATOR_KEY).is_none()
        && !readable_is_flowing(stream)
        && !stream_hidden_ended(stream)
        && !stream_destroyed(stream)
    {
        queue_readable_event(stream);
    }
}

/// node's `readableListening`: `resume()` leaves a stream with a 'readable'
/// listener out of flowing mode, also when a 'data' listener or a pipe waits. A
/// drain would take the chunks before the listener reads them.
pub(super) fn read_by_listener(stream: f64) -> bool {
    stream_listener_count_for_event(stream, literal_string_value(b"readable")) > 0
}

/// `readableFlowing` as node reports it: `false` beside a 'readable' listener,
/// where the record holds `null` for a stream that nobody paused.
pub(super) fn reported_flowing(stream: f64) -> f64 {
    let flowing = readable_flowing_value(stream);
    if flowing.to_bits() == TAG_NULL && read_by_listener(stream) {
        return f64::from_bits(TAG_FALSE);
    }
    flowing
}

/// `isPaused()`: only a stream that was paused, not one that never flowed.
pub(super) fn reported_paused(stream: f64) -> f64 {
    f64::from_bits(if reported_flowing(stream).to_bits() == TAG_FALSE {
        TAG_TRUE
    } else {
        TAG_FALSE
    })
}

/// node's `updateReadableListening`: without its last 'readable' listener a
/// stream that has a 'data' listener or a pipe flows, on the next tick.
pub(super) fn readable_listener_removed(stream: f64) {
    if get_hidden_value(stream, hidden_readable_flag_key()).is_none()
        || !read_by_data(stream) && readable_flowing_value(stream).to_bits() == TAG_NULL
    {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let tick = js_closure_alloc(crate::fn_info!(update_readable_listening, 0), 1);
    js_closure_set_capture_f64(tick, 0, stream.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(tick as i64);
}

fn read_by_data(stream: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    stream_listener_count_for_event(stream.get_nanbox_f64(), literal_string_value(b"data")) > 0
        || crate::array::js_array_length(raw_ptr_from_value(pipe_destinations(
            stream.get_nanbox_f64(),
        )) as *const crate::array::ArrayHeader)
            > 0
}

extern "C" fn update_readable_listening(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let s = || stream.get_nanbox_f64();
    if has_truthy_hidden(s(), hidden_readable_resume_scheduled_key()) && !readable_is_paused(s()) {
        set_readable_flowing(s(), f64::from_bits(TAG_TRUE));
    } else if read_by_data(s()) {
        if !readable_is_flowing(s()) {
            resume_readable_stream(s());
        }
    } else if !read_by_listener(s()) {
        set_hidden_value(s(), Slot::ReadableFlowing, f64::from_bits(TAG_NULL));
    }
    f64::from_bits(TAG_UNDEFINED)
}

#[cfg(test)]
mod tests {
    use super::*;
    thread_local! {
        static NEXTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }
    extern "C" fn next(_: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
        let count = NEXTS.with(|n| {
            let count = n.get();
            n.set(count + 1);
            count
        });
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(buffer_value_from_bytes(&[count as u8; 1024]));
        let result =
            scope.root_nanbox_f64(box_pointer(crate::object::js_object_alloc(0, 2).cast()));
        set_visible_own_value(
            result.get_nanbox_f64(),
            crate::runtime_state_key!(b"done"),
            f64::from_bits(if count == 4 { TAG_TRUE } else { TAG_FALSE }),
        );
        set_visible_own_value(
            result.get_nanbox_f64(),
            crate::runtime_state_key!(b"value"),
            value.get_nanbox_f64(),
        );
        result.get_nanbox_f64()
    }
    fn read_zero(stream: f64) {
        super::super::js_node_stream_method_read(raw_ptr_from_value(stream) as i64, 0.0);
    }
    #[test]
    fn synchronous_iterator_is_lazy_and_stops_at_readable_credit() {
        NEXTS.with(|n| n.set(0));
        let scope = crate::gc::RuntimeHandleScope::new();
        let source =
            scope.root_nanbox_f64(box_pointer(crate::object::js_object_alloc(0, 1).cast()));
        let next = js_closure_alloc(crate::fn_info!(next, 0), 0);
        set_visible_own_value(
            source.get_nanbox_f64(),
            crate::runtime_state_key!(b"next"),
            box_pointer(next.cast()),
        );
        let options =
            scope.root_nanbox_f64(box_pointer(crate::object::js_object_alloc(0, 2).cast()));
        set_visible_own_value(
            options.get_nanbox_f64(),
            crate::runtime_state_key!(b"objectMode"),
            f64::from_bits(TAG_FALSE),
        );
        set_visible_own_value(
            options.get_nanbox_f64(),
            crate::runtime_state_key!(b"highWaterMark"),
            1024.0,
        );
        let stream = scope.root_nanbox_f64(constructors::js_node_stream_readable_from_options(
            source.get_nanbox_f64(),
            options.get_nanbox_f64(),
        ));
        assert_eq!(
            NEXTS.with(std::cell::Cell::get),
            0,
            "construction must not exhaust the source"
        );
        read_zero(stream.get_nanbox_f64());
        crate::promise::js_promise_run_microtasks();
        for _ in 0..3 {
            read_zero(stream.get_nanbox_f64());
        }
        crate::promise::js_promise_run_microtasks();
        assert_eq!(
            NEXTS.with(std::cell::Cell::get),
            1,
            "a paused source stops at its HWM"
        );
        assert_eq!(
            get_hidden_value(stream.get_nanbox_f64(), hidden_buffered_key()),
            Some(1024.0)
        );
        crate::gc::js_gc_collect();
        let chunk = scope.root_nanbox_f64(super::super::js_node_stream_method_read(
            raw_ptr_from_value(stream.get_nanbox_f64()) as i64,
            f64::from_bits(TAG_UNDEFINED),
        ));
        crate::buffer::bytes::no_gc(|no_gc| {
            assert_eq!(
                crate::buffer::bytes::bytes(chunk.get_nanbox_f64(), no_gc).unwrap(),
                &[0; 1024]
            )
        });
        read_zero(stream.get_nanbox_f64());
        crate::promise::js_promise_run_microtasks();
        assert_eq!(NEXTS.with(std::cell::Cell::get), 2);
        destroy_stream(stream.get_nanbox_f64(), f64::from_bits(TAG_UNDEFINED));
        crate::promise::js_promise_run_microtasks();
    }
    #[test]
    fn eager_iterator_sabotage_turns_credit_witness_red() {
        let witness = "node_stream::readable_from_iterator::tests::synchronous_iterator_is_lazy_and_stops_at_readable_credit";
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", witness, "--nocapture", "--test-threads=1"])
            .env("PERRY_TEST_STREAM_SABOTAGE", "eager_iterator_from")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&result.stdout).contains("running 1 test"));
        assert!(
            !result.status.success(),
            "eager iterator materialization must turn the credit witness red"
        );
    }
}
