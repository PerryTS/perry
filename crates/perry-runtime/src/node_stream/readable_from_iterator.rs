//! Drive a live Readable.from iterator one result at a time.
//! A pending next() must return to the agent loop: synchronously collecting
//! the iterator blocks future worker messages and bypasses stream credit.
use super::*;

pub(super) fn pull(stream: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let Some(source) = get_hidden_value(stream.get_nanbox_f64(), READABLE_SOURCE_ITERATOR_KEY)
    else {
        return false;
    };
    let source = scope.root_nanbox_f64(source);
    if stream_hidden_ended(stream.get_nanbox_f64()) || stream_destroyed(stream.get_nanbox_f64()) {
        return false;
    }
    // A paused pipe still fills its readable buffer up to its HWM. This
    // one-result lookahead discovers EOF before the destination's last write
    // completes, so end() suppresses that write's otherwise redundant drain.
    let buffered = get_hidden_value(stream.get_nanbox_f64(), hidden_buffered_key()).unwrap_or(0.0);
    let hwm = get_hidden_value(stream.get_nanbox_f64(), hidden_hwm_key()).unwrap_or(1.0);
    if !readable_is_flowing(stream.get_nanbox_f64()) && buffered >= hwm {
        return true;
    }
    if has_truthy_hidden(
        stream.get_nanbox_f64(),
        readable_from_promises::hidden_readable_from_promise_pending_key(),
    ) {
        return true;
    }
    mark_readable_live_push(stream.get_nanbox_f64());
    set_hidden_value(
        stream.get_nanbox_f64(),
        readable_from_promises::hidden_readable_from_promise_pending_key(),
        f64::from_bits(TAG_TRUE),
    );
    let next = match catch_pipeline_throw(|| unsafe {
        crate::runtime_state_key!(b"next").call_value(source.get_nanbox_f64(), std::ptr::null(), 0)
    }) {
        Ok(next) => scope.root_nanbox_f64(crate::promise::adapt_foreign_promise_value(next)),
        Err(reason) => {
            let reason = scope.root_nanbox_f64(reason);
            destroy_stream(stream.get_nanbox_f64(), reason.get_nanbox_f64());
            return true;
        }
    };
    let promise = if crate::promise::js_value_is_promise(next.get_nanbox_f64()) != 0 {
        crate::value::js_nanbox_get_pointer(next.get_nanbox_f64()) as *mut crate::promise::Promise
    } else {
        crate::promise::js_promise_resolved(next.get_nanbox_f64())
    };
    let promise = scope.root_raw_mut_ptr(promise);
    let fulfill = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(next_fulfilled, 1; with_declared(1)),
        1,
    ));
    let reject = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(next_rejected, 1; with_declared(1)),
        1,
    ));
    fulfill.with_mut_ptr(|f| js_closure_set_capture_f64(f, 0, stream.get_nanbox_f64()));
    reject.with_mut_ptr(|r| js_closure_set_capture_f64(r, 0, stream.get_nanbox_f64()));
    promise.with_mut_ptr(|p| {
        fulfill.with_mut_ptr(|f| {
            reject.with_mut_ptr(|r| crate::promise::js_promise_attach_handlers(p, f, r))
        })
    });
    true
}

