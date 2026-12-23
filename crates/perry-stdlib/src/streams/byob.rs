// ─────────────────────────────────────────────────────────────────────
// ReadableStreamBYOBReader + ReadableByteStreamController.byobRequest
// (#4915 — Web Streams residuals after #237/#1545)
// ─────────────────────────────────────────────────────────────────────
//
// `getReader({ mode: "byob" })` / `new ReadableStreamBYOBReader(stream)`
// mint a reader whose `read(view)` transfers the view's buffer
// (TransferArrayBuffer): the caller's view is detached at call time and the
// pending read, its `byobRequest.view` and the fulfilled `value` are views
// of the caller's class over the transferred buffer, at the caller's
// byteOffset. Each answer (`respond`, `respondWithNewView`, an `enqueue`
// that fills the read, a close) transfers again, so a `byobRequest.view`
// the source kept is detached once the read settles.

use super::*;
use perry_runtime::buffer::TransferAs;

/// One outstanding `read(view)`: the read promise and the view over the
/// transferred buffer (also `byobRequest.view`).
pub(super) struct ByobPending {
    pub(super) promise: *mut Promise,
    pub(super) view_bits: u64,
    pub(super) extent: ByobExtent,
}

/// The view's byteOffset, byteLength and buffer byteLength at the read. The
/// source may move the buffer elsewhere (to a worker, say) and answer with a
/// view over the moved bytes, so they outlive the view.
#[derive(Clone, Copy, Default)]
pub(super) struct ByobExtent {
    offset: usize,
    len: usize,
    buffer: usize,
    /// Bytes the source gave so far: fewer than one element, or the read
    /// would have settled.
    filled: usize,
}

unsafe impl Send for ByobPending {}

/// True while at least one `read(view)` is parked on this stream — feeds
/// the ShouldCallPull check in `maybe_pull`.
pub(super) fn has_pending(stream_id: usize) -> bool {
    with_rs(RsRef(stream_id), |s| !s.byob_pending_is_empty()).unwrap_or(false)
}

/// What a caller-supplied view IS, so the fulfilled value is a view of the
/// same class (node: an Int8Array read yields an Int8Array, a Buffer read a
/// Buffer, a DataView read a DataView).
#[derive(Clone, Copy)]
enum ViewClass {
    /// A typed array of this element kind (`typedarray::KIND_*`).
    Typed(u8),
    /// A byte view in buffer storage: its brand (`buffer::buffer_brand`).
    Bytes(perry_runtime::buffer::bytes::Brand),
}

/// A writable window over a pending view: TypedArray (any kind), DataView,
/// or Node Buffer.
struct ViewInfo {
    data: *mut u8,
    byte_len: usize,
    elem_size: usize,
    // Queue processing can allocate a remainder and invoke stream callbacks.
    // Keep the owner rooted and the address stable for the whole operation.
    _pin: perry_runtime::buffer::bytes::Pinned,
}

unsafe fn view_class(view_bits: u64) -> Option<(ViewClass, usize)> {
    let addr = raw_pointer_addr(view_bits)?;
    if addr < 0x1000 {
        return None;
    }
    let class =
        if let Some(kind) = perry_runtime::typedarray_hook_slots::lookup_typed_array_kind(addr) {
            (
                ViewClass::Typed(kind),
                perry_runtime::typedarray_hook_slots::elem_size_for_kind(kind).max(1),
            )
        } else if perry_runtime::buffer::is_registered_buffer(addr) {
            use perry_runtime::buffer::{bytes::Brand, BufferBrand};
            let brand = match perry_runtime::buffer::buffer_brand(addr) {
                Some(BufferBrand::Uint8Array) => Brand::Uint8Array,
                Some(BufferBrand::NodeBuffer) => Brand::Buffer,
                Some(BufferBrand::DataView) => Brand::DataView,
                _ => return None,
            };
            (ViewClass::Bytes(brand), 1)
        } else {
            return None;
        };
    Some(class)
}

