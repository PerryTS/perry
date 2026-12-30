//! The two lists of chunks a Readable holds: what `read()` gives and what waits
//! for the flow.
use super::*;

/// Does a pushed chunk go out as 'data' at once?
fn flows_now(stream: f64) -> bool {
    readable_is_flowing(stream)
        && !read_is_sync(stream)
        && pending_readable_chunk_count(stream) == 0
        && !should_defer_initial_data_emit(stream)
}

pub(super) fn append_readable_output_chunk(stream: f64, chunk: f64) -> f64 {
    let added = if readable_object_mode(stream) {
        1.0
    } else {
        readable_chunk_len(stream, chunk) as f64
    };
    let prev = get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0);
    let total = prev + added;
    // node's `addChunk`: a chunk that flows past an empty buffer never enters
    // it, and `length` keeps the 0 it would have again before the event.
    if added > 0.0 && prev == 0.0 && flows_now(stream) && !readable_chunks_nonempty(stream) {
        mark_readable_live_push(stream);
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(stream);
        let chunk = scope.root_nanbox_f64(chunk);
        queue_readable_event(stream.get_nanbox_f64());
        emit_readable_data(stream.get_nanbox_f64(), chunk.get_nanbox_f64());
        return total;
    }
    set_hidden_value(stream, StateData::ReadableBuffered, total);
    if added > 0.0 {
        push_readable_buffered_chunk(stream, chunk);
        mark_readable_live_push(stream);
        schedule_readable_event(stream);
        if flows_now(stream) {
            consume_readable_buffered_front_on_live_emit(stream, chunk);
            emit_readable_data(stream, chunk);
        } else {
            buffer_pending_readable_chunk(stream, chunk);
            if readable_is_flowing(stream) && !should_defer_initial_data_emit(stream) {
                read_more::schedule_flow(stream);
            }
        }
    }
    total
}

pub(super) fn push_readable_buffered_chunk(stream: f64, chunk: f64) {
    let existing = readable_hidden_chunks(stream).unwrap_or_else(|| {
        let arr = crate::array::js_array_alloc(0);
        box_pointer(arr as *const u8)
    });
    if !is_array_like_value(existing) {
        return;
    }
    let arr = raw_ptr_from_value(existing) as *mut crate::array::ArrayHeader;
    let arr = crate::array::js_array_queue_push(arr, chunk);
    set_hidden_value(stream, hidden_chunks_key(), box_pointer(arr as *const u8));
}

/// Empty one of the two lists of buffered chunks. A list whose last chunk was
/// shifted out stays: a new one for each chunk is most of what a flow
/// allocates. The lists must never be one array, which would hold each chunk
/// twice.
fn clear_chunk_list(stream: f64, list: impl StateKey, other: impl StateKey) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    if let Some(chunks) = get_hidden_value(stream.get_nanbox_f64(), list)
        && is_array_like_value(chunks)
        && crate::array::js_array_length(raw_ptr_from_value(chunks) as *const _) == 0
        && get_hidden_value(stream.get_nanbox_f64(), other)
            .is_none_or(|other| other.to_bits() != chunks.to_bits())
    {
        return;
    }
    let empty = box_pointer(crate::array::js_array_alloc(0) as *const u8);
    set_hidden_value(stream.get_nanbox_f64(), list, empty);
}

pub(super) fn clear_readable_buffer(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    clear_chunk_list(
        stream.get_nanbox_f64(),
        hidden_chunks_key(),
        hidden_readable_pending_key(),
    );
    set_hidden_value(stream.get_nanbox_f64(), hidden_buffered_key(), 0.0);
}

pub(super) fn clear_pending_readable_chunks(stream: f64) {
    clear_chunk_list(stream, hidden_readable_pending_key(), hidden_chunks_key());
}
