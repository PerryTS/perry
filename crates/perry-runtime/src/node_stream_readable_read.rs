//! Readable `read()` consumption helpers, split from node_stream_readwrite.rs.
use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

/// Test seam marking an allocation inside a window that holds JS values: a
/// test installs a hook that collects here, standing in for a collection
/// triggered by that allocation. Compiles to nothing outside tests.
#[inline(always)]
pub(super) fn allocation_point() {
    #[cfg(test)]
    rooted_gc_tests::at_allocation_point();
}

pub(super) fn read_stream_with_size_arg(stream: f64, size: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(read_stream_with_size_arg_inner(stream, size));
    // A native codec can resume after the buffer drops below the mark.
    super::write_state::readable_maybe_read_more(s.get_nanbox_f64());
    if chunk.get_nanbox_u64() != TAG_NULL {
        super::readable_from_iterator::chunk_taken(s.get_nanbox_f64());
    }
    chunk.get_nanbox_f64()
}

/// `read(n)` as the program calls it: node's also emits what it returns as
/// 'data', for the listeners and pipes beside a 'readable' listener.
pub(super) fn read_and_emit(stream: f64, size: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(read_stream_with_size_arg(stream, size));
    if chunk.get_nanbox_u64() == TAG_NULL {
        return chunk.get_nanbox_f64();
    }
    let [errored, closed] = read_slots(
        s.get_nanbox_f64(),
        [super::hidden_error_key(), Slot::CloseEmitted],
    );
    if errored.to_bits() == TAG_UNDEFINED && closed.to_bits() != TAG_TRUE {
        let _ = emit_stream_event(
            s.get_nanbox_f64(),
            literal_string_value(b"data"),
            &[chunk.get_nanbox_f64()],
        );
        write_chunk_to_pipe_destinations(s.get_nanbox_f64(), chunk.get_nanbox_f64());
    }
    chunk.get_nanbox_f64()
}

fn read_stream_with_size_arg_inner(stream: f64, size: f64) -> f64 {
    let size_value = JSValue::from_bits(size.to_bits());
    if size_value.is_undefined() || !size_value.is_number() {
        return read_stream_default_size(stream);
    }
    let size = size_value.as_number();
    if size.is_nan() {
        return read_stream_default_size(stream);
    }
    let size = size.trunc();
    // node's `howMuchToRead`: in object mode any size takes one chunk.
    if size > 0.0 && readable_object_mode(stream) {
        return read_stream_default_size(stream);
    }
    read_stream_exact_size(stream, size)
}

pub(super) fn read_stream_default_size(stream: f64) -> f64 {
    // `_read` is user code and can collect.
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let taking = super::read_more::head_units(stream.get_nanbox_f64());
    super::read_ahead(stream.get_nanbox_f64(), taking);
    read_stream_available_default(stream.get_nanbox_f64())
}

/// The UTF-16 units of a string.
pub(super) fn text_units(text: f64) -> usize {
    if JSValue::from_bits(text.to_bits()).is_short_string() {
        return unsafe { crate::object::string_value_utf16_len(text) }.unwrap_or(0) as usize;
    }
    crate::string::js_string_length(crate::value::js_get_string_pointer_unified(text) as *const _)
        as usize
}

/// All the strings of `parts`, however many they are, as one.
pub(super) fn joined_text(parts: &RuntimeHandle<'_>) -> f64 {
    if rooted_array_len(parts) == 1 {
        return rooted_array_at(parts, 0);
    }
    let empty = crate::string::js_string_from_bytes(b"".as_ptr(), 0);
    let parts = raw_ptr_from_value(parts.get_nanbox_f64()) as *const crate::array::ArrayHeader;
    f64::from_bits(JSValue::string_ptr(crate::array::js_array_join(parts, empty)).bits())
}

/// The byte length of `value`'s chunk bytes.
fn chunk_byte_len(value: f64) -> usize {
    if let Ok(len) = crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(value, scope).map(|bytes| bytes.len())
    }) {
        return len;
    }
    let mut bytes = Vec::new();
    append_chunk_bytes(value, &mut bytes, 0);
    bytes.len()
}