unsafe fn view_info(view_bits: u64) -> Option<ViewInfo> {
    let (_, elem_size) = view_class(view_bits)?;
    let addr = raw_pointer_addr(view_bits)?;
    let value = f64::from_bits(JSValue::pointer(addr as *const u8).bits());
    let pin = perry_runtime::buffer::bytes::pin(value).ok()?;
    Some(ViewInfo {
        data: pin.as_mut_ptr(),
        byte_len: pin.len(),
        elem_size,
        _pin: pin,
    })
}

/// `chunk.byteLength` for desiredSize accounting on byte streams; 1.0 for
/// values whose byte length can't be derived (matches the count fallback).
/// Clone a byte chunk as a fresh Uint8Array (spec `CloneAsUint8Array`, used by
/// the byte-stream tee so branches never share a mutable buffer). Non-byte
/// values pass through unchanged.
pub(super) unsafe fn clone_byte_chunk(chunk_bits: u64) -> u64 {
    match read_bytes_from_chunk(chunk_bits) {
        Some(bytes) => alloc_uint8array_from_bytes(&bytes),
        None => chunk_bits,
    }
}

pub(super) unsafe fn chunk_byte_length(chunk_bits: u64) -> f64 {
    match read_bytes_from_chunk(chunk_bits) {
        Some(bytes) => bytes.len() as f64,
        None => 1.0,
    }
}

/// Build the fulfilled `value` for a BYOB read: a fresh view of the same
/// class holding `bytes` (already copied into the caller's view).
unsafe fn alloc_view_of_kind(class: ViewClass, elem_size: usize, bytes: &[u8]) -> u64 {
    let kind = match class {
        ViewClass::Bytes(brand) => {
            return perry_runtime::buffer::bytes::from_slice(brand, bytes).to_bits();
        }
        ViewClass::Typed(kind) => kind,
    };
    let elems = bytes.len() / elem_size.max(1);
    let ta = perry_runtime::typedarray_hook_slots::typed_array_alloc(kind, elems as u32);
    if ta.is_null() {
        return TAG_UNDEFINED;
    }
    perry_runtime::buffer::bytes::no_gc(|scope| {
        let value = f64::from_bits(JSValue::pointer(ta.cast()).bits());
        if let Ok(dst) = perry_runtime::buffer::bytes::bytes_mut(value, scope) {
            let n = dst.len().min(bytes.len());
            dst[..n].copy_from_slice(&bytes[..n]);
        }
    });
    JSValue::pointer(ta as *const u8).bits()
}

/// Copy queued chunk bytes into `view`, returning the number of bytes
/// filled. Partially-consumed chunks are put back at the queue head as a
/// fresh Uint8Array remainder.
unsafe fn fill_view_from_queue(stream_id: usize, view: &ViewInfo) -> usize {
    let mut filled = 0usize;
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    // Round capacity down to a whole number of elements.
    let cap = (view.byte_len / view.elem_size) * view.elem_size;
    while filled < cap {
        let chunk = {
            match rs_rec(RsRef(held.id())).as_deref_mut() {
                Some(s) => match s.pop_chunk() {
                    Some(c) => c,
                    None => break,
                },
                None => break,
            }
        };
        let bytes = match read_bytes_from_chunk(chunk) {
            Some(b) => b,
            None => continue, // non-byte chunk on a byte stream — skip
        };
        let take = bytes.len().min(cap - filled);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), view.data.add(filled), take);
        filled += take;
        if take < bytes.len() {
            let remainder = alloc_uint8array_from_bytes(&bytes[take..]);
            if let Some(s) = rs_rec(RsRef(held.id())).as_deref_mut() {
                s.unshift_chunk(remainder, (bytes.len() - take) as f64);
            }
            break;
        }
    }
    filled
}

unsafe fn reject_with_type_error(promise: *mut Promise, message: &str) -> *mut Promise {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(promise);
    let err = make_type_error_with_message(message);
    js_promise_reject(promise.get_raw_mut_ptr(), f64::from_bits(err));
    promise.get_raw_mut_ptr()
}

