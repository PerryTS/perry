use super::*;

pub(super) fn hidden_readable_from_promise_pending_key() -> Slot {
    Slot::ReadableFromPromisePending
}

pub(super) fn attach_readable_from_promise_chunk(stream: f64, chunk: f64) -> bool {
    if crate::promise::js_value_is_promise(chunk) == 0 {
        return false;
    }
    if has_truthy_hidden(stream, hidden_readable_from_promise_pending_key()) {
        return true;
    }
    let promise = crate::value::js_nanbox_get_pointer(chunk) as *mut crate::promise::Promise;
    match crate::promise::js_promise_state(promise) {
        1 => {
            settle_readable_from_promise_fulfilled(
                stream,
                chunk,
                crate::promise::js_promise_result(promise),
            );
            return true;
        }
        2 => {
            settle_readable_from_promise_rejected(
                stream,
                chunk,
                crate::promise::js_promise_result(promise),
            );
            return true;
        }
        _ => {}
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(chunk);
    let handler = |info| rooted_closure(&scope, info, &[&stream, &chunk]);
    let fulfill = handler(crate::fn_info!(ns_readable_from_promise_fulfilled, 1));
    let reject = handler(crate::fn_info!(ns_readable_from_promise_rejected, 1));
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_readable_from_promise_pending_key(),
        f64::from_bits(TAG_TRUE),
    );
    let closure = |handle: crate::gc::RuntimeHandle<'_>| {
        raw_ptr_from_value(handle.get_nanbox_f64()) as *mut ClosureHeader
    };
    crate::promise::js_promise_attach_handlers(
        crate::value::js_nanbox_get_pointer(chunk.get_nanbox_f64()) as *mut _,
        closure(fulfill),
        closure(reject),
    );
    true
}

pub(super) fn consume_readable_buffered_front(stream: f64, chunk: f64) {
    let Some(chunks) = readable_hidden_chunks(stream) else {
        return;
    };
    consume_front_of(stream, chunks, chunk);
}

/// Take `chunk`, the first of `chunks`, the buffer of `stream`.
pub(super) fn consume_front_of(stream: f64, chunks: f64, chunk: f64) {
    if !is_array_like_value(chunks) {
        clear_readable_buffer(stream);
        return;
    }
    let arr = raw_ptr_from_value(chunks) as *mut crate::array::ArrayHeader;
    let len = crate::array::js_array_length(arr);
    if len == 0 {
        clear_readable_buffer(stream);
        return;
    }
    let _ = crate::array::js_array_shift_f64(arr);
    if len == 1 {
        clear_readable_buffer(stream);
        return;
    }
    let consumed = if readable_object_mode(stream) {
        1.0
    } else {
        readable_chunk_len(stream, chunk) as f64
    };
    let remaining =
        (get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0) - consumed).max(0.0);
    set_hidden_value(stream, hidden_buffered_key(), remaining);
    set_hidden_value(stream, StateData::ReadableBuffered, remaining);
}

fn settle_readable_from_promise_fulfilled(stream: f64, chunk: f64, value: f64) {
    set_hidden_value(
        stream,
        hidden_readable_from_promise_pending_key(),
        f64::from_bits(TAG_FALSE),
    );
    if stream_destroyed(stream) {
        return;
    }
    // The `data` listeners are user code.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let value = scope.root_nanbox_f64(value);
    consume_readable_buffered_front(stream.get_nanbox_f64(), chunk);
    if readable_is_flowing(stream.get_nanbox_f64()) {
        emit_readable_data_unchecked(stream.get_nanbox_f64(), value.get_nanbox_f64());
        schedule_readable_from_drain(stream.get_nanbox_f64());
    } else {
        buffer_pending_readable_chunk(stream.get_nanbox_f64(), value.get_nanbox_f64());
    }
}

fn settle_readable_from_promise_rejected(stream: f64, chunk: f64, reason: f64) {
    set_hidden_value(
        stream,
        hidden_readable_from_promise_pending_key(),
        f64::from_bits(TAG_FALSE),
    );
    if !stream_destroyed(stream) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(stream);
        let reason = scope.root_nanbox_f64(reason);
        consume_readable_buffered_front(stream.get_nanbox_f64(), chunk);
        let event = literal_string_value(b"error");
        let _ = emit_stream_event(stream.get_nanbox_f64(), event, &[reason.get_nanbox_f64()]);
        destroy_stream(stream.get_nanbox_f64(), f64::from_bits(TAG_UNDEFINED));
    }
}

pub(super) extern "C" fn ns_readable_from_promise_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let chunk = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    settle_readable_from_promise_fulfilled(stream, chunk, value);
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) extern "C" fn ns_readable_from_promise_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let chunk = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    settle_readable_from_promise_rejected(stream, chunk, reason);
    f64::from_bits(TAG_UNDEFINED)
}