/// node's `read()` on an empty buffer: after EOF (`state.ended`,
/// `state.length === 0`) it calls `endReadable`, so the reader that asked —
/// typically a `'readable'` listener woken by the EOF — gets `'end'`. Before
/// EOF it just returns `null`.
fn read_found_buffer_empty(stream: f64) {
    if stream_hidden_ended(stream) {
        cancel_readable_event(stream);
        refresh_readable_aborted_flag(stream);
        mark_disturbed(stream);
        schedule_readable_end(stream);
    }
}

pub(super) fn read_stream_available_default(stream: f64) -> f64 {
    if get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0) <= 0.0 {
        read_found_buffer_empty(stream);
        return f64::from_bits(TAG_NULL);
    }
    if readable_object_mode(stream) {
        return read_stream_object_mode_chunk(stream);
    }

    // Rebuilding the buffer and decoding allocate, so the stream and the
    // buffered chunks are held in handles (a rooted GC array, never a Rust
    // `Vec` the collector cannot see).
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = &stream;

    // `read()` with no size argument mirrors Node's `howMuchToRead(NaN)`:
    // a FLOWING stream consumes ONE chunk (the buffer head) so 'data'
    // emission preserves chunk boundaries, while a paused stream drains the
    // entire internal buffer and returns it as a single value — Node only
    // takes `state.buffer.first()` when `state.flowing && state.length`.
    // Sized `read(n)` (read_stream_exact_size) still spans chunks.
    // (#1545, #2484)
    let values = buffered_chunks(&scope, &stream);
    if rooted_array_len(&values) == 0 {
        read_found_buffer_empty(s.get_nanbox_f64());
        return f64::from_bits(TAG_NULL);
    }

    // Node's `howMuchToRead(NaN)` (internal/streams/readable, v26): WITHOUT a
    // string decoder, `read()` always returns just the head chunk — one buffer
    // at a time — even when the stream is paused. Only a *decoded* (setEncoding)
    // paused stream concatenates the entire buffer into a single string. So we
    // drain the whole buffer here only when paused AND a decoder is active;
    // otherwise fall through to the head-only path below.
    if !readable_is_flowing(s.get_nanbox_f64())
        && readable_encoding_tag(s.get_nanbox_f64()).is_some()
    {
        return drain_whole_buffer(&stream, &values);
    }

    let head = scope.root_nanbox_f64(rooted_array_at(&values, 0));
    let taken = super::readable_chunk_len(s.get_nanbox_f64(), head.get_nanbox_f64());
    let remaining_len = consume_front(&stream, &values, 1, None, taken);
    mark_disturbed(s.get_nanbox_f64());
    if stream_hidden_ended(s.get_nanbox_f64()) && remaining_len == 0 {
        clear_pending_readable_chunks(s.get_nanbox_f64());
        queue_readable_event(s.get_nanbox_f64());
        schedule_readable_end(s.get_nanbox_f64());
    }

    if readable_encoding_tag(s.get_nanbox_f64()).is_some() {
        return super::decode_readable_chunk_for_encoding(
            s.get_nanbox_f64(),
            head.get_nanbox_f64(),
        )
        .unwrap_or(f64::from_bits(TAG_NULL));
    }

    let mut bytes = Vec::new();
    append_chunk_bytes(head.get_nanbox_f64(), &mut bytes, 0);
    buffer_value_from_bytes(&bytes)
}

/// Paused-mode `read()` with no size: consume every buffered chunk and return
/// them as one concatenated value (Node's `howMuchToRead(NaN)` returns
/// `state.length` when the stream is not flowing). Clearing the buffer leaves
/// `values` the only holder of the chunks, so it must be a rooted GC array.
fn drain_whole_buffer(stream: &RuntimeHandle<'_>, values: &RuntimeHandle<'_>) -> f64 {
    let s = &stream;
    clear_readable_buffer(s.get_nanbox_f64());
    mark_disturbed(s.get_nanbox_f64());
    clear_pending_readable_chunks(s.get_nanbox_f64());
    if stream_hidden_ended(s.get_nanbox_f64()) {
        queue_readable_event(s.get_nanbox_f64());
        schedule_readable_end(s.get_nanbox_f64());
    }

    if readable_encoding_tag(s.get_nanbox_f64()).is_some() {
        let scope = RuntimeHandleScope::new();
        let decoded = rooted_empty_array(&scope);
        for i in 0..rooted_array_len(values) {
            allocation_point();
            if let Some(value) = super::decode_readable_chunk_for_encoding(
                s.get_nanbox_f64(),
                rooted_array_at(values, i),
            ) {
                rooted_array_push(&decoded, value);
            }
        }
        let count = rooted_array_len(&decoded);
        if count == 0 {
            return f64::from_bits(TAG_NULL);
        }
        return joined_text(&decoded);
    }

    let mut bytes = Vec::new();
    for i in 0..rooted_array_len(values) {
        append_chunk_bytes(rooted_array_at(values, i), &mut bytes, 0);
    }
    buffer_value_from_bytes(&bytes)
}