/// `getReader({ mode: "byob" })` routed through a direct
/// `new ReadableStreamBYOBReader(stream)` construction (#4915).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_get_byob_reader(stream_handle: f64) -> f64 {
    let stream_handle = js_stream_unwrap_handle(stream_handle);
    let id = stream_id(stream_handle);
    let is_byte_stream = {
        match rs_rec(RsRef(id)).as_deref() {
            Some(s) => s.is_byte_stream,
            None => {
                throw_type_error_with_code(
                    "The \"stream\" argument must be an instance of ReadableStream.",
                    "ERR_INVALID_ARG_TYPE",
                );
            }
        }
    };
    if !is_byte_stream {
        throw_type_error_with_code(
            "The argument 'stream' must be a byte stream.",
            "ERR_INVALID_ARG_VALUE",
        );
    }
    // Reuse the lock/closed-promise bookkeeping in the shared path; the
    // mode check above already proved this is a byte stream.
    let reader = get_reader_for_stream(id, true);
    stream_value(reader)
}

/// Shared reader-minting path used by `js_readable_stream_get_reader_with_options`
/// (via the byob_requested flag) and the BYOB constructor above.
pub(super) unsafe fn get_reader_for_stream(stream_id: usize, is_byob: bool) -> usize {
    ensure_gc_registered();
    let Some(mut rec) = rs_rec(RsRef(stream_id)) else {
        return 0;
    };
    let s = &mut *rec;
    if s.reader_handle().is_some() {
        drop(rec);
        throw_type_error_with_code(
            "Invalid state: ReadableStream is locked",
            "ERR_INVALID_STATE",
        );
    }
    let (state, error) = (s.state, s.error_value());
    drop(rec);
    let closed_p = internal_promise();
    if state == ReadableState::Closed {
        js_promise_resolve(closed_p, f64::from_bits(TAG_UNDEFINED));
    } else if state == ReadableState::Errored {
        js_promise_reject(closed_p, f64::from_bits(error));
    }
    let reader = alloc_reader(ReaderData::new(stream_id, closed_p, is_byob));
    with_rs(RsRef(stream_id), |s| s.set_reader_handle(Some(reader.0)));
    reader.0
}

