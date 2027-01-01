//! G2 (STREAM-PAYLOAD-DESIGN): node's writable machinery for every classic
//! stream — `writeOrBuffer`, `doWrite`, `onwrite`, `afterWrite`,
//! `clearBuffer` (`lib/internal/streams/writable.js`) and Transform's
//! `_write`/`_read` (`kCallback`, `lib/internal/streams/transform.js`).
//!
//! * Writes are serialized: while a write is in flight (`writing`), or the
//!   stream is corked, a write joins the buffered-write array; `onwrite`
//!   starts the next one (`clearBuffer`).
//! * A write that completes synchronously defers its callback (and `drain`)
//!   to a tick, as node does; one that completes later runs them at once.
//! * A Transform holds its write callback while the readable side is at or
//!   above its highWaterMark (`kCallback`); the readable side draining
//!   (`readable_maybe_read_more`, node's `_read`) releases it.
//!
//! Every way of writing reaches this one path: `write()`, `end(chunk)`,
//! `Readable.pipe` (`write_chunk_to_pipe_destinations`), `pipeline`, the web
//! adapters, and a native-payload stream's codec (`native_hooks`).

use super::*;

pub(super) const WRITABLE_WRITING_KEY: Slot = Slot::WritableWriting;
pub(super) const WRITABLE_SYNC_KEY: Slot = Slot::WritableSync;
pub(super) const WRITABLE_BUFFER_PROCESSING_KEY: Slot = Slot::WritableBufferProcessing;
/// A Transform's held write completion (node's `kCallback`): a closure that
/// finishes the write when the readable side has room again.
/// The callback belongs to the receiver of the stream operation, including
/// a borrowed Transform method. A program can replace it or its descriptor.
pub(super) fn set_transform_callback(stream: f64, value: f64) {
    use crate::object::runtime_layouts::{NP_SYMBOL_TRANSFORM_CALLBACK, runtime_symbol_value};
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let value = scope.root_nanbox_f64(value);
    let key = runtime_symbol_value(&NP_SYMBOL_TRANSFORM_CALLBACK);
    unsafe {
        crate::symbol::set_symbol_property_with_strictness(
            stream.get_nanbox_f64(),
            key,
            value.get_nanbox_f64(),
            1,
        );
    }
}

pub(super) fn take_transform_callback(stream: f64) {
    use crate::object::runtime_layouts::{NP_SYMBOL_TRANSFORM_CALLBACK, runtime_symbol_value};
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let key = runtime_symbol_value(&NP_SYMBOL_TRANSFORM_CALLBACK);
    let read =
        || unsafe { crate::object::js_object_get_property_key(stream.get_nanbox_f64(), key) };
    if crate::value::js_is_truthy(read()) != 0 {
        let callback = scope.root_nanbox_f64(read());
        set_transform_callback(stream.get_nanbox_f64(), f64::from_bits(TAG_NULL));
        unsafe {
            crate::closure::js_native_call_value(
                callback.get_nanbox_f64(),
                crate::closure::plain_call_receiver(),
                std::ptr::null(),
                0,
            );
        }
    }
}

#[inline]
fn flag(stream: f64, key: Slot) -> bool {
    has_truthy_hidden(stream, key)
}

#[inline]
fn set_flag(stream: f64, key: Slot, on: bool) {
    set_internal_value(
        stream,
        key,
        f64::from_bits(if on { TAG_TRUE } else { TAG_FALSE }),
    );
}

/// node's `state.writing`: a write is in flight.
pub(super) fn writable_writing(stream: f64) -> bool {
    flag(stream, WRITABLE_WRITING_KEY)
}

/// node's `state.sync`: the current `_write` or `_final` has not returned yet.
pub(super) fn writable_sync(stream: f64) -> bool {
    flag(stream, WRITABLE_SYNC_KEY)
}

pub(super) fn set_writable_sync(stream: f64, on: bool) {
    set_flag(stream, WRITABLE_SYNC_KEY, on);
}