pub(super) fn read_stream_exact_size(stream: f64, size: f64) -> f64 {
    // `_read` is user code and can collect.
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = &stream;
    let decodes = || {
        let [encoding] = read_slots(s.get_nanbox_f64(), [Slot::ReadableEncoding]);
        JSValue::from_bits(encoding.to_bits()).is_any_string()
    };
    let available = get_hidden_value(s.get_nanbox_f64(), hidden_buffered_key()).unwrap_or(0.0);
    let has_encoding = decodes();
    if has_encoding {
        super::read_more::raise_high_water_mark(s.get_nanbox_f64(), size);
    }
    if size == 0.0
        && available == 0.0
        && stream_hidden_ended(s.get_nanbox_f64())
        && super::http_incoming::is_incoming_message(s.get_nanbox_f64())
    {
        // A zero-byte probe at EOF is not consumption. The request's end
        // must run before the response's subsequently queued close tick.
        schedule_readable_end_next_tick(s.get_nanbox_f64());
        return f64::from_bits(TAG_NULL);
    }
    let taking = if size <= available {
        size.max(0.0)
    } else {
        0.0
    };
    let asked = super::read_ahead(s.get_nanbox_f64(), taking);
    if size <= 0.0 {
        if get_hidden_value(s.get_nanbox_f64(), hidden_buffered_key()).unwrap_or(0.0) <= 0.0 {
            read_found_buffer_empty(s.get_nanbox_f64());
        }
        return f64::from_bits(TAG_NULL);
    }
    let requested = size as usize;
    // Only a `_read` can have changed what was looked up above.
    let available = if asked {
        get_hidden_value(s.get_nanbox_f64(), hidden_buffered_key()).unwrap_or(0.0)
    } else {
        available
    };
    let available = available.max(0.0) as usize;
    if available == 0 {
        read_found_buffer_empty(s.get_nanbox_f64());
        return f64::from_bits(TAG_NULL);
    }
    if requested > available && !stream_hidden_ended(s.get_nanbox_f64()) {
        return f64::from_bits(TAG_NULL);
    }
    if if asked { decodes() } else { has_encoding } {
        return read_text(&stream, requested.min(available));
    }
    if requested >= available {
        return read_stream_exact_bytes(&stream, available);
    }

    read_stream_exact_bytes(&stream, requested)
}

/// The stream's buffer as the array `read()` consumes in place.
fn buffered_chunks<'s>(
    scope: &'s RuntimeHandleScope,
    stream: &RuntimeHandle<'_>,
) -> RuntimeHandle<'s> {
    let chunks = readable_hidden_chunks(stream.get_nanbox_f64());
    if let Some(chunks) = chunks.filter(|chunks| is_array_like_value(*chunks)) {
        return scope.root_nanbox_f64(chunks);
    }
    let Some(chunks) = chunks else {
        return rooted_empty_array(scope);
    };
    let values = chunk_values_snapshot(scope, chunks);
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_chunks_key(),
        values.get_nanbox_f64(),
    );
    values
}

/// The pending list, when it holds the same chunks as the buffer. Every
/// `read()` leaves it so, and `push`/`unshift` that do not emit keep it so;
/// comparing the length and both ends is enough to tell, without a walk.
fn mirrored_pending<'s>(
    scope: &'s RuntimeHandleScope,
    stream: &RuntimeHandle<'_>,
    values: &RuntimeHandle<'_>,
) -> Option<RuntimeHandle<'s>> {
    let pending = get_hidden_value(stream.get_nanbox_f64(), hidden_readable_pending_key())
        .filter(|pending| is_array_like_value(*pending))?;
    if pending.to_bits() == values.get_nanbox_u64() {
        return None;
    }
    let pending = scope.root_nanbox_f64(pending);
    let len = rooted_array_len(values);
    let same = |i| rooted_array_at(&pending, i).to_bits() == rooted_array_at(values, i).to_bits();
    (rooted_array_len(&pending) == len && same(0) && same(len - 1)).then_some(pending)
}