/// `reader.read(view)` — BYOB read into a caller-supplied buffer.
/// Default readers ignore the argument and behave like `read()`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_reader_read_with_view(reader_handle: f64, view: f64) -> *mut Promise {
    let unwrapped = js_stream_unwrap_handle(reader_handle);
    let reader_id = stream_id(unwrapped);
    let (stream_id, is_byob) = match reader_rec(ReaderRef(reader_id)).as_deref() {
        Some(r) if r.locked => (r.stream_handle, r.is_byob),
        Some(_) => {
            let promise = js_promise_new();
            return reject_with_type_error(promise, "Reader is no longer locked to a stream");
        }
        None => {
            let promise = js_promise_new();
            return reject_with_type_error(promise, "Invalid reader");
        }
    };
    let view_bits = view.to_bits();
    if !is_byob || view_bits == TAG_UNDEFINED {
        // Default reader: `read()` semantics (extra args ignored).
        return js_reader_read(reader_handle);
    }
    let promise = js_promise_new();
    let Some((class, elem_size)) = view_class(view_bits) else {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise = scope.root_raw_mut_ptr(promise);
        let err = super::byte_transfer::not_a_view_error(view, "view");
        js_promise_reject(promise.get_raw_mut_ptr(), err.value());
        return promise.get_raw_mut_ptr();
    };
    // Node checks a zero-length or detached view before the stream's state.
    if live_byte_len(view) == 0 {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise = scope.root_raw_mut_ptr(promise);
        let err = make_type_error_with_code(
            "Invalid state: View or Viewed ArrayBuffer is zero-length or detached",
            "ERR_INVALID_STATE",
        );
        js_promise_reject(promise.get_raw_mut_ptr(), f64::from_bits(err));
        return promise.get_raw_mut_ptr();
    }
    let errored = match rs_rec(RsRef(stream_id)).as_deref() {
        Some(s) if s.state == ReadableState::Errored => Some(s.error_value()),
        _ => None,
    };
    if let Some(e) = errored {
        js_promise_reject(promise, f64::from_bits(e));
        return promise;
    }

    // Every step below can allocate: the promise, the stream and the
    // transferred view are read back from their roots.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(promise);
    let held = state::Held::new(&scope, stream_id);
    let moved = match super::byte_transfer::transfer_byob_view(view) {
        Ok(moved) => scope.root_nanbox_u64(moved),
        Err(err) => {
            js_promise_reject(
                promise.get_raw_mut_ptr(),
                f64::from_bits(err.value().to_bits()),
            );
            return promise.get_raw_mut_ptr();
        }
    };
    let closed = match rs_rec(RsRef(held.id())).as_deref() {
        Some(s) => s.state == ReadableState::Closed && s.chunks_empty(),
        None => true,
    };
    if closed {
        let moved = moved.get_nanbox_u64();
        let empty =
            perry_runtime::buffer::view_prefix(f64::from_bits(moved), 0, f64::from_bits(moved))
                .map_or_else(|| alloc_view_of_kind(class, elem_size, &[]), f64::to_bits);
        let result = build_iter_result(empty, true);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        return promise.get_raw_mut_ptr();
    }

    let filled = match view_info(moved.get_nanbox_u64()) {
        Some(info) => fill_view_from_queue(held.id(), &info),
        None => 0,
    };
    // A BYOB drain (or an about-to-park read on an empty queue) is consumer
    // progress on this readable — release transform writes parked on
    // backpressure, mirroring the default-reader path in `js_reader_read`.
    super::transform::transform_release_writes(held.id());
    if filled > 0 && filled < elem_size {
        let open = rs_rec(RsRef(held.id()))
            .as_deref()
            .is_some_and(|s| s.state == ReadableState::Readable);
        if !open {
            let err = make_type_error_with_code(PARTIAL_READ, "ERR_INVALID_STATE");
            js_promise_reject(promise.get_raw_mut_ptr(), f64::from_bits(err));
            return promise.get_raw_mut_ptr();
        }
    }
    if filled >= elem_size {
        let value = filled_value(&held, &moved, filled);
        let stream_id = held.id();
        let (closed_now, reader) = {
            match rs_rec(RsRef(stream_id)).as_deref() {
                Some(s) => (
                    s.state == ReadableState::Closed && s.chunks_empty(),
                    s.reader_handle(),
                ),
                None => (false, None),
            }
        };
        let result = build_iter_result(value, false);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        if closed_now {
            if let Some(rid) = reader {
                let p = reader_rec(ReaderRef(rid))
                    .as_deref()
                    .map(|r| r.closed_promise);
                if let Some(p) = p {
                    js_promise_resolve(p, f64::from_bits(TAG_UNDEFINED));
                }
            }
        }
        maybe_pull(held.id());
        return promise.get_raw_mut_ptr();
    }

    // No whole element buffered: park the read so the controller's byobRequest /
    // enqueue can service it, then ask the source to pull.
    let view = f64::from_bits(moved.get_nanbox_u64());
    let (offset, len, buffer) = perry_runtime::buffer::view_extent(view).unwrap_or_default();
    let pending = ByobPending {
        promise: promise.get_raw_mut_ptr(),
        view_bits: view.to_bits(),
        extent: ByobExtent {
            offset,
            len,
            buffer,
            filled,
        },
    };
    with_rs(RsRef(held.id()), |s| s.byob_push_back(pending));
    maybe_pull(held.id());
    promise.get_raw_mut_ptr()
}

/// Controller property `byobRequest` — non-null while a BYOB read is
/// outstanding on this byte stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_controller_byob_request(stream_handle: f64) -> f64 {
    let id = controller_stream_id(stream_handle);
    if parked_view(id).is_none() {
        return f64::from_bits(TAG_NULL);
    }
    byob_request_object(id)
}

