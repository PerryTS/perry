//! Fan-out from a piped readable to its destinations, split from
//! node_stream_readwrite.rs for the 2000-line file-size gate. Still a child
//! module, so `use super::*` reaches the parent's private items.
//!
//! Every function here walks the destination list while it calls code that
//! can collect: a destination's `write`, its `'unpipe'` and `'end'`
//! listeners. The list is copied once into a GC array held in a handle
//! (#11828, #11882), never into a Rust `Vec` the collector cannot rewrite, and
//! each destination is read from that array just before it is used.

use super::*;
use crate::array::ArrayHeader;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

/// Adds `dest`. The first pipe records whether it came before the 'data'
/// listeners, for `hand_out`.
pub(in crate::node_stream) fn add_pipe_destination(stream: f64, dest: f64) {
    if dest.to_bits() == TAG_UNDEFINED {
        return;
    }
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let dest = scope.root_nanbox_f64(dest);
    let pipes =
        || raw_ptr_from_value(pipe_destinations(stream.get_nanbox_f64())) as *mut ArrayHeader;
    if crate::array::js_array_length(pipes()) == 0 {
        let data = literal_string_value(b"data");
        let first = stream_listener_count_for_event(stream.get_nanbox_f64(), data) == 0;
        let first = f64::from_bits(if first { TAG_TRUE } else { TAG_FALSE });
        set_hidden_value(stream.get_nanbox_f64(), Slot::PipesBeforeData, first);
    }
    let pipes = crate::array::js_array_push_f64(pipes(), dest.get_nanbox_f64());
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_stream_pipes_key(),
        box_pointer(pipes as *const u8),
    );
}

/// A copy of `stream`'s destination list, rooted in `scope`. Walking a copy
/// keeps an unpipe from inside a callback from skipping a destination.
fn pipe_destinations_snapshot<'s>(
    scope: &'s RuntimeHandleScope,
    stream: &RuntimeHandle<'_>,
) -> RuntimeHandle<'s> {
    let live =
        || raw_ptr_from_value(pipe_destinations(stream.get_nanbox_f64())) as *const ArrayHeader;
    let dests = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    for i in 0..crate::array::js_array_length(live()) {
        let dest = crate::array::js_array_get_f64(live(), i);
        // `js_array_push_f64` roots its receiver and the value before it can grow.
        dests.set_raw_mut_ptr(
            dests.with_mut_ptr(|arr: *mut ArrayHeader| crate::array::js_array_push_f64(arr, dest)),
        );
    }
    dests
}

fn snapshot_len(dests: &RuntimeHandle<'_>) -> u32 {
    dests.with_const_ptr(|arr: *const ArrayHeader| crate::array::js_array_length(arr))
}

fn snapshot_at(dests: &RuntimeHandle<'_>, i: u32) -> f64 {
    dests.with_const_ptr(|arr: *const ArrayHeader| crate::array::js_array_get_f64(arr, i))
}

pub(in crate::node_stream) fn unpipe_all_destinations(stream: f64) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let dests = pipe_destinations_snapshot(&scope, &stream);
    let empty = box_pointer(crate::array::js_array_alloc(0) as *const u8);
    set_hidden_value(stream.get_nanbox_f64(), hidden_stream_pipes_key(), empty);
    let empty = box_pointer(crate::array::js_array_alloc(0) as *const u8);
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_stream_pipe_no_end_key(),
        empty,
    );
    pause_readable_stream_after_unpipe(stream.get_nanbox_f64());
    for i in 0..snapshot_len(&dests) {
        let dest_scope = RuntimeHandleScope::new();
        let dest = dest_scope.root_nanbox_f64(snapshot_at(&dests, i));
        forget_drain_of(&stream, &dest);
        let _ = emit_stream_event(
            dest.get_nanbox_f64(),
            literal_string_value(b"unpipe"),
            &[stream.get_nanbox_f64()],
        );
    }
}

pub(in crate::node_stream) fn write_chunk_to_pipe_destinations(stream: f64, chunk: f64) {
    // Each write runs the destination's own code, which can collect (#11828).
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(chunk);
    let live = raw_ptr_from_value(pipe_destinations(stream.get_nanbox_f64())) as *const ArrayHeader;
    match crate::array::js_array_length(live) {
        0 => {}
        // The usual pipe: nothing is left to walk after its write.
        1 => write_chunk_to(&stream, &chunk, crate::array::js_array_get_f64(live, 0)),
        _ => {
            let dests = pipe_destinations_snapshot(&scope, &stream);
            for i in 0..snapshot_len(&dests) {
                write_chunk_to(&stream, &chunk, snapshot_at(&dests, i));
            }
        }
    }
}