/// Make the pending list a copy of the buffer.
fn sync_pending_readable_chunks(stream: &RuntimeHandle<'_>, values: &RuntimeHandle<'_>) {
    let scope = RuntimeHandleScope::new();
    let pending = rooted_array_copy(&scope, values, u32::MAX);
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_readable_pending_key(),
        pending.get_nanbox_f64(),
    );
}

/// Drop `count` chunks holding `taken` units from the front of the buffer and
/// of the pending list, in place; `rest` then replaces the head, which `taken`
/// includes only in part. Returns the units still buffered. The cost is that
/// of the chunks dropped, unless the two lists differ.
fn consume_front(
    stream: &RuntimeHandle<'_>,
    values: &RuntimeHandle<'_>,
    count: u32,
    rest: Option<&RuntimeHandle<'_>>,
    taken: usize,
) -> usize {
    let scope = RuntimeHandleScope::new();
    let drained = rest.is_none() && count == rooted_array_len(values);
    let pending = if drained {
        None
    } else {
        mirrored_pending(&scope, stream, values)
    };
    for list in std::iter::once(values).chain(pending.as_ref()) {
        for _ in 0..count {
            crate::array::js_array_shift_f64(
                raw_ptr_from_value(list.get_nanbox_f64()) as *mut crate::array::ArrayHeader
            );
        }
        if let Some(rest) = rest {
            rooted_array_set(list, 0, rest.get_nanbox_f64());
        }
    }

    let s = || stream.get_nanbox_f64();
    let len = rooted_array_len(values);
    let buffered = get_hidden_value(s(), hidden_buffered_key()).unwrap_or(0.0);
    let mut remaining = (buffered.max(0.0) as usize).saturating_sub(taken);
    if drained || readable_object_mode(s()) {
        remaining = len as usize;
    } else if pending.is_none() || remaining == 0 {
        // The count is only trusted while the two lists agree.
        remaining = (0..len)
            .map(|i| super::readable_chunk_len(s(), rooted_array_at(values, i)))
            .sum();
    }

    if remaining == 0 && !drained {
        clear_readable_buffer(s());
        clear_pending_readable_chunks(s());
        return 0;
    }
    set_hidden_value(s(), hidden_buffered_key(), remaining as f64);
    if drained {
        clear_pending_readable_chunks(s());
    } else if pending.is_none() {
        sync_pending_readable_chunks(stream, values);
    }
    remaining
}

/// Append at most `max` bytes of `chunk` to `out`; returns the chunk's length.
fn append_chunk_prefix(chunk: f64, max: usize, out: &mut Vec<u8>) -> usize {
    if let Ok(len) = crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(chunk, scope).map(|bytes| {
            out.extend_from_slice(&bytes[..bytes.len().min(max)]);
            bytes.len()
        })
    }) {
        return len;
    }
    let mut bytes = Vec::new();
    append_chunk_bytes(chunk, &mut bytes, 0);
    out.extend_from_slice(&bytes[..bytes.len().min(max)]);
    bytes.len()
}

/// `chunk` without its first `from` bytes: a view of a buffer, so that taking a
/// large chunk in small reads stays linear; a new buffer for anything else.
fn chunk_rest(chunk: &RuntimeHandle<'_>, from: usize) -> f64 {
    let raw = raw_ptr_from_value(chunk.get_nanbox_f64());
    if raw >= 0x10000
        && crate::buffer::is_registered_buffer(raw)
        && !crate::buffer::is_array_buffer(raw)
        && !crate::buffer::is_shared_array_buffer(raw)
    {
        let len = chunk_byte_len(chunk.get_nanbox_f64());
        let view = crate::buffer::store::new_view(
            crate::gc::GC_TYPE_BUFFER,
            raw,
            from as u32,
            (len - from) as u32,
            false,
        );
        return box_pointer(view as *const u8);
    }
    let mut bytes = Vec::new();
    append_chunk_bytes(chunk.get_nanbox_f64(), &mut bytes, 0);
    buffer_value_from_bytes(&bytes[from..])
}