/// The stream's current ReadableStreamBYOBRequest: born on the first
/// `byobRequest` read while a read(view) is parked, the same object until
/// that pull-into is answered (`byob_pop_front` clears it).
fn byob_request_object(stream_id: usize) -> f64 {
    let Some(stream) = state::object_at(stream_id) else {
        return f64::from_bits(TAG_NULL);
    };
    let current = objects::slot(stream, objects::rs::BYOB_REQUEST);
    if current.to_bits() != TAG_UNDEFINED {
        return current;
    }
    let request = objects::alloc_slots_object(
        perry_runtime::native_class_ids::WEB_RS_BYOB_REQUEST,
        "ReadableStreamBYOBRequest",
        objects::req::LEN,
    );
    objects::set_slot(
        request,
        objects::req::CONTROLLER,
        objects::slot(stream, objects::rs::CONTROLLER),
    );
    objects::set_slot(stream, objects::rs::BYOB_REQUEST, request);
    request
}

/// The view of the read parked on byte stream `stream_id`, if any.
fn parked_view(stream_id: usize) -> Option<u64> {
    with_rs(RsRef(stream_id), |s| s.byob_front_view()).flatten()
}

/// The [`ByobPending::extent`] of the read parked on `stream_id`.
fn parked_extent(stream_id: usize) -> ByobExtent {
    with_rs(RsRef(stream_id), |s| s.byob_extents.front().copied())
        .flatten()
        .unwrap_or_default()
}

/// The bytes the read parked on `stream_id` holds: a part of an element.
pub(super) fn parked_filled(stream_id: usize) -> usize {
    parked_extent(stream_id).filled
}

/// Whether the source detached the buffer of the read parked on `stream_id`.
pub(super) fn parked_view_is_detached(stream_id: usize) -> bool {
    parked_view(stream_id)
        .is_some_and(|v| perry_runtime::buffer::view_extent(f64::from_bits(v)).is_none())
}

const VIEWED_BUFFER_DETACHED: &str = "Invalid state: Viewed ArrayBuffer is detached";
pub(super) const PARTIAL_READ: &str = "Invalid state: Partial read";

/// `ReadableStreamBYOBRequest.prototype.view`: the parked read's view, or the
/// bytes left of it once the source gave a part of an element; else null.
pub(super) fn byob_request_view(request: f64) -> f64 {
    let id = state::byob_request_stream(request);
    let Some(view) = parked_view(id).map(f64::from_bits) else {
        return f64::from_bits(TAG_NULL);
    };
    let at = parked_extent(id);
    if at.filled == 0 {
        return view;
    }
    perry_runtime::buffer::view_range(view, at.offset + at.filled, at.len - at.filled, None)
        .unwrap_or(view)
}

/// A request that names no stream (`stream_id == 0`) was invalidated.
unsafe fn throw_if_invalidated(stream_id: usize) {
    if stream_id == 0 {
        throw_type_error_with_code(
            "Invalid state: This BYOB request has been invalidated",
            "ERR_INVALID_STATE",
        );
    }
}

/// Reject a popped read's promise, which only this frame references: it is
/// rooted while the error allocates and read back after.
unsafe fn reject_popped_type_error(promise: *mut Promise, message: &str) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(promise);
    let err = make_type_error_with_message(message);
    js_promise_reject(promise.get_raw_mut_ptr(), f64::from_bits(err));
}

/// The bytes `view` exposes now: 0 when it is empty or its buffer is detached.
unsafe fn live_byte_len(view: f64) -> usize {
    perry_runtime::buffer::bytes::no_gc(|scope| {
        perry_runtime::buffer::bytes::bytes(view, scope).map_or(0, <[u8]>::len)
    })
}

/// An empty view of `class_of`'s class, for a read whose view is gone.
unsafe fn empty_value(class_of: u64) -> u64 {
    let (class, elem_size) = view_class(class_of).unwrap_or((
        ViewClass::Bytes(perry_runtime::buffer::bytes::Brand::Uint8Array),
        1,
    ));
    alloc_view_of_kind(class, elem_size, &[])
}

