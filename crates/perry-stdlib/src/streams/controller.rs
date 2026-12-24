//! `ReadableStreamDefaultController`: `enqueue()`, `close()`, `error()`, `desiredSize`, and queuing-strategy size validation.

use super::state;
use super::{
    build_iter_result, byob, close_pending, controller_stream_id, error_pending, js_closure_call1,
    js_promise_reject, js_promise_resolve, maybe_pull, native, pull::close_read_requests,
    reader_rec, rs_rec, state::transform_of_readable, stream_id, stream_range_error_with_code, tee,
    tee_branches_of, throw_type_error_with_code, transform, with_rs, ClosureHeader, JSValue,
    ReadableState, ReaderRef, RsRef, TAG_UNDEFINED,
};

pub(super) fn invalid_size_message(size: f64) -> String {
    let received = if size.is_nan() {
        "NaN".to_string()
    } else if size == f64::INFINITY {
        "Infinity".to_string()
    } else if size == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else {
        format!("{}", size)
    };
    format!("The argument 'size' is invalid. Received {}", received)
}

pub(super) unsafe fn readable_strategy_size_to_number(value: f64) -> f64 {
    JSValue::from_bits(value.to_bits()).to_number()
}

/// ReadableStreamDefaultControllerError / ReadableByteStreamControllerError:
/// every way for a readable stream to fail ends here. The error reaches the
/// branches of a tee'd stream, after the chunk a waiting branch read already
/// took: Node hands that chunk over at `enqueue()`.
pub(super) unsafe fn error_readable_stream(stream_id: usize, reason_bits: u64) {
    if tee::tee_delivery_pending(stream_id)
        && with_rs(RsRef(stream_id), |s| {
            let first = s.chunk_sizes.front().copied().zip(s.pop_chunk());
            s.clear_chunks();
            if let Some((size, chunk)) = first {
                s.set_pending_error_after_chunks(Some(reason_bits));
                s.push_chunk(chunk, size);
            }
            first.is_some()
        }) == Some(true)
    {
        return;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let reason = scope.root_nanbox_u64(reason_bits);
    let reader_id = {
        match rs_rec(RsRef(stream_id)).as_deref_mut() {
            Some(s) => {
                s.state = ReadableState::Errored;
                s.set_error_value(reason_bits);
                s.set_pending_error_after_chunks(None);
                s.clear_chunks();
                s.reader_handle()
            }
            None => return,
        }
    };
    // ReadableStreamError: `closed` rejects before the parked reads.
    if let Some(rid) = reader_id {
        let p = reader_rec(ReaderRef(rid))
            .as_deref()
            .map(|r| r.closed_promise);
        if let Some(p) = p {
            js_promise_reject(p, f64::from_bits(reason_bits));
        }
    }
    error_pending(held.id(), reason.get_nanbox_u64());
    tee::tee_error_branches(held.id(), reason.get_nanbox_u64());
}

/// The error of a stream that has failed, delivered or not.
pub(super) fn failure_of(stream_id: usize) -> Option<f64> {
    with_rs(RsRef(stream_id), |s| match s.state {
        ReadableState::Errored => Some(s.error_value()),
        _ => s.pending_error_after_chunks(),
    })
    .flatten()
    .map(f64::from_bits)
}

/// `controller.error()`: a closed or errored stream cannot error, and the
/// parked BYOB reads of a closed one still wait for `respond(0)`.
pub(super) unsafe fn error_if_open(stream_id: usize, reason: f64) {
    if with_rs(RsRef(stream_id), |s| match s.state {
        ReadableState::Readable => s.pending_error_after_chunks().is_none(),
        ReadableState::Closed => !s.chunks_empty(),
        ReadableState::Errored => false,
    }) == Some(true)
    {
        error_readable_stream(stream_id, reason.to_bits());
    }
}

/// `strategy.size(chunk)`, which runs once per queued chunk. A throw or an
/// invalid size errors the stream (and the writable side of a TransformStream)
/// and leaves `enqueue()`. size() is JS: the caller roots what it still needs.
pub(super) unsafe fn strategy_size(stream_id: usize, size_cb: i64, chunk: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let size = perry_runtime::exception::catch_thrown(|| {
        let size = readable_strategy_size_to_number(js_closure_call1(
            size_cb as *const ClosureHeader,
            perry_runtime::closure::plain_call_receiver(),
            chunk,
        ));
        if size.is_nan() || size < 0.0 || size.is_infinite() {
            let message = invalid_size_message(size);
            perry_runtime::exception::throw_core(stream_range_error_with_code(
                &message,
                "ERR_INVALID_ARG_VALUE",
            ));
        }
        size
    });
    let error = match size {
        Ok(size) => return size,
        Err(error) => error.root(&scope),
    };
    match transform_of_readable(RsRef(held.id())) {
        Some(t) => transform::transform_error(t, error.value()),
        None => error_if_open(held.id(), error.value()),
    }
    perry_runtime::exception::rethrow_caught(error.caught())
}

pub(super) fn readable_controller_enqueue_error(stream_id: usize) -> Option<&'static str> {
    match rs_rec(RsRef(stream_id)).as_deref() {
        Some(stream)
            if stream.state == ReadableState::Readable
                && stream.pending_error_after_chunks().is_none() =>
        {
            None
        }
        Some(stream) if stream.owner_transform.is_some() => {
            Some("Invalid state: Unable to enqueue")
        }
        Some(stream) if stream.is_byte_stream && !stream.close_requested => {
            Some("Invalid state: ReadableStream is already closed")
        }
        _ => Some("Invalid state: Controller is already closed"),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_controller_enqueue(
    stream_handle: f64,
    chunk: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, controller_stream_id(stream_handle));
    let result = controller_enqueue(stream_handle, chunk, true);
    // ReadableStreamDefaultControllerCallPullIfNeeded, and its byte twin.
    maybe_pull(held.id());
    if let Some(t) = transform_of_readable(RsRef(held.id())) {
        transform::chunk_enqueued(t);
    }
    result
}

/// `transfer` is false only for a fresh chunk no program holds (a native
/// producer's), which a byte stream then queues as it is.
pub(super) unsafe fn controller_enqueue(stream_handle: f64, chunk: f64, transfer: bool) -> f64 {
    if super::trace_calls() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 40 {
            eprintln!(
                "[STREAM] enqueue stream={:#x} chunk_bits={:#018x}",
                stream_id(stream_handle),
                chunk.to_bits()
            );
        }
    }
    let id = controller_stream_id(stream_handle);
    let chunk_bits = chunk.to_bits();
    let is_byte_stream = {
        rs_rec(RsRef(id))
            .as_deref()
            .map(|s| s.is_byte_stream)
            .unwrap_or(false)
    };
    if is_byte_stream && transfer {
        super::byte_transfer::validate_enqueued_chunk(chunk);
    }
    if let Some(message) = readable_controller_enqueue_error(id) {
        throw_type_error_with_code(message, "ERR_INVALID_STATE");
    }
    // A byte stream queues a Uint8Array over the transferred buffer; it is
    // rooted here until the queue or a read request holds it.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, id);
    let chunk_bits = if is_byte_stream && transfer {
        super::byte_transfer::transfer_enqueued_chunk(chunk)
    } else {
        chunk_bits
    };
    let chunk_root = scope.root_nanbox_u64(chunk_bits);
    if is_byte_stream && transfer {
        byob::drop_auto_allocated(&held);
    }
    let chunk_bits = chunk_root.get_nanbox_u64();
    let (id, chunk) = (held.id(), f64::from_bits(chunk_bits));
    // #5989 + Node tick parity: a tee'd source's enqueue stays in the SOURCE
    // queue; branches receive chunks only through the demand-driven pull
    // cycle (see `tee::tee_source_enqueue`).
    if tee::tee_source_enqueue(id, chunk, chunk_bits, is_byte_stream) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    if native::collect_chunk(id, chunk_bits) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    if is_byte_stream && transfer {
        byob::check_parked_buffer(id, byob::chunk_byte_length(chunk_bits) as usize);
    }
    // A pending BYOB read (byte streams only) takes the chunk before the
    // default-read queue: the bytes land directly in the caller's view.
    if is_byte_stream && byob::service_pending_with_chunk(id, chunk_bits) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    if is_byte_stream && serve_reads_from_queue(id, chunk_bits) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let (popped, strategy_size_cb) = {
        match rs_rec(RsRef(id)).as_deref_mut() {
            Some(s) if s.state == ReadableState::Readable => {
                if let Some(p) = s.shift_read_request() {
                    (Some(p), 0)
                } else {
                    (None, s.strategy_size_cb())
                }
            }
            _ => return f64::from_bits(TAG_UNDEFINED),
        }
    };
    if let Some(p) = popped {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise = scope.root_raw_mut_ptr(p);
        let result = build_iter_result(chunk_bits, false);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
    } else {
        // Per spec the strategy's size(chunk) runs once at enqueue time; the
        // result is the chunk's contribution to desiredSize accounting.
        let (size, id, chunk_bits) = if strategy_size_cb != 0 {
            // size() is JS: the stream and the chunk are rooted across it.
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let held = state::Held::new(&scope, id);
            let chunk_root = scope.root_nanbox_u64(chunk_bits);
            let size = strategy_size(id, strategy_size_cb, chunk);
            (size, held.id(), chunk_root.get_nanbox_u64())
        } else if is_byte_stream {
            (byob::chunk_byte_length(chunk_bits), id, chunk_bits)
        } else {
            (1.0, id, chunk_bits)
        };
        if let Some(s) = rs_rec(RsRef(id)).as_deref_mut() {
            if s.state == ReadableState::Readable {
                s.push_chunk(chunk_bits, size);
            }
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// A byte stream whose queue got bytes no read was offered (those of a released
/// BYOB reader) while default reads wait: the queue, with `chunk` behind it,
/// serves them in order. False when that is not so.
unsafe fn serve_reads_from_queue(stream_id: usize, chunk: u64) -> bool {
    if with_rs(RsRef(stream_id), |s| {
        let behind = s.read_request_count() != 0 && !s.chunks_empty();
        if behind {
            s.push_chunk(chunk, byob::chunk_byte_length(chunk));
        }
        behind
    }) != Some(true)
    {
        return false;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    while let Some((chunk, promise)) = with_rs(RsRef(held.id()), |s| {
        if s.read_request_count() == 0 {
            return None;
        }
        let chunk = s.pop_chunk()?;
        Some((chunk, s.shift_read_request()?))
    })
    .flatten()
    {
        let promise = scope.root_raw_mut_ptr(promise);
        let result = build_iter_result(chunk, false);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
    }
    true
}

/// The program's `controller.close()`, on either kind of stream. Parked BYOB
/// reads wait for the source's `respond(0)`.
pub(super) unsafe fn program_controller_close(stream_handle: f64) -> f64 {
    let id = controller_stream_id(stream_handle);
    if let Some(message) = readable_controller_enqueue_error(id) {
        throw_type_error_with_code(message, "ERR_INVALID_STATE");
    }
    if tee_branches_of(id).is_none() && byob::parked_filled(id) > 0 {
        perry_runtime::exception::throw_core(byob::error_partial_read(id, byob::PARTIAL_READ));
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, id);
    byob::park_auto_allocated_if_it_fits(held.id());
    controller_close(super::controller_value(held.id()), false)
}

/// Close from a producer of the runtime (a body, a file), which never answers
/// `byobRequest`: the parked BYOB reads settle too.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_controller_close(stream_handle: f64) -> f64 {
    controller_close(stream_handle, true)
}

unsafe fn controller_close(stream_handle: f64, answer_byob: bool) -> f64 {
    let id = controller_stream_id(stream_handle);
    if super::trace_calls() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 40 {
            eprintln!("[STREAM] controller_close stream={id:#x}");
        }
    }
    if failure_of(id).is_some() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // #5989 + Node tick parity: closing a tee'd source marks it Closed; the
    // branch close is DISCOVERED by the pull cycle draining the source queue
    // empty (byte tee: prompt; default tee: nextTick-deferred) — never
    // delivered eagerly ahead of undrained chunks.
    if tee_branches_of(id).is_some() {
        {
            if let Some(s) = rs_rec(RsRef(id)).as_deref_mut() {
                if s.state == ReadableState::Readable {
                    s.request_close();
                }
            }
        }
        tee::tee_schedule_pull(id);
        return f64::from_bits(TAG_UNDEFINED);
    }
    if byob::parked_filled(id) > 0 {
        let _ = byob::error_partial_read(id, byob::PARTIAL_READ);
        return f64::from_bits(TAG_UNDEFINED);
    }
    {
        if let Some(s) = rs_rec(RsRef(id)).as_deref_mut() {
            if s.state == ReadableState::Readable {
                s.request_close();
            }
        }
    }
    // Reader.closed promise resolves when stream closes and queue empties.
    let (queue_empty, reader_id) = {
        match rs_rec(RsRef(id)).as_deref() {
            Some(s) => (s.chunks_empty(), s.reader_handle()),
            None => (true, None),
        }
    };
    if queue_empty {
        if let Some(rid) = reader_id {
            let p = reader_rec(ReaderRef(rid))
                .as_deref()
                .map(|r| r.closed_promise);
            if let Some(p) = p {
                js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
            }
        }
        if answer_byob {
            close_pending(id);
        } else {
            close_read_requests(id);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_controller_error(
    stream_handle: f64,
    reason: f64,
) -> f64 {
    let id = controller_stream_id(stream_handle);
    match transform_of_readable(RsRef(id)) {
        Some(t) => transform::transform_error(t, reason),
        None => error_if_open(id, reason),
    }
    f64::from_bits(TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_controller_desired_size(stream_handle: f64) -> f64 {
    let id = controller_stream_id(stream_handle);
    match rs_rec(RsRef(id)).as_deref() {
        Some(s)
            if s.state == ReadableState::Errored || s.pending_error_after_chunks().is_some() =>
        {
            f64::from_bits(super::TAG_NULL)
        }
        // Closed with chunks queued is Node's closeRequested on a readable stream.
        Some(s) if s.state == ReadableState::Readable || !s.chunks_empty() => {
            s.high_water_mark - s.queue_total_size
        }
        _ => 0.0,
    }
}