fn read_stream_exact_bytes(stream: &RuntimeHandle<'_>, requested: usize) -> f64 {
    let s = &stream;
    let scope = RuntimeHandleScope::new();
    let values = buffered_chunks(&scope, stream);
    let len = rooted_array_len(&values);

    let mut consumed = Vec::new();
    let mut whole = 0;
    let mut split = None;
    let mut needed = requested;
    while needed > 0 && whole < len {
        let chunk_len = append_chunk_prefix(rooted_array_at(&values, whole), needed, &mut consumed);
        if chunk_len <= needed {
            needed -= chunk_len;
            whole += 1;
            continue;
        }
        split = Some(needed);
        needed = 0;
    }

    if consumed.is_empty() || needed > 0 {
        return f64::from_bits(TAG_NULL);
    }

    let rest = split.map(|from| {
        let head = scope.root_nanbox_f64(rooted_array_at(&values, whole));
        allocation_point();
        scope.root_nanbox_f64(chunk_rest(&head, from))
    });
    let remaining_len = consume_front(stream, &values, whole, rest.as_ref(), requested);
    mark_disturbed(s.get_nanbox_f64());
    if stream_hidden_ended(s.get_nanbox_f64()) && remaining_len == 0 {
        clear_pending_readable_chunks(s.get_nanbox_f64());
        queue_readable_event(s.get_nanbox_f64());
        schedule_readable_end(s.get_nanbox_f64());
    }
    buffer_value_from_bytes(&consumed)
}

/// The largest head that a partial `read(n)` copies the rest of.
const SPLIT_WHOLE: usize = 16 * 1024;

fn text_slice(text: &RuntimeHandle<'_>, from: usize, to: usize) -> f64 {
    let text = crate::value::js_get_string_pointer_unified(text.get_nanbox_f64());
    crate::string::js_string_slice_value(text as *const _, from as i32, to as i32)
}

/// Replace the long string at `at` by pieces that double in length, so that
/// taking it in small reads does not copy all of its rest each time.
fn split_long_text(stream: &RuntimeHandle<'_>, values: &RuntimeHandle<'_>, at: u32) {
    let scope = RuntimeHandleScope::new();
    let text = scope.root_nanbox_f64(rooted_array_at(values, at));
    let units = text_units(text.get_nanbox_f64());
    if units <= SPLIT_WHOLE {
        return;
    }
    let pieces = rooted_empty_array(&scope);
    for i in 0..at {
        rooted_array_push(&pieces, rooted_array_at(values, i));
    }
    let (mut from, mut size) = (0, SPLIT_WHOLE / 2);
    while from < units {
        let to = if units - from < 2 * size {
            units
        } else {
            from + size
        };
        rooted_array_push(&pieces, text_slice(&text, from, to));
        from = to;
        size *= 2;
    }
    for i in at + 1..rooted_array_len(values) {
        rooted_array_push(&pieces, rooted_array_at(values, i));
    }
    values.set_nanbox_f64(pieces.get_nanbox_f64());
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_chunks_key(),
        values.get_nanbox_f64(),
    );
    sync_pending_readable_chunks(stream, values);
}