/// The value of a read whose first `filled` bytes, at least one element, are in
/// `view`: its whole elements. The bytes after them go back on the queue, which
/// is empty whenever a view was not filled to its last element.
unsafe fn filled_value(
    held: &state::Held<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    filled: usize,
) -> u64 {
    let source = || f64::from_bits(view.get_nanbox_u64());
    let elem_size = view_class(view.get_nanbox_u64()).map_or(1, |(_, size)| size);
    let rest = filled % elem_size;
    if rest > 0 {
        let offset = perry_runtime::buffer::view_extent(source()).map_or(0, |(offset, ..)| offset);
        let tail = perry_runtime::buffer::view_range(source(), offset + filled - rest, rest, None)
            .and_then(|tail| read_bytes_from_chunk(tail.to_bits()));
        if let Some(tail) = tail {
            let tail = alloc_uint8array_from_bytes(&tail);
            with_rs(RsRef(held.id()), |s| s.push_chunk(tail, rest as f64));
        }
    }
    perry_runtime::buffer::view_prefix(source(), filled - rest, source())
        .map_or_else(|| empty_value(view.get_nanbox_u64()), f64::to_bits)
}

/// Answer a popped read whose `view`, over a buffer the program cannot reach,
/// holds `extent.filled` bytes: settle it, or park it again when they make no
/// whole element.
unsafe fn settle_or_park(
    held: &state::Held<'_>,
    promise: &perry_runtime::gc::RuntimeHandle<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    extent: ByobExtent,
) {
    let elem_size = view_class(view.get_nanbox_u64()).map_or(1, |(_, size)| size);
    if extent.filled < elem_size {
        let pending = ByobPending {
            promise: promise.get_raw_mut_ptr(),
            view_bits: view.get_nanbox_u64(),
            extent,
        };
        with_rs(RsRef(held.id()), |s| s.byob_push_front(pending));
        maybe_pull(held.id());
        return;
    }
    let value = filled_value(held, view, extent.filled);
    let result = build_iter_result(value, false);
    js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
}

/// Transfer a popped read's buffer once more, so that a `byobRequest.view` the
/// source kept is detached.
unsafe fn retransfer(view_bits: u64) -> f64 {
    let source = f64::from_bits(view_bits);
    perry_runtime::buffer::transfer_view(source, TransferAs::Same).unwrap_or(source)
}