/// `writable.write(chunk, encoding, cb)` as the program calls it: node's
/// `_write` checks its arguments before the state of the stream.
pub(super) fn write_program_chunk(stream: f64, chunk: f64, enc: f64, cb: f64) -> f64 {
    // What a loop writes, and nothing here allocates. Object mode refuses only
    // `null`. A KeyObject is no string, and never a view.
    let value = JSValue::from_bits(chunk.to_bits());
    let valid = if has_truthy_hidden(stream, hidden_writable_object_mode_key()) {
        !value.is_null()
    } else if enc.to_bits() != TAG_UNDEFINED && !is_callable_value(enc) {
        false
    } else {
        value.is_any_string()
            || crate::object::js_util_types_is_array_buffer_view(chunk).to_bits() == TAG_TRUE
    };
    if valid {
        return write_checked_chunk(stream, chunk, enc, cb);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let [stream, chunk, enc, cb] = [stream, chunk, enc, cb].map(|v| scope.root_nanbox_f64(v));
    check_write_arguments(chunk.get_nanbox_f64(), enc.get_nanbox_f64());
    write_writable_chunk(
        stream.get_nanbox_f64(),
        chunk.get_nanbox_f64(),
        enc.get_nanbox_f64(),
        cb.get_nanbox_f64(),
    )
}

/// Throws what node's `_write` throws, out of object mode, for a chunk or an
/// encoding it refuses.
/// `null` has an error of its own ([`write_writable_chunk`]).
fn check_write_arguments(chunk: f64, enc: f64) {
    let value = JSValue::from_bits(chunk.to_bits());
    if value.is_null() {
        return;
    }
    crate::validators::validate_write_encoding(chunk, enc);
    if value.is_any_string()
        || crate::object::js_util_types_is_array_buffer_view(chunk).to_bits() == TAG_TRUE
    {
        return;
    }
    crate::fs::validate::throw_type_error_with_code(
        &invalid_chunk_message(chunk),
        "ERR_INVALID_ARG_TYPE",
    )
}

fn invalid_chunk_message(chunk: f64) -> String {
    format!(
        "The \"chunk\" argument must be of type string or an instance of Buffer, \
         TypedArray, or DataView. Received {}",
        crate::fs::validate::describe_received(chunk)
    )
}

/// Whether every stream takes `chunk` as it is: a string or a Buffer.
#[inline]
pub(super) fn is_plain_chunk(chunk: f64) -> bool {
    if JSValue::from_bits(chunk.to_bits()).is_any_string() {
        return true;
    }
    let addr = crate::value::addr_class::object_ref_addr(chunk);
    addr != 0 && crate::buffer::buffer_brand(addr) == Some(crate::buffer::BufferBrand::NodeBuffer)
}

/// A chunk of a stream that is not in object mode, as node has it: a string, or
/// a Buffer over the bytes of any view. The error for every other value.
pub(super) fn byte_chunk(chunk: f64) -> Result<f64, f64> {
    if is_plain_chunk(chunk) {
        return Ok(chunk);
    }
    match crate::object::view_brand::view_brand(chunk) {
        Some(brand) if brand.has_storage() => {
            Ok(crate::buffer::view_as_buffer(chunk).unwrap_or(chunk))
        }
        _ => Err(catch_pipeline_throw(|| {
            crate::fs::validate::throw_type_error_with_code(
                &invalid_chunk_message(chunk),
                "ERR_INVALID_ARG_TYPE",
            )
        })
        .unwrap_or_else(|error| error)),
    }
}

/// What the mode of the stream makes of a pushed chunk. One that a byte stream
/// refuses destroys it: `None`. `undefined` is no data there, not the end.
pub(super) fn checked_push_chunk(stream: &crate::gc::RuntimeHandle<'_>, chunk: f64) -> Option<f64> {
    if is_plain_chunk(chunk) || readable_object_mode(stream.get_nanbox_f64()) {
        return Some(chunk);
    }
    if chunk.to_bits() == TAG_UNDEFINED {
        return Some(string_value(b""));
    }
    match byte_chunk(chunk) {
        Ok(chunk) => Some(chunk),
        Err(error) => {
            read_more::mark_read_gave_up(stream.get_nanbox_f64());
            error_or_destroy(stream.get_nanbox_f64(), error, false);
            None
        }
    }
}

/// One write, from the program or from a pipe.
pub(super) fn write_writable_chunk(stream: f64, chunk: f64, enc: f64, cb: f64) -> f64 {
    if JSValue::from_bits(chunk.to_bits()).is_null() {
        throw_writable_null_chunk();
    }
    if !has_truthy_hidden(stream, hidden_writable_object_mode_key()) {
        crate::validators::refuse_key_chunk(chunk);
    }
    write_checked_chunk(stream, chunk, enc, cb)
}

fn write_checked_chunk(stream: f64, chunk: f64, enc: f64, cb: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    if enc.to_bits() == TAG_UNDEFINED
        && cb.to_bits() == TAG_UNDEFINED
        && let Some(room) = steps::write(&s, &scope.root_nanbox_f64(chunk))
    {
        return room;
    }
    let ending = [
        Slot::WritableEnded,
        hidden_transform_end_pending_key(),
        hidden_transform_finishing_key(),
    ];
    if any_truthy(stream, ending) {
        reject_write_after_end(stream, if is_callable_value(enc) { enc } else { cb });
        return f64::from_bits(TAG_FALSE);
    }
    let (chunk, enc, callback) = normalize_write_args(stream, chunk, enc, cb);
    let chunk = scope.root_nanbox_f64(chunk);
    let enc = scope.root_nanbox_f64(enc);
    let callback = scope.root_nanbox_f64(callback);
    if writable_destroyed(s.get_nanbox_f64()) {
        // node's `_write`: a write after `destroy()` reaches no `_write`; its
        // callback gets `ERR_STREAM_DESTROYED` on the next tick, and the
        // stream (already destroyed) emits nothing more. Without a callback
        // nothing can observe the error, so none is built.
        if is_callable_value(callback.get_nanbox_f64()) {
            queue_destroyed_error_callback(callback.get_nanbox_f64(), "write");
        }
        return f64::from_bits(TAG_FALSE);
    }
    let len = writable_chunk_len(s.get_nanbox_f64(), chunk.get_nanbox_f64());
    add_writable_length(s.get_nanbox_f64(), len);
    write_or_buffer(
        s.get_nanbox_f64(),
        chunk.get_nanbox_f64(),
        enc.get_nanbox_f64(),
        len,
        callback.get_nanbox_f64(),
    );
    write_answer(s.get_nanbox_f64())
}

/// node computes the return after `_write`: a write that completed
/// synchronously has already given its length back, and one that failed
/// synchronously left the stream errored or destroyed.
pub(super) fn write_answer(stream: f64) -> f64 {
    let ret = writable_backpressure_return(stream);
    let [destroyed, emitted, given] = read_slots(
        stream,
        [Slot::Destroyed, hidden_error_key(), Slot::DestroyError],
    );
    if crate::value::js_is_truthy(destroyed) != 0
        || [emitted, given]
            .iter()
            .any(|err| err.to_bits() != TAG_UNDEFINED)
    {
        return f64::from_bits(TAG_FALSE);
    }
    ret
}

/// Whether one of the flags is set, for one look at the stream's record.
fn any_truthy<const N: usize>(stream: f64, flags: [Slot; N]) -> bool {
    read_slots(stream, flags)
        .iter()
        .any(|flag| crate::value::js_is_truthy(*flag) != 0)
}

/// node's `_write` on an ended stream: `process.nextTick(cb, err)`, then
/// `errorOrDestroy(stream, err, true)`.
fn reject_write_after_end(stream: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let callback = scope.root_nanbox_f64(callback);
    let err = scope.root_nanbox_f64(writable_write_after_end_error());
    if is_callable_value(callback.get_nanbox_f64()) {
        // The queue the destroy events use, so the callback comes first from
        // synchronous code and from a promise reaction alike.
        queue_refused_callback(callback.get_nanbox_f64(), err.get_nanbox_f64());
    }
    if ended_unread(s.get_nanbox_f64()) {
        if writable_errored_value(s.get_nanbox_f64()).is_none() {
            report_error(&s, &err, true);
        }
        return;
    }
    error_or_destroy(s.get_nanbox_f64(), err.get_nanbox_f64(), true);
}

/// node's `errorOrDestroy`: a stream without `autoDestroy` only reports `err`,
/// at once or (`sync`) on a tick.
pub(super) fn error_or_destroy(stream: f64, err: f64, sync: bool) {
    if writable_destroyed(stream) {
        return;
    }
    if stream_auto_destroy_enabled(stream) {
        destroy_stream(stream, err);
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let err = scope.root_nanbox_f64(err);
    report_error(&stream, &err, sync);
}

fn report_error(
    stream: &crate::gc::RuntimeHandle<'_>,
    err: &crate::gc::RuntimeHandle<'_>,
    sync: bool,
) {
    super::state_record::note_destroy_error(stream.get_nanbox_f64(), err.get_nanbox_f64());
    if sync {
        crate::builtins::js_queue_microtask(write_error_closure(
            crate::fn_info!(ns_emit_error_tick, 0),
            stream.get_nanbox_f64(),
            err.get_nanbox_f64(),
        ));
    } else {
        emit_error_once(stream.get_nanbox_f64(), err.get_nanbox_f64());
    }
}

/// A Duplex or Transform that ended while nobody reads it. Perry closes it at
/// `end()`; in node its readable side has not ended, so it is not destroyed
/// and an error still reaches `'error'`.
pub(super) fn ended_unread(stream: f64) -> bool {
    js_node_stream_has_readable_side(stream)
        // Such a stream was closed for good before it got its unread state.
        && !super::state_record::readable_side_renewed(stream)
        && has_truthy_hidden(stream, hidden_finish_emitted_key())
        && readable_flowing_value(stream).to_bits() == TAG_NULL
        && stream_listener_count_for_event(stream, literal_string_value(b"readable")) == 0
}

/// node's `process.nextTick(errorBuffer, state)` of `Writable.destroy`: the
/// writes that never started and a pending `end()` learn of the error.
pub(super) fn queue_error_buffer(stream: f64) {
    if buffered_record_count(stream) == 0 && pending_writable_finish_callback(stream).is_none() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let closure = js_closure_alloc(crate::fn_info!(ns_error_buffer_tick, 0), 1);
    js_closure_set_capture_f64(closure, 0, stream.get_nanbox_f64());
    crate::builtins::js_queue_microtask(closure as i64);
}

extern "C" fn ns_error_buffer_tick(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if !closure.is_null() {
        error_buffer(js_closure_get_capture_f64(closure, 0));
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `errorBuffer`. A write in flight comes first: its completion runs
/// this again ([`after_write`]).
fn error_buffer(stream: f64) {
    if writable_writing(stream) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let fail = |callback: f64, method: &str| {
        let callback = scope.root_nanbox_f64(callback);
        let err = writable_errored_value(s.get_nanbox_f64())
            .unwrap_or_else(|| writable_destroyed_error(method));
        call_write_callback(callback.get_nanbox_f64(), err);
    };
    if buffered_record_count(s.get_nanbox_f64()) > 0 {
        let records = scope.root_nanbox_f64(
            buffered_writable_writes(s.get_nanbox_f64()).expect("counted records"),
        );
        let at = |i: u32| {
            let records = raw_ptr_from_value(records.get_nanbox_f64());
            crate::array::js_array_get_f64(records as *const crate::array::ArrayHeader, i)
        };
        let count = buffered_record_count(s.get_nanbox_f64());
        // Allocated first: the stream may move.
        let empty = box_pointer(crate::array::js_array_alloc(0) as *const u8);
        set_hidden_value(s.get_nanbox_f64(), hidden_writable_buffered_key(), empty);
        for record in 0..count {
            subtract_writable_length(s.get_nanbox_f64(), at(record * 4 + 2));
            let callback = at(record * 4 + 3);
            if is_callable_value(callback) {
                fail(callback, "write");
            }
        }
    }
    if let Some(callback) = take_pending_writable_finish_callback(s.get_nanbox_f64()) {
        fail(callback, "end");
    }
}

/// `process.nextTick(callback, new ERR_STREAM_DESTROYED(method))`.
pub(super) fn queue_destroyed_error_callback(callback: f64, method: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let err = scope.root_nanbox_f64(writable_destroyed_error(method));
    queue_refused_callback(callback.get_nanbox_f64(), err.get_nanbox_f64());
}

/// `process.nextTick(callback, undefined)`, for any function.
pub(crate) fn queue_write_callback(callback: f64) {
    queue_write_error_callback(callback, f64::from_bits(TAG_UNDEFINED));
}

/// node's `new ERR_STREAM_DESTROYED(method)`.
pub(crate) fn writable_destroyed_error(method: &str) -> f64 {
    let msg = format!("Cannot call {method} after a stream was destroyed");
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_STREAM_DESTROYED");
    let err = crate::error::js_error_new_with_message(s);
    crate::value::js_nanbox_pointer(err as i64)
}

/// `process.nextTick(cb, err)` for a call that is refused, in the queue that
/// the other events of a destroyed stream use.
pub(crate) fn queue_refused_callback(callback: f64, err: f64) {
    let info = crate::fn_info!(ns_write_error_tick, 0);
    crate::builtins::js_queue_microtask(write_error_closure(info, callback, err));
}

/// `process.nextTick(cb, err)` for a write that never started.
pub(crate) fn queue_write_error_callback(callback: f64, err: f64) {
    let info = crate::fn_info!(ns_write_error_tick, 0);
    crate::builtins::js_queue_next_tick(write_error_closure(info, callback, err));
}

/// A queued closure over `target` (a callback or a stream) and an error.
fn write_error_closure(info: *const crate::closure::JsFunctionInfo, target: f64, err: f64) -> i64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let err = scope.root_nanbox_f64(err);
    let closure = js_closure_alloc(info, 2);
    js_closure_set_capture_f64(closure, 0, target.get_nanbox_f64());
    js_closure_set_capture_f64(closure, 1, err.get_nanbox_f64());
    closure as i64
}

/// node's `emitErrorNT` for a stream that is not destroyed by the error.
extern "C" fn ns_emit_error_tick(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    emit_error_once(
        js_closure_get_capture_f64(closure, 0),
        js_closure_get_capture_f64(closure, 1),
    );
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `emitErrorNT`: a stream emits one `'error'`.
fn emit_error_once(stream: f64, err: f64) {
    if get_hidden_value(stream, hidden_error_key()).is_some() {
        return;
    }
    set_hidden_value(stream, hidden_error_key(), err);
    let _ = emit_stream_event(stream, literal_string_value(b"error"), &[err]);
}

extern "C" fn ns_write_error_tick(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let callback = js_closure_get_capture_f64(closure, 0);
    let err = js_closure_get_capture_f64(closure, 1);
    call_write_callback(callback, err);
    f64::from_bits(TAG_UNDEFINED)
}

/// A runtime-built write record (a native stream's `.flush(kind)`): length
/// accounting plus `writeOrBuffer`, without the argument normalization.
pub(super) fn write_record(stream: f64, chunk: f64, enc: f64, len: f64, callback: f64) {
    add_writable_length(stream, len);
    write_or_buffer(stream, chunk, enc, len, callback);
}

/// node's `writeOrBuffer` after the length accounting: buffer while a write is
/// in flight, the stream is corked or a write failed, otherwise write now.
fn write_or_buffer(stream: f64, chunk: f64, enc: f64, len: f64, callback: f64) {
    #[cfg(test)]
    if super::native_hooks::stream_sabotage("pipe_bypass_writing")
        && let Some(hooks) = super::native_hooks::native_write_target(stream)
    {
        super::native_hooks::begin_write(stream, hooks, chunk, enc, len, callback);
        return;
    }
    let waits = [
        WRITABLE_WRITING_KEY,
        Slot::ConstructPending,
        Slot::DestroyError,
    ];
    if any_truthy(stream, waits) || writable_corked_count(stream) > 0.0 {
        buffer_writable_write(stream, chunk, enc, len, callback);
        return;
    }
    do_write(stream, chunk, enc, len, callback);
}

/// node's `doWrite`: one write in flight, its completion is [`complete_writable_write`].
fn do_write(stream: f64, chunk: f64, enc: f64, len: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(chunk);
    let enc = scope.root_nanbox_f64(enc);
    let callback = scope.root_nanbox_f64(callback);
    set_flag(s.get_nanbox_f64(), WRITABLE_WRITING_KEY, true);
    set_flag(s.get_nanbox_f64(), WRITABLE_SYNC_KEY, true);
    if let Some(hooks) = super::native_hooks::native_write_target(s.get_nanbox_f64()) {
        super::native_hooks::begin_write(
            s.get_nanbox_f64(),
            hooks,
            chunk.get_nanbox_f64(),
            enc.get_nanbox_f64(),
            len,
            callback.get_nanbox_f64(),
        );
    } else if is_transform_stream(s.get_nanbox_f64()) {
        invoke_transform_write(
            s.get_nanbox_f64(),
            chunk.get_nanbox_f64(),
            enc.get_nanbox_f64(),
            len,
            callback.get_nanbox_f64(),
        );
    } else {
        invoke_writable_write(
            s.get_nanbox_f64(),
            chunk.get_nanbox_f64(),
            enc.get_nanbox_f64(),
            len,
            callback.get_nanbox_f64(),
        );
        emit_writable_chunk(s.get_nanbox_f64(), chunk.get_nanbox_f64());
    }
    set_flag(s.get_nanbox_f64(), WRITABLE_SYNC_KEY, false);
}

/// node's `doWrite` for the records of a `writev`: one write in flight, whose
/// completion calls the callback of every record.
fn do_writev(stream: f64, records: f64, len: u32) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let records = scope.root_nanbox_f64(records);
    let at = |i: u32| {
        let records = raw_ptr_from_value(records.get_nanbox_f64());
        crate::array::js_array_get_f64(records as *const crate::array::ArrayHeader, i)
    };
    set_flag(s.get_nanbox_f64(), WRITABLE_WRITING_KEY, true);
    set_flag(s.get_nanbox_f64(), WRITABLE_SYNC_KEY, true);
    let chunks = scope.root_nanbox_f64(build_writev_chunks(records.get_nanbox_f64(), len));
    let mut total = 0.0;
    let mut callback = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    for i in (0..len).step_by(4) {
        total += at(i + 2);
        if is_callable_value(at(i + 3)) && !is_callable_value(callback.get_nanbox_f64()) {
            let all =
                js_closure_alloc(crate::fn_info!(ns_writev_callbacks, 1; with_declared(1)), 1);
            js_closure_set_capture_f64(all, 0, records.get_nanbox_f64());
            callback = scope.root_nanbox_f64(box_pointer(all as *const u8));
        }
    }
    invoke_writable_writev(
        s.get_nanbox_f64(),
        chunks.get_nanbox_f64(),
        total,
        callback.get_nanbox_f64(),
    );
    for i in (0..len).step_by(4) {
        emit_writable_chunk(s.get_nanbox_f64(), at(i));
    }
    set_flag(s.get_nanbox_f64(), WRITABLE_SYNC_KEY, false);
}

/// The one callback of a `writev`: that of each of its records, with its error.
extern "C" fn ns_writev_callbacks(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let records = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let err = scope.root_nanbox_f64(err);
    let raw = || raw_ptr_from_value(records.get_nanbox_f64()) as *const crate::array::ArrayHeader;
    for i in (0..crate::array::js_array_length(raw())).step_by(4) {
        let callback = crate::array::js_array_get_f64(raw(), i + 3);
        if is_callable_value(callback) {
            call_write_callback(callback, err.get_nanbox_f64());
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `onwrite`: the write in flight completed (`err` undefined / null on
/// success).
pub(super) fn complete_writable_write(stream: f64, len: f64, callback: f64, err: f64) {
    if callback.to_bits() == TAG_UNDEFINED && steps::complete(stream, len, err) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    // No write is in flight: its callback was called before.
    if !flag(stream, WRITABLE_WRITING_KEY) {
        let err = super::multiple_callback_error();
        error_or_destroy(s.get_nanbox_f64(), err, false);
        return;
    }
    let callback = scope.root_nanbox_f64(callback);
    let err = scope.root_nanbox_f64(err);
    let sync = writable_sync(s.get_nanbox_f64());
    set_flag(s.get_nanbox_f64(), WRITABLE_WRITING_KEY, false);
    subtract_writable_length(s.get_nanbox_f64(), len);
    set_hidden_value(s.get_nanbox_f64(), StateData::WritableWriteLen, 0.0);
    set_hidden_value(
        s.get_nanbox_f64(),
        Slot::WritableWriteCallback,
        f64::from_bits(TAG_UNDEFINED),
    );
    let e = err.get_nanbox_f64();
    if e.to_bits() != TAG_UNDEFINED && e.to_bits() != TAG_NULL {
        super::state_record::note_destroy_error(s.get_nanbox_f64(), e);
        if sync {
            let closure = js_closure_alloc(crate::fn_info!(ns_write_failed_tick, 0), 3);
            js_closure_set_capture_f64(closure, 0, s.get_nanbox_f64());
            js_closure_set_capture_f64(closure, 1, err.get_nanbox_f64());
            js_closure_set_capture_f64(closure, 2, callback.get_nanbox_f64());
            crate::builtins::js_queue_microtask(closure as i64);
        } else {
            write_failed(&s, &err, &callback);
        }
        return;
    }
    if buffered_record_count(s.get_nanbox_f64()) > 0 {
        clear_buffer(s.get_nanbox_f64());
    }
    if sync {
        // node's `afterWriteTickInfo`: one job for a run of writes without a
        // callback, or a flow that never yields queues one for each.
        let plain = !is_callable_value(callback.get_nanbox_f64());
        let st = s.get_nanbox_f64();
        if plain
            && !(writable_need_drain_raw(st) && writable_length(st) == 0.0)
            && !has_truthy_hidden(st, hidden_writable_object_mode_key())
        {
            finish_if_drained(st);
            return;
        }
        if plain && has_truthy_hidden(s.get_nanbox_f64(), Slot::AfterWriteQueued) {
            return;
        }
        set_flag(s.get_nanbox_f64(), Slot::AfterWriteQueued, plain);
        let closure = js_closure_alloc(crate::fn_info!(ns_after_write_tick, 0), 2);
        js_closure_set_capture_f64(closure, 0, s.get_nanbox_f64());
        js_closure_set_capture_f64(closure, 1, callback.get_nanbox_f64());
        crate::builtins::js_queue_microtask(closure as i64);
    } else {
        after_write(s.get_nanbox_f64(), callback.get_nanbox_f64());
    }
}

/// node's `onwriteError`.
fn write_failed(
    stream: &crate::gc::RuntimeHandle<'_>,
    err: &crate::gc::RuntimeHandle<'_>,
    callback: &crate::gc::RuntimeHandle<'_>,
) {
    if is_callable_value(callback.get_nanbox_f64()) {
        call_write_callback(callback.get_nanbox_f64(), err.get_nanbox_f64());
    }
    error_buffer(stream.get_nanbox_f64());
    error_or_destroy(stream.get_nanbox_f64(), err.get_nanbox_f64(), false);
}

extern "C" fn ns_write_failed_tick(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [stream, err, callback] =
        [0, 1, 2].map(|slot| scope.root_nanbox_f64(js_closure_get_capture_f64(closure, slot)));
    write_failed(&stream, &err, &callback);
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_after_write_tick(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = js_closure_get_capture_f64(closure, 0);
    let callback = js_closure_get_capture_f64(closure, 1);
    if !is_callable_value(callback) {
        set_flag(stream, Slot::AfterWriteQueued, false);
    }
    after_write(stream, callback);
    f64::from_bits(TAG_UNDEFINED)
}

fn call_write_callback(callback: f64, arg: f64) {
    let args = [arg];
    unsafe {
        let _ = crate::closure::js_native_call_value(
            callback,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        );
    }
}

/// node's `afterWrite`: `drain` (when the buffer emptied below the mark),
/// then the write's callback, then `finishMaybe`.
fn after_write(stream: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let callback = scope.root_nanbox_f64(callback);
    if writable_length(s.get_nanbox_f64()) == 0.0 {
        let should_emit_drain = writable_need_drain_raw(s.get_nanbox_f64())
            && !writable_side_ended(s.get_nanbox_f64())
            && !has_truthy_hidden(s.get_nanbox_f64(), hidden_transform_end_pending_key())
            && !has_truthy_hidden(s.get_nanbox_f64(), hidden_stream_pipe_end_pending_key())
            && !has_truthy_hidden(s.get_nanbox_f64(), hidden_transform_finishing_key())
            && !has_truthy_hidden(s.get_nanbox_f64(), Slot::Destroyed);
        set_writable_need_drain(s.get_nanbox_f64(), false);
        if should_emit_drain {
            let _ = emit_stream_event(s.get_nanbox_f64(), literal_string_value(b"drain"), &[]);
        }
    }
    if is_callable_value(callback.get_nanbox_f64()) {
        call_write_callback(callback.get_nanbox_f64(), f64::from_bits(TAG_NULL));
    }
    if writable_destroyed(s.get_nanbox_f64()) {
        error_buffer(s.get_nanbox_f64());
        return;
    }
    finish_if_drained(s.get_nanbox_f64());
}

/// node's `finishMaybe`, for an `end()` that waited for the last write.
fn finish_if_drained(stream: f64) {
    let ending = [
        Slot::WritableEnded,
        hidden_stream_pipe_end_pending_key(),
        hidden_transform_end_pending_key(),
    ];
    if any_truthy(stream, ending) && writable_length(stream) == 0.0 && !writable_writing(stream) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_nanbox_f64(stream);
        finish_pending_pipe_destination_if_ready(s.get_nanbox_f64());
        schedule_pending_writable_finish_if_ready(s.get_nanbox_f64());
    }
}

/// The number of buffered write records (4 slots each).
fn buffered_record_count(stream: f64) -> u32 {
    let Some(buffered) = buffered_writable_writes(stream) else {
        return 0;
    };
    let raw = raw_ptr_from_value(buffered);
    if raw < 0x10000 {
        return 0;
    }
    crate::array::js_array_length(raw as *const crate::array::ArrayHeader) / 4
}

/// node's `clearBuffer`: start the buffered writes, one at a time while each
/// completes synchronously; a write left in flight leaves the rest buffered.
/// Several records and a `_writev` go out as one `writev`.
pub(super) fn clear_buffer(stream: f64) {
    if writable_corked_count(stream) > 0.0
        || has_truthy_hidden(stream, Slot::ConstructPending)
        || writable_destroyed(stream)
        || flag(stream, WRITABLE_BUFFER_PROCESSING_KEY)
        || writable_writing(stream)
    {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let st = &s;
    set_flag(st.get_nanbox_f64(), WRITABLE_BUFFER_PROCESSING_KEY, true);
    loop {
        let scope = crate::gc::RuntimeHandleScope::new();
        let Some(buffered) = buffered_writable_writes(st.get_nanbox_f64()) else {
            break;
        };
        let records = scope.root_nanbox_f64(buffered);
        let arr =
            || raw_ptr_from_value(records.get_nanbox_f64()) as *const crate::array::ArrayHeader;
        if raw_ptr_from_value(records.get_nanbox_f64()) < 0x10000 {
            break;
        }
        let len = crate::array::js_array_length(arr());
        if len == 0
            || writable_writing(st.get_nanbox_f64())
            || writable_destroyed(st.get_nanbox_f64())
        {
            break;
        }
        if len > 4 && writable_hidden_writev(st.get_nanbox_f64()).is_some() {
            // The records are ours from here; writes made meanwhile buffer anew.
            set_hidden_value(
                st.get_nanbox_f64(),
                hidden_writable_buffered_key(),
                box_pointer(crate::array::js_array_alloc(0) as *const u8),
            );
            do_writev(st.get_nanbox_f64(), records.get_nanbox_f64(), len);
            continue;
        }
        // Only the record about to start leaves the backlog, off the front:
        // copying the rest once per write costs the square of its length.
        // The shifts cannot collect, and `do_write` roots what it is given.
        let queue = crate::array::clean_arr_ptr_mut(arr() as *mut crate::array::ArrayHeader);
        let [chunk, enc, write_len, callback] =
            std::array::from_fn(|_| unsafe { crate::array::shift_dense(queue) });
        do_write(st.get_nanbox_f64(), chunk, enc, write_len, callback);
    }
    set_flag(st.get_nanbox_f64(), WRITABLE_BUFFER_PROCESSING_KEY, false);
}

pub(super) fn cork_stream(stream: f64) -> f64 {
    set_writable_corked_count(stream, writable_corked_count(stream) + 1.0);
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn uncork_stream(stream: f64) -> f64 {
    let corked = writable_corked_count(stream);
    if corked > 0.0 {
        set_writable_corked_count(stream, corked - 1.0);
        if corked <= 1.0 {
            clear_buffer(stream);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `end()`'s full uncork. What an error left in the buffer of a stream that is
/// not corked stays there.
pub(super) fn flush_writable_buffered(stream: f64) {
    if writable_corked_count(stream) > 0.0 {
        set_writable_corked_count(stream, 0.0);
        clear_buffer(stream);
    }
}

// ─── Transform: `_write` with kCallback, `_read` ─────────────────────────────

/// Transform's `_write`: run the transform with a callback that pushes its
/// value and completes the write, or holds the completion while the readable
/// side is full.
pub(super) fn invoke_transform_write(stream: f64, chunk: f64, enc: f64, len: f64, callback: f64) {
    let readable_length = readable_buffered_length(stream);
    if has_truthy_hidden(stream, hidden_transform_passthrough_key()) {
        // PassThrough's `_transform` is `cb(null, chunk)`.
        transform_write_done(stream, len, callback, readable_length, chunk);
        return;
    }
    if let Some(transform) = transform_hidden_callback(stream) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(stream);
        let chunk = scope.root_nanbox_f64(chunk);
        let enc = scope.root_nanbox_f64(enc);
        let callback = scope.root_nanbox_f64(callback);
        let transform = scope.root_nanbox_f64(transform);
        let cb = js_closure_alloc(
            crate::fn_info!(transform_write_callback, 2; with_declared(2)),
            4,
        );
        js_closure_set_capture_f64(cb, 0, stream.get_nanbox_f64());
        js_closure_set_capture_f64(cb, 1, len);
        js_closure_set_capture_f64(cb, 2, callback.get_nanbox_f64());
        js_closure_set_capture_f64(cb, 3, readable_length);
        let cb_value = f64::from_bits(JSValue::pointer(cb as *const u8).bits());
        let args = [chunk.get_nanbox_f64(), enc.get_nanbox_f64(), cb_value];
        unsafe {
            let _ = crate::closure::native_call_value_this(
                transform.get_nanbox_f64(),
                crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            );
        }
        return;
    }
    throw_missing_stream_method("The _transform() method is not implemented");
}

fn readable_buffered_length(stream: f64) -> f64 {
    get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0)
}

extern "C" fn transform_write_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
    value: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = js_closure_get_capture_f64(closure, 0);
    let len = js_closure_get_capture_f64(closure, 1);
    let callback = js_closure_get_capture_f64(closure, 2);
    let length_before = js_closure_get_capture_f64(closure, 3);
    if err.to_bits() != TAG_UNDEFINED && err.to_bits() != TAG_NULL {
        complete_writable_write(stream, len, callback, err);
        return f64::from_bits(TAG_UNDEFINED);
    }
    transform_write_done(stream, len, callback, length_before, value);
    f64::from_bits(TAG_UNDEFINED)
}

/// The tail of Transform's `_write` callback (`transform.js`).
fn transform_write_done(stream: f64, len: f64, callback: f64, length_before: f64, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let callback = scope.root_nanbox_f64(callback);
    push_callback_value(s.get_nanbox_f64(), value);
    let st = s.get_nanbox_f64();
    if callback.get_nanbox_u64() == TAG_UNDEFINED && steps::transform_wrote(st, len, length_before)
    {
        return;
    }
    let rlen = readable_buffered_length(st);
    let hwm = get_hidden_value(st, hidden_hwm_key()).unwrap_or_else(|| default_hwm(false));
    if has_truthy_hidden(st, Slot::ReadableEnded) {
        // `push(null)` ran in the transform: node delays the callback a tick
        // so the new state propagates first.
        let held = js_closure_alloc(crate::fn_info!(ns_transform_held_callback, 0), 3);
        js_closure_set_capture_f64(held, 0, s.get_nanbox_f64());
        js_closure_set_capture_f64(held, 1, len);
        js_closure_set_capture_f64(held, 2, callback.get_nanbox_f64());
        crate::builtins::js_queue_microtask(held as i64);
    } else if stream_hidden_ended(st) || length_before == rlen || rlen < hwm {
        complete_writable_write(
            st,
            len,
            callback.get_nanbox_f64(),
            f64::from_bits(TAG_UNDEFINED),
        );
    } else {
        // node's `this[kCallback] = callback`.
        let held = js_closure_alloc(crate::fn_info!(ns_transform_held_callback, 0), 3);
        js_closure_set_capture_f64(held, 0, s.get_nanbox_f64());
        js_closure_set_capture_f64(held, 1, len);
        js_closure_set_capture_f64(held, 2, callback.get_nanbox_f64());
        set_transform_callback(s.get_nanbox_f64(), box_pointer(held as *const u8));
    }
}

extern "C" fn ns_transform_held_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = js_closure_get_capture_f64(closure, 0);
    let len = js_closure_get_capture_f64(closure, 1);
    let callback = js_closure_get_capture_f64(closure, 2);
    complete_writable_write(stream, len, callback, f64::from_bits(TAG_UNDEFINED));
    f64::from_bits(TAG_UNDEFINED)
}

/// Resume a parked native codec after its readable side drops below the mark.
pub(super) fn readable_maybe_read_more(stream: f64) {
    if !js_node_stream_has_writable_side(stream) {
        return;
    }
    let rlen = readable_buffered_length(stream);
    let hwm = get_hidden_value(stream, hidden_hwm_key()).unwrap_or_else(|| default_hwm(false));
    if rlen > 0.0 && rlen >= hwm {
        return;
    }
    super::native_hooks::resume_parked(stream);
}