/// `read(n)` with an encoding: `requested` units, which are buffered.
fn read_text(stream: &RuntimeHandle<'_>, requested: usize) -> f64 {
    let s = || stream.get_nanbox_f64();
    let scope = RuntimeHandleScope::new();
    let values = buffered_chunks(&scope, stream);
    let taken = rooted_empty_array(&scope);
    let mut rest = None;
    let (mut whole, mut needed) = (0, requested);
    while needed > 0 && whole < rooted_array_len(&values) {
        let head = JSValue::from_bits(rooted_array_at(&values, whole).to_bits());
        if !head.is_any_string() {
            // Buffered as bytes, which count otherwise.
            super::decode_readable_buffer(stream);
            let available = super::read_more::buffered(s()) as usize;
            if requested > available && !stream_hidden_ended(s()) {
                return f64::from_bits(TAG_NULL);
            }
            return read_text(stream, requested.min(available));
        }
        let units = text_units(rooted_array_at(&values, whole));
        if units > needed && units > SPLIT_WHOLE {
            split_long_text(stream, &values, whole);
            continue;
        }
        let chunk = scope.root_nanbox_f64(rooted_array_at(&values, whole));
        if units > needed {
            rooted_array_push(&taken, text_slice(&chunk, 0, needed));
            rest = Some(scope.root_nanbox_f64(text_slice(&chunk, needed, units)));
            break;
        }
        rooted_array_push(&taken, chunk.get_nanbox_f64());
        needed -= units;
        whole += 1;
    }
    if rooted_array_len(&taken) == 0 {
        return f64::from_bits(TAG_NULL);
    }
    let remaining = consume_front(stream, &values, whole, rest.as_ref(), requested);
    mark_disturbed(s());
    if stream_hidden_ended(s()) && remaining == 0 {
        clear_pending_readable_chunks(s());
        queue_readable_event(s());
        schedule_readable_end(s());
    }
    joined_text(&taken)
}

pub(super) use crate::buffer::bytes::buffer_from_slice as buffer_value_from_bytes;

pub(super) fn read_stream_object_mode_chunk(stream: f64) -> f64 {
    let Some(chunks) = readable_hidden_chunks(stream) else {
        return f64::from_bits(TAG_NULL);
    };
    if !is_array_like_value(chunks) {
        clear_readable_buffer(stream);
        return chunks;
    }
    let arr = raw_ptr_from_value(chunks) as *mut crate::array::ArrayHeader;
    if crate::array::js_array_length(arr) == 0 {
        clear_readable_buffer(stream);
        return f64::from_bits(TAG_NULL);
    }
    // The bookkeeping below allocates; hold the stream and the chunks.
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let values = scope.root_nanbox_f64(chunks);
    let chunk = scope.root_nanbox_f64(rooted_array_at(&values, 0));
    let s = &stream;
    let remaining = consume_front(&stream, &values, 1, None, 1);
    mark_disturbed(s.get_nanbox_f64());
    if stream_hidden_ended(s.get_nanbox_f64()) && remaining == 0 {
        clear_pending_readable_chunks(s.get_nanbox_f64());
        // Node never emits a final `readable` just to hand the consumer a
        // null at EOF: once `read()` returns the last buffered item from an
        // ended stream it transitions straight to `end` (endReadable). A
        // re-queued `readable` here makes a fixed-count consumer observe an
        // extra `read() === null` pair. (internal/streams/readable, v26)
        schedule_readable_end(s.get_nanbox_f64());
    }
    chunk.get_nanbox_f64()
}

#[cfg(test)]
#[path = "node_stream_rooted_gc_tests.rs"]
mod rooted_gc_tests;

/// The tag of `js_encoding_tag_from_value` for UTF-8.
pub(super) const UTF8_TAG: i32 = 0;

/// The tag of the second argument of `push()` and `unshift()`. Only a string
/// that goes into a byte stream is converted, so only there it has to be known.
pub(super) fn chunk_encoding_tag(stream: f64, chunk: f64, encoding: f64) -> i32 {
    if !JSValue::from_bits(encoding.to_bits()).is_any_string()
        || crate::value::js_is_truthy(encoding) == 0
    {
        return UTF8_TAG;
    }
    if JSValue::from_bits(chunk.to_bits()).is_any_string() && !readable_object_mode(stream) {
        crate::validators::validate_encoding(encoding);
    }
    crate::buffer::js_encoding_tag_from_value(encoding)
}

/// A string that goes into a byte stream is its bytes, unless the stream gives
/// strings of that same encoding.
pub(super) fn readable_string_as_bytes(
    stream: &RuntimeHandle<'_>,
    chunk: f64,
    encoding: i32,
) -> f64 {
    if !JSValue::from_bits(chunk.to_bits()).is_any_string()
        || readable_object_mode(stream.get_nanbox_f64())
        || readable_encoding_tag(stream.get_nanbox_f64()) == Some(encoding)
    {
        return chunk;
    }
    let text = crate::value::js_get_string_pointer_unified(chunk) as *const crate::StringHeader;
    box_pointer(crate::buffer::js_buffer_from_string(text, encoding) as *const u8)
}