/// `ReadableStreamBYOBRequest.prototype.respond` on byte stream `stream_id`'s request.
pub(super) fn byob_request_respond(stream_id: usize, bytes_written: f64) -> f64 {
    unsafe {
        throw_if_invalidated(stream_id);
        let n = JSValue::from_bits(bytes_written.to_bits()).to_number();
        if n.is_nan() || n < 0.0 || n.fract() != 0.0 {
            throw_range_error_with_code(
                "bytesWritten must be a non-negative integer",
                "ERR_OUT_OF_RANGE",
            );
        }
        // Validation leaves the read (and its request object) in place, so
        // the source can retry on the same request.
        let Some(view_bits) = parked_view(stream_id) else {
            throw_type_error("There is no pending BYOB request to respond to");
        };
        let Some((_, _, buffer_now)) =
            perry_runtime::buffer::view_extent(f64::from_bits(view_bits))
        else {
            throw_type_error_with_code(VIEWED_BUFFER_DETACHED, "ERR_INVALID_STATE");
        };
        let mut extent = parked_extent(stream_id);
        let n = n as usize;
        if n > extent.len - extent.filled {
            throw_range_error_with_code(
                "bytesWritten exceeds the BYOB view's byteLength",
                "ERR_OUT_OF_RANGE",
            );
        }
        let stream_closed = {
            rs_rec(RsRef(stream_id))
                .as_deref()
                .map(|s| s.state != ReadableState::Readable)
                .unwrap_or(true)
        };
        if n == 0 && !stream_closed {
            throw_type_error("bytesWritten must be positive while the stream is readable");
        }
        if n > 0 && extent.offset + extent.filled + n > buffer_now {
            throw_type_error_with_code(
                "Invalid state: Viewed ArrayBuffer was resized below the bytes written",
                "ERR_INVALID_STATE",
            );
        }
        // The buffer moves before the read is taken, so a refusal leaves the
        // request answerable.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let held = state::Held::new(&scope, stream_id);
        let moved = if n == 0 {
            scope.root_nanbox_f64(retransfer(view_bits))
        } else {
            match super::byte_transfer::transfer_byob_view(f64::from_bits(view_bits)) {
                Ok(moved) => scope.root_nanbox_u64(moved),
                Err(err) => perry_runtime::exception::throw_core(err),
            }
        };
        let Some(pending) = with_rs(RsRef(held.id()), |s| s.byob_pop_front()).flatten() else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        let promise = scope.root_raw_mut_ptr(pending.promise);
        if n == 0 {
            let moved = moved.get_nanbox_u64();
            let value =
                perry_runtime::buffer::view_prefix(f64::from_bits(moved), 0, f64::from_bits(moved))
                    .map_or_else(|| empty_value(moved), f64::to_bits);
            let result = build_iter_result(value, true);
            js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        } else {
            extent.filled += n;
            settle_or_park(&held, &promise, &moved, extent);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `ReadableStreamBYOBRequest.prototype.respondWithNewView` on byte stream `stream_id`'s request.
pub(super) fn byob_request_respond_with_new_view(stream_id: usize, view: f64) -> f64 {
    unsafe {
        throw_if_invalidated(stream_id);
        if view_class(view.to_bits()).is_none() {
            let err = super::byte_transfer::not_a_view_error(view, "view");
            perry_runtime::exception::throw_core(err);
        }
        if perry_runtime::buffer::is_shared_view(view) {
            throw_type_error(
                "Method get ArrayBuffer.prototype.detached called on incompatible receiver #<SharedArrayBuffer>",
            );
        }
        let Some((v_offset, filled, v_buffer)) = perry_runtime::buffer::view_extent(view) else {
            throw_type_error_with_code(VIEWED_BUFFER_DETACHED, "ERR_INVALID_STATE");
        };
        if parked_view(stream_id).is_none() {
            throw_type_error("There is no pending BYOB request to respond to");
        }
        let stream_closed = {
            rs_rec(RsRef(stream_id))
                .as_deref()
                .map(|s| s.state != ReadableState::Readable)
                .unwrap_or(true)
        };
        let done = filled == 0;
        if done && !stream_closed {
            throw_type_error(
                "respondWithNewView requires a non-empty view while the stream is readable",
            );
        }
        // The new view must be the unfilled part of the pending view's region of a buffer of the
        // same byteLength; it is transferred before the read is taken, so a
        // refusal leaves the request answerable.
        let mut extent = parked_extent(stream_id);
        if extent.offset + extent.filled != v_offset
            || extent.buffer != v_buffer
            || filled > extent.len - extent.filled
        {
            let message = format!(
                "The argument 'view' is invalid. Received {}",
                super::byte_transfer::received(view)
            );
            throw_range_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
        }
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let held = state::Held::new(&scope, stream_id);
        let moved = match super::byte_transfer::transfer_byob_view(view) {
            Ok(moved) => scope.root_nanbox_u64(moved),
            Err(err) => perry_runtime::exception::throw_core(err),
        };
        let Some(pending) = with_rs(RsRef(held.id()), |s| s.byob_pop_front()).flatten() else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        let promise = scope.root_raw_mut_ptr(pending.promise);
        let class = scope.root_nanbox_u64(pending.view_bits);
        // The read's own view, over the buffer the new view brought.
        let len = if done { 0 } else { extent.len };
        let view = perry_runtime::buffer::view_range(
            f64::from_bits(moved.get_nanbox_u64()),
            extent.offset,
            len,
            Some(f64::from_bits(class.get_nanbox_u64())),
        )
        .map_or_else(|| empty_value(class.get_nanbox_u64()), f64::to_bits);
        if done {
            let result = build_iter_result(view, true);
            js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        } else {
            let view = scope.root_nanbox_u64(view);
            extent.filled += filled;
            settle_or_park(&held, &promise, &view, extent);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Controller `enqueue(chunk)` on a byte stream while a BYOB read is
/// parked: copy the chunk straight into the pending view (overflow goes
/// back on the queue). Returns true when the chunk was consumed.
pub(super) unsafe fn service_pending_with_chunk(stream_id: usize, chunk_bits: u64) -> bool {
    let pending = match with_rs(RsRef(stream_id), |s| s.byob_pop_front()).flatten() {
        Some(p) => p,
        None => return false,
    };
    let info = match view_info(pending.view_bits) {
        Some(info) => info,
        None => {
            reject_popped_type_error(pending.promise, "BYOB request view is no longer valid");
            return true;
        }
    };
    let bytes = match read_bytes_from_chunk(chunk_bits) {
        Some(b) => b,
        None => {
            // Shouldn't happen (enqueue validated the chunk); requeue the read.
            with_rs(RsRef(stream_id), |s| s.byob_push_front(pending));
            return false;
        }
    };
    // Popped, the promise and the view are reachable only from this frame
    // while the remainder and the result allocate.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(pending.promise);
    let view = scope.root_nanbox_u64(pending.view_bits);
    let held = state::Held::new(&scope, stream_id);
    let cap = (info.byte_len / info.elem_size) * info.elem_size;
    let mut extent = pending.extent;
    let take = bytes.len().min(cap.saturating_sub(extent.filled));
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), info.data.add(extent.filled), take);
    extent.filled += take;
    if take < bytes.len() {
        let remainder = alloc_uint8array_from_bytes(&bytes[take..]);
        if let Some(s) = rs_rec(RsRef(held.id())).as_deref_mut() {
            if s.state == ReadableState::Readable {
                s.push_chunk(remainder, (bytes.len() - take) as f64);
            }
        }
    }
    drop(info);
    let moved = scope.root_nanbox_f64(retransfer(view.get_nanbox_u64()));
    settle_or_park(&held, &promise, &moved, extent);
    true
}

/// Stream closed: outstanding BYOB reads settle `{ value: <empty view>,
/// done: true }`, the view over their transferred buffer.
pub(super) unsafe fn close_pending_byob(stream_id: usize) {
    let Some(drained) = with_rs(RsRef(stream_id), |s| s.take_byob_pending()) else {
        return;
    };
    // The detached [promise, view, ..] array keeps every entry alive while
    // the buffers transfer.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let drained = scope.root_nanbox_f64(drained);
    for k in 0..drained_len(&drained) {
        let moved = retransfer(drained_pending_at(&drained, k).1);
        let empty = perry_runtime::buffer::view_prefix(moved, 0, moved)
            .map_or_else(|| empty_value(moved.to_bits()), f64::to_bits);
        let result = build_iter_result(empty, true);
        // Read after the allocations: the promise may have moved.
        js_promise_resolve(drained_pending_at(&drained, k).0, f64::from_bits(result));
    }
}

/// Stream errored: outstanding BYOB reads reject with the stored reason.
pub(super) unsafe fn error_pending_byob(stream_id: usize, reason_bits: u64) {
    let Some(drained) = with_rs(RsRef(stream_id), |s| s.take_byob_pending()) else {
        return;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let drained = scope.root_nanbox_f64(drained);
    let reason = scope.root_nanbox_u64(reason_bits);
    for k in 0..drained_len(&drained) {
        js_promise_reject(
            drained_pending_at(&drained, k).0,
            f64::from_bits(reason.get_nanbox_u64()),
        );
    }
}

/// Entry count of a detached BYOB pending array (see
/// `ReadableStreamData::take_byob_pending`).
fn drained_len(drained: &perry_runtime::gc::RuntimeHandle<'_>) -> u32 {
    objects::array_len(drained.get_nanbox_f64()) / 2
}

/// Entry `k`, read through the caller's root: a promise read before an
/// allocation is stale after it.
fn drained_pending_at(
    drained: &perry_runtime::gc::RuntimeHandle<'_>,
    k: u32,
) -> (*mut Promise, u64) {
    let array = drained.get_nanbox_f64();
    (
        state::promise_of(objects::array_get(array, 2 * k)),
        objects::array_get(array, 2 * k + 1).to_bits(),
    )
}