/// A `read()` on a paused stream took a chunk. node's `read()` calls `_read`
/// for the next one, whose arrival is the next 'readable'. Here the buffer of
/// an array source already holds every item, so the event is queued directly.
pub(super) fn chunk_taken(stream: f64) {
    if !constructors::reads_a_source(stream)
        || readable_is_flowing(stream)
        || stream_hidden_ended(stream)
        || stream_destroyed(stream)
    {
        return;
    }
    if get_hidden_value(stream, READABLE_SOURCE_ITERATOR_KEY).is_none() {
        queue_readable_event(stream);
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let tick = js_closure_alloc(crate::fn_info!(pull_for_listener, 0), 1);
    js_closure_set_capture_f64(tick, 0, stream.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(tick as i64);
}

/// Whether only 'readable' listeners read this `from()` stream. node's
/// `resume()` leaves such a stream out of flowing mode: a drain would take the
/// chunks before the listener reads them.
pub(super) fn read_by_listener(stream: f64) -> bool {
    if !constructors::reads_a_source(stream) {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let listeners = |event: &'static [u8]| {
        let event = literal_string_value(event);
        stream_listener_count_for_event(stream.get_nanbox_f64(), event)
    };
    listeners(b"readable") > 0
        && listeners(b"data") == 0
        && crate::array::js_array_length(raw_ptr_from_value(pipe_destinations(
            stream.get_nanbox_f64(),
        )) as *const crate::array::ArrayHeader)
            == 0
}

/// Whether the stream itself takes the items of its source, so that a direct
/// `next()` on the source would take one from its other readers. A Duplex
/// always does.
pub(super) fn pulls_by_itself(stream: f64) -> bool {
    has_writable_side(stream)
        || readable_is_flowing(stream)
        || has_truthy_hidden(
            stream,
            readable_from_promises::hidden_readable_from_promise_pending_key(),
        )
}

/// Without a 'readable' listener nothing is pulled: `for await` after a first
/// `read()` calls the source's `next()` itself, and a pull would take its item.
extern "C" fn pull_for_listener(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let event = literal_string_value(b"readable");
    if stream_listener_count_for_event(stream.get_nanbox_f64(), event) > 0
        && !readable_is_flowing(stream.get_nanbox_f64())
        && !readable_chunks_nonempty(stream.get_nanbox_f64())
    {
        invoke_read_once(stream.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn next_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    result: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let result = scope.root_nanbox_f64(result);
    set_hidden_value(
        stream.get_nanbox_f64(),
        readable_from_promises::hidden_readable_from_promise_pending_key(),
        f64::from_bits(TAG_FALSE),
    );
    if stream_destroyed(stream.get_nanbox_f64()) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let step = object_ptr_from_value(result.get_nanbox_f64()).map(|obj| {
        let done = unsafe { crate::runtime_state_key!(b"done").read_object(obj) };
        let done = crate::value::js_is_truthy(done) != 0;
        let obj = object_ptr_from_value(result.get_nanbox_f64()).unwrap();
        let value = unsafe { crate::runtime_state_key!(b"value").read_object(obj) };
        (done, value)
    });
    let Some((done, value)) = step else {
        let message = literal_string_value(b"Iterator result is not an object");
        let error = crate::error::js_error_new_kind_from_value(
            crate::error::ERROR_KIND_TYPE_ERROR,
            message,
        );
        destroy_stream(stream.get_nanbox_f64(), box_pointer(error.cast()));
        return f64::from_bits(TAG_UNDEFINED);
    };
    read_more::note_push(stream.get_nanbox_f64());
    if done {
        mark_stream_ended(stream.get_nanbox_f64());
    } else {
        // Publish the chunk in the existing queue before scheduling delivery.
        // If a pipe paused during next(), resume drains this same queue.
        let value = scope.root_nanbox_f64(value);
        let chunks = scope.root_nanbox_f64(ensure_hidden_array(
            stream.get_nanbox_f64(),
            hidden_chunks_key(),
        ));
        let chunks = crate::array::js_array_push_f64(
            raw_ptr_from_value(chunks.get_nanbox_f64()) as *mut crate::array::ArrayHeader,
            value.get_nanbox_f64(),
        );
        let chunks = scope.root_raw_mut_ptr(chunks);
        set_hidden_value(
            stream.get_nanbox_f64(),
            hidden_chunks_key(),
            chunks.with_const_ptr(box_pointer),
        );
        initialize_readable_from_buffered_length(
            stream.get_nanbox_f64(),
            chunks.with_const_ptr(box_pointer),
        );
    }
    let flowing = readable_is_flowing(stream.get_nanbox_f64());
    if done && !flowing {
        queue_readable_event(stream.get_nanbox_f64());
    }
    if done && !readable_chunks_nonempty(stream.get_nanbox_f64()) {
        schedule_readable_end(stream.get_nanbox_f64());
    } else if flowing {
        schedule_readable_from_drain(stream.get_nanbox_f64());
    } else {
        schedule_readable_event(stream.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn next_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let reason = scope.root_nanbox_f64(reason);
    set_hidden_value(
        stream.get_nanbox_f64(),
        readable_from_promises::hidden_readable_from_promise_pending_key(),
        f64::from_bits(TAG_FALSE),
    );
    if !stream_destroyed(stream.get_nanbox_f64()) {
        destroy_stream(stream.get_nanbox_f64(), reason.get_nanbox_f64());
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
        assert!(pull(stream.get_nanbox_f64()));
        crate::promise::js_promise_run_microtasks();
        for _ in 0..3 {
            assert!(pull(stream.get_nanbox_f64()));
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
        assert!(pull(stream.get_nanbox_f64()));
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