fn write_chunk_to(stream: &RuntimeHandle<'_>, chunk: &RuntimeHandle<'_>, dest: f64) {
    let scope = RuntimeHandleScope::new();
    let dest = scope.root_nanbox_f64(dest);
    if is_small_native_handle_destination(dest.get_nanbox_f64()) {
        let ret = call_small_native_pipe_method(
            dest.get_nanbox_f64(),
            crate::runtime_state_key!(b"write"),
            &[chunk.get_nanbox_f64()],
        );
        if ret.to_bits() == TAG_FALSE {
            pause_until_drained(stream, &dest);
        }
        return;
    }
    if !is_classic_stream_instance_value(dest.get_nanbox_f64()) {
        let ret = unsafe {
            crate::runtime_state_key!(b"write").call_value(
                dest.get_nanbox_f64(),
                [chunk.get_nanbox_f64()].as_ptr(),
                1,
            )
        };
        if ret.to_bits() == TAG_FALSE {
            pause_until_drained(stream, &dest);
        }
        return;
    }
    let write = crate::object::js_object_get_own_field_or_undef(
        dest.get_nanbox_f64(),
        b"write".as_ptr(),
        5,
    );
    let ret = if is_callable_value(write) {
        unsafe {
            crate::closure::native_call_value_this(
                write,
                crate::closure::JsThis::from_f64(dest.get_nanbox_f64()),
                [chunk.get_nanbox_f64()].as_ptr(),
                1,
            )
        }
    } else {
        // node's `ondata`: a chunk that the destination refuses destroys it.
        // A source of bytes emits none.
        let checked = readable_object_mode(stream.get_nanbox_f64())
            && !has_truthy_hidden(dest.get_nanbox_f64(), hidden_writable_object_mode_key());
        if checked && let Err(error) = byte_chunk(chunk.get_nanbox_f64()) {
            destroy_stream(dest.get_nanbox_f64(), error);
            return;
        }
        write_writable_chunk(
            dest.get_nanbox_f64(),
            chunk.get_nanbox_f64(),
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(TAG_UNDEFINED),
        )
    };
    if ret.to_bits() == TAG_FALSE {
        pause_until_drained(stream, &dest);
    }
}

pub(in crate::node_stream) fn end_pipe_destinations(stream: f64) {
    // Ending a destination emits its `'end'`/`'finish'` listeners, which can
    // collect.
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let dests = pipe_destinations_snapshot(&scope, &stream);
    for i in 0..snapshot_len(&dests) {
        let dest = snapshot_at(&dests, i);
        if is_small_native_handle_destination(dest) {
            let _ = call_small_native_pipe_method(dest, crate::runtime_state_key!(b"end"), &[]);
            continue;
        }
        let dest_scope = RuntimeHandleScope::new();
        let dest = dest_scope.root_nanbox_f64(dest);
        if writable_destroyed(dest.get_nanbox_f64())
            || has_truthy_hidden(dest.get_nanbox_f64(), hidden_finish_emitted_key())
        {
            continue;
        }
        if pipe_no_end_destination_contains(stream.get_nanbox_f64(), dest.get_nanbox_f64()) {
            unpipe_destination(stream.get_nanbox_f64(), dest.get_nanbox_f64());
            continue;
        }
        // A getter of the program can answer each read differently.
        let end = crate::runtime_state_key!(b"end").read_value(dest.get_nanbox_f64());
        let end = dest_scope.root_nanbox_f64(end);
        if is_classic_stream_instance_value(dest.get_nanbox_f64())
            && tables::is_builtin_end(end.get_nanbox_f64())
        {
            request_pipe_destination_finish(dest.get_nanbox_f64());
        } else {
            // The end of the source is asked for more than once, and only a
            // builtin `end()` can take that.
            add_pipe_no_end_destination(stream.get_nanbox_f64(), dest.get_nanbox_f64());
            unsafe {
                crate::closure::native_call_value_this(
                    end.get_nanbox_f64(),
                    crate::closure::JsThis::from_f64(dest.get_nanbox_f64()),
                    std::ptr::null(),
                    0,
                );
            }
        }
    }
}
