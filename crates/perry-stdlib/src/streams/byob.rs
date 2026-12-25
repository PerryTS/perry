// ─────────────────────────────────────────────────────────────────────
// ReadableStreamBYOBReader + ReadableByteStreamController.byobRequest
// (#4915 — Web Streams residuals after #237/#1545)
// ─────────────────────────────────────────────────────────────────────
//
// `getReader({ mode: "byob" })` / `new ReadableStreamBYOBReader(stream)`
// mint a reader whose `read(view)` transfers the view's buffer
// (TransferArrayBuffer): the caller's view is detached at call time and the
// pending read and the fulfilled `value` are views of the caller's class over
// the transferred buffer, at the caller's byteOffset. `byobRequest.view` is a
// Uint8Array over the part of it still to be filled. Each answer (`respond`,
// `respondWithNewView`, `enqueue`) transfers again, so a view the source kept
// is detached.

use super::*;
use perry_runtime::buffer::TransferAs;

/// One outstanding `read(view)`: the read promise and an empty view, which
/// names the transferred buffer and the class of the result. `extent` alone
/// says which bytes the read covers.
///
/// Without a promise (null) no `read(view)` waits: its reader was released, or
/// the stream allocated the buffer for a default read ([`park_auto_allocated`]).
pub(super) struct ByobPending {
    pub(super) promise: *mut Promise,
    pub(super) view_bits: u64,
    pub(super) extent: ByobExtent,
}

/// The view's byteOffset, byteLength and buffer byteLength at the read. The
/// source may resize the buffer, or move it (to a worker, say) and answer with
/// a view over the moved bytes: neither changes what the read asked for.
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
    with_rs(RsRef(stream_id), |s| s.byob_read_waits()).unwrap_or(false)
}

/// Like [`has_pending`], or `byobRequest` is there without a `read(view)`: a
/// released reader left it, or it offers an automatically allocated buffer.
fn has_descriptor(stream_id: usize) -> bool {
    with_rs(RsRef(stream_id), |s| !s.byob_pending_is_empty()).unwrap_or(false)
}

/// What a caller-supplied view IS, so the fulfilled value is a view of the
/// same class (node: an Int8Array read yields an Int8Array, a Buffer read a
/// Buffer, a DataView read a DataView).
#[derive(Clone, Copy)]
pub(super) enum ViewClass {
    /// A typed array of this element kind (`typedarray::KIND_*`).
    Typed(u8),
    /// A byte view in buffer storage: its brand (`buffer::buffer_brand`).
    Bytes(perry_runtime::buffer::bytes::Brand),
}

/// A writable window over a pending view: TypedArray (any kind), DataView,
/// or Node Buffer.
struct ViewInfo {
    data: *mut u8,
    // Queue processing can allocate a remainder and invoke stream callbacks.
    // Keep the owner rooted and the address stable for the whole operation.
    _pin: perry_runtime::buffer::bytes::Pinned,
}

pub(super) unsafe fn view_class(view_bits: u64) -> Option<(ViewClass, usize)> {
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
    let addr = raw_pointer_addr(view_bits)?;
    let value = f64::from_bits(JSValue::pointer(addr as *const u8).bits());
    let pin = perry_runtime::buffer::bytes::pin(value).ok()?;
    Some(ViewInfo {
        data: pin.as_mut_ptr(),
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

/// How many bytes a read holds after `queued` bytes are offered to it: whole
/// elements when they make one, and the bytes after them stay queued; else all.
fn fill_target(extent: ByobExtent, queued: usize, elem_size: usize) -> usize {
    let most = extent.filled + queued.min(extent.len - extent.filled);
    let whole = most - most % elem_size;
    if whole > 0 {
        whole
    } else {
        most
    }
}

/// ReadableByteStreamControllerFillPullIntoDescriptorFromQueue: move queued
/// bytes into the buffer of `view` and count them in `extent`.
unsafe fn fill_from_queue(
    held: &state::Held<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    extent: &mut ByobExtent,
) {
    use perry_runtime::buffer::{bytes, view_extent, view_range};
    let queued = with_rs(RsRef(held.id()), |s| s.queue_total_size as usize).unwrap_or(0);
    let elem_size = view_class(view.get_nanbox_u64()).map_or(1, |(_, size)| size);
    let target = fill_target(*extent, queued, elem_size);
    if target == extent.filled {
        return;
    }
    let source = f64::from_bits(view.get_nanbox_u64());
    let Some(info) =
        view_range(source, extent.offset, target, None).and_then(|room| view_info(room.to_bits()))
    else {
        return;
    };
    while extent.filled < target {
        let Some(chunk) = with_rs(RsRef(held.id()), |s| s.pop_chunk()).flatten() else {
            break;
        };
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let chunk = scope.root_nanbox_u64(chunk);
        let source = || f64::from_bits(chunk.get_nanbox_u64());
        let Some((offset, len, _)) = view_extent(source()) else {
            continue;
        };
        let take = len.min(target - extent.filled);
        bytes::no_gc(|scope| {
            if let Ok(src) = bytes::bytes(source(), scope) {
                std::ptr::copy_nonoverlapping(src.as_ptr(), info.data.add(extent.filled), take);
            }
        });
        extent.filled += take;
        if take < len {
            if let Some(rest) = view_range(source(), offset + take, len - take, None) {
                with_rs(RsRef(held.id()), |s| {
                    s.unshift_chunk(rest.to_bits(), (len - take) as f64)
                });
            }
        }
    }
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
    ensure_gc_registered();
    match acquire_reader(RsRef(id), true) {
        Ok(reader) => stream_value(reader.0),
        Err(_) => throw_type_error_with_code(
            "Invalid state: ReadableStream is locked",
            "ERR_INVALID_STATE",
        ),
    }
}

/// `reader.read(view)` — BYOB read into a caller-supplied buffer.
/// Default readers ignore the argument and behave like `read()`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_reader_read_with_view(reader_handle: f64, view: f64) -> *mut Promise {
    // Every step below can allocate: the arguments, the promise, the stream and
    // the transferred view are read back from their roots.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let view = scope.root_nanbox_f64(view);
    let reader = scope.root_nanbox_f64(js_stream_unwrap_handle(reader_handle));
    let promise = scope.root_raw_mut_ptr(js_promise_new());
    let reject = |message: &str, code: &'static str| {
        let err = make_type_error_with_code(message, code);
        js_promise_reject(promise.get_raw_mut_ptr(), f64::from_bits(err));
        promise.get_raw_mut_ptr()
    };
    let reader_ref = ReaderRef(stream_id(reader.get_nanbox_f64()));
    let stream_id = match reader_rec(reader_ref).as_deref() {
        // A default reader's `read()` ignores the argument.
        Some(r) if !r.is_byob => return js_reader_read(reader.get_nanbox_f64()),
        Some(r) if r.locked => r.stream_handle,
        Some(_) => {
            return reject(
                "Invalid state: The reader is not attached to a stream",
                "ERR_INVALID_STATE",
            )
        }
        None => return reject("Invalid reader", "ERR_INVALID_THIS"),
    };
    let held = state::Held::new(&scope, stream_id);
    let view = view.get_nanbox_f64();
    let Some((class, elem_size)) = view_class(view.to_bits()) else {
        let err = super::byte_transfer::not_a_view_error(view, "view");
        js_promise_reject(promise.get_raw_mut_ptr(), err.value());
        return promise.get_raw_mut_ptr();
    };
    // Node checks a zero-length or detached view before the stream's state.
    if live_byte_len(view) == 0 {
        return reject(
            "Invalid state: View or Viewed ArrayBuffer is zero-length or detached",
            "ERR_INVALID_STATE",
        );
    }
    let errored = with_rs(RsRef(held.id()), |s| {
        s.disturbed = true;
        (s.state == ReadableState::Errored).then(|| s.error_value())
    })
    .flatten();
    if let Some(e) = errored {
        js_promise_reject(promise.get_raw_mut_ptr(), f64::from_bits(e));
        return promise.get_raw_mut_ptr();
    }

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
    let source = f64::from_bits(moved.get_nanbox_u64());
    let (offset, len, buffer) = perry_runtime::buffer::view_extent(source).unwrap_or_default();
    let mut extent = ByobExtent {
        offset,
        len,
        buffer,
        filled: 0,
    };
    // A read behind another one waits for it, on a closed stream too: the
    // source's `respond(0)` answers them all.
    if has_descriptor(held.id()) {
        park(&held, &promise, &moved, extent, false);
        maybe_pull(held.id());
        return promise.get_raw_mut_ptr();
    }
    if is_closed(held.id()) {
        let moved = moved.get_nanbox_u64();
        let empty =
            perry_runtime::buffer::view_prefix(f64::from_bits(moved), 0, f64::from_bits(moved))
                .map_or_else(|| alloc_view_of_kind(class, elem_size, &[]), f64::to_bits);
        let result = build_iter_result(empty, true);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
        return promise.get_raw_mut_ptr();
    }

    fill_from_queue(&held, &moved, &mut extent);
    if extent.filled < elem_size {
        let open = with_rs(RsRef(held.id()), |s| s.state == ReadableState::Readable);
        if extent.filled > 0 && open != Some(true) {
            let err = error_partial_read(held.id(), READABLE_CLOSED);
            js_promise_reject(promise.get_raw_mut_ptr(), err.value());
            return promise.get_raw_mut_ptr();
        }
        // No whole element buffered: park the read so the controller's
        // byobRequest / enqueue can service it, then ask the source to pull.
        park(&held, &promise, &moved, extent, false);
        maybe_pull(held.id());
        return promise.get_raw_mut_ptr();
    }
    // ReadableByteStreamControllerHandleQueueDrain: `closed` settles before
    // the read that took the last bytes.
    if is_closed(held.id()) {
        resolve_reader_closed(held.id());
        close_pending(held.id());
    }
    settle(&held, &promise, &moved, extent);
    maybe_pull(held.id());
    promise.get_raw_mut_ptr()
}

/// Resolve the `closed` promise of the stream's reader, if it has one.
pub(super) unsafe fn resolve_reader_closed(stream_id: usize) {
    let reader = with_rs(RsRef(stream_id), |s| s.reader_handle()).flatten();
    if let Some(reader) = reader.and_then(|r| reader_rec(ReaderRef(r))) {
        js_promise_resolve(reader.closed_promise, f64::from_bits(TAG_UNDEFINED));
    }
}

/// Closed with nothing left to read.
fn is_closed(stream_id: usize) -> bool {
    with_rs(RsRef(stream_id), |s| {
        s.state == ReadableState::Closed && s.chunks_empty()
    })
    .unwrap_or(true)
}

/// Queue a read behind the parked ones, or put one back at their head.
unsafe fn park(
    held: &state::Held<'_>,
    promise: &perry_runtime::gc::RuntimeHandle<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    extent: ByobExtent,
    at_head: bool,
) {
    let view = f64::from_bits(view.get_nanbox_u64());
    // Empty and at offset 0, so that no resize puts it out of bounds.
    let view = perry_runtime::buffer::view_range(view, 0, 0, Some(view)).unwrap_or(view);
    let pending = ByobPending {
        promise: promise.get_raw_mut_ptr(),
        view_bits: view.to_bits(),
        extent,
    };
    with_rs(RsRef(held.id()), |s| {
        if at_head {
            s.byob_push_front(pending)
        } else {
            s.byob_push_back(pending)
        }
    });
}

/// ReadableByteStreamControllerPullSteps with an `autoAllocateChunkSize`: a
/// default read of an empty queue gets a buffer, which `byobRequest` offers to
/// the source. The source cannot tell when it is allocated, so that is left to
/// the first look at it. A `close()` is one, and so is a `releaseLock()`: the
/// request outlives the read ([`park_auto_allocated_if_it_fits`]). Throws
/// `RangeError` for a size no buffer can have.
pub(super) unsafe fn park_auto_allocated(stream_id: usize) {
    let size = with_rs(RsRef(stream_id), |s| {
        let wanted = s.auto_allocate > 0.0
            && s.state == ReadableState::Readable
            && s.chunks_empty()
            && s.byob_pending_is_empty();
        if wanted {
            s.auto_allocate
        } else {
            0.0
        }
    });
    let Some(size) = size.filter(|size| *size > 0.0) else {
        return;
    };
    if !super::pull::read_waits(stream_id) {
        return;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let view = perry_runtime::buffer::js_uint8array_new(size);
    let view = scope.root_nanbox_u64(JSValue::pointer(view as *const u8).bits());
    let extent = ByobExtent {
        offset: 0,
        len: size as usize,
        buffer: size as usize,
        filled: 0,
    };
    let no_promise = scope.root_raw_mut_ptr(std::ptr::null_mut::<Promise>());
    park(&held, &no_promise, &view, extent, false);
}

/// [`park_auto_allocated`] for `close()` and `releaseLock()`, which do not
/// throw: without a buffer there is no request, and they go on.
pub(super) unsafe fn park_auto_allocated_if_it_fits(stream_id: usize) {
    // The longest buffer `js_uint8array_new` makes.
    const LONGEST: f64 = i32::MAX as f64;
    if with_rs(RsRef(stream_id), |s| s.auto_allocate <= LONGEST) == Some(true) {
        park_auto_allocated(stream_id);
    }
}

/// The source enqueues a chunk and does not fill the buffer `byobRequest`
/// offers: the request ends, and its view is detached.
pub(super) unsafe fn drop_auto_allocated(held: &state::Held<'_>) {
    let unused = with_rs(RsRef(held.id()), |s| {
        s.auto_allocate > 0.0 && s.byob_head_is_released()
    });
    if unused != Some(true) || parked_filled(held.id()) != 0 {
        return;
    }
    check_parked_buffer(held.id(), 0);
    if let Some(pending) = with_rs(RsRef(held.id()), |s| s.byob_pop_front()).flatten() {
        retransfer(pending.view_bits);
    }
}

/// Controller property `byobRequest` — non-null while a BYOB read is
/// outstanding on this byte stream, or a default read with an
/// `autoAllocateChunkSize`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_controller_byob_request(stream_handle: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, controller_stream_id(stream_handle));
    park_auto_allocated(held.id());
    if parked_view(held.id()).is_none() {
        return f64::from_bits(TAG_NULL);
    }
    byob_request_object(held.id())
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
    // The allocations below can move the stream and its request.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let request = scope.root_nanbox_f64(objects::alloc_slots_object(
        perry_runtime::native_class_ids::WEB_RS_BYOB_REQUEST,
        "ReadableStreamBYOBRequest",
        objects::req::LEN,
    ));
    let id = || (stream.get_nanbox_f64().to_bits() & POINTER_MASK) as usize;
    let at = parked_extent(id());
    let view = parked_view(id()).map_or(f64::from_bits(TAG_NULL), |bits| {
        let view = f64::from_bits(bits);
        perry_runtime::buffer::view_range(view, at.offset + at.filled, at.len - at.filled, None)
            .unwrap_or(view)
    });
    let (stream, request) = (stream.get_nanbox_f64(), request.get_nanbox_f64());
    objects::set_slot(request, objects::req::VIEW, view);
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

/// Throw when the source detached the buffer of the read parked on
/// `stream_id`, or shrank it below the bytes a chunk of `chunk_len` puts there.
pub(super) unsafe fn check_parked_buffer(stream_id: usize, chunk_len: usize) {
    let Some(view_bits) = parked_view(stream_id) else {
        return;
    };
    let message = match perry_runtime::buffer::view_extent(f64::from_bits(view_bits)) {
        None => "Invalid state: Destination ArrayBuffer is detached",
        Some((_, _, buffer_now)) => {
            let extent = parked_extent(stream_id);
            let elem_size = view_class(view_bits).map_or(1, |(_, size)| size);
            if extent.offset + fill_target(extent, chunk_len, elem_size) <= buffer_now {
                return;
            }
            VIEWED_BUFFER_RESIZED
        }
    };
    throw_type_error_with_code(message, "ERR_INVALID_STATE");
}

const VIEWED_BUFFER_DETACHED: &str = "Invalid state: Viewed ArrayBuffer is detached";
const VIEWED_BUFFER_RESIZED: &str = "Invalid state: Viewed ArrayBuffer was resized below the view";
pub(super) const PARTIAL_READ: &str = "Invalid state: Partial read";
const READABLE_CLOSED: &str = "Invalid state: ReadableStream closed";

/// Error a stream that ends inside an element of a read.
pub(super) unsafe fn error_partial_read(
    stream_id: usize,
    message: &str,
) -> perry_runtime::error::CoreError {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let err = stream_type_error_with_code(message, "ERR_INVALID_STATE").root(&scope);
    error_readable_stream(held.id(), err.value().to_bits());
    err.error()
}

/// `ReadableStreamBYOBRequest.prototype.view`: the same Uint8Array until the
/// request is answered, then null.
pub(super) fn byob_request_view(request: f64) -> f64 {
    if state::byob_request_stream(request) == 0 {
        return f64::from_bits(TAG_NULL);
    }
    objects::slot(request, objects::req::VIEW)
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

/// The value of a read that holds at least one element: its whole elements. The
/// bytes after them go back on the queue, which is empty whenever a view was not
/// filled to its last element.
unsafe fn filled_value(
    held: &state::Held<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    ByobExtent { offset, filled, .. }: ByobExtent,
) -> u64 {
    let source = || f64::from_bits(view.get_nanbox_u64());
    let elem_size = view_class(view.get_nanbox_u64()).map_or(1, |(_, size)| size);
    let rest = filled % elem_size;
    if rest > 0 {
        let tail = perry_runtime::buffer::view_range(source(), offset + filled - rest, rest, None)
            .and_then(|tail| read_bytes_from_chunk(tail.to_bits()));
        if let Some(tail) = tail {
            let tail = alloc_uint8array_from_bytes(&tail);
            with_rs(RsRef(held.id()), |s| s.push_chunk(tail, rest as f64));
        }
    }
    perry_runtime::buffer::view_range(source(), offset, filled - rest, Some(source()))
        .map_or_else(|| empty_value(view.get_nanbox_u64()), f64::to_bits)
}

/// Fulfill a popped read with the elements it holds in the buffer of `view`,
/// which the program cannot reach.
unsafe fn settle(
    held: &state::Held<'_>,
    promise: &perry_runtime::gc::RuntimeHandle<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    extent: ByobExtent,
) {
    let value = filled_value(held, view, extent);
    let result = build_iter_result(value, false);
    js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
}

/// ReadableByteStreamControllerRespondInReadableState for a popped read whose
/// buffer holds `extent.filled` bytes: settle it and the reads its trailing
/// bytes fill, or park it again when they make no whole element.
unsafe fn settle_or_park(
    held: &state::Held<'_>,
    promise: &perry_runtime::gc::RuntimeHandle<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    extent: ByobExtent,
) {
    let elem_size = view_class(view.get_nanbox_u64()).map_or(1, |(_, size)| size);
    if promise.get_raw_mut_ptr::<Promise>().is_null() {
        let auto = with_rs(RsRef(held.id()), |s| s.auto_allocate > 0.0);
        if auto == Some(true) {
            enqueue_filled(held, view, extent);
        } else {
            queue_filled(held, view, extent);
            process_pending_using_queue(held, false);
        }
    } else if extent.filled < elem_size {
        park(held, promise, view, extent, true);
    } else {
        settle(held, promise, view, extent);
        process_pending_using_queue(held, false);
    }
    maybe_pull(held.id());
}

/// ReadableByteStreamControllerEnqueueDetachedPullIntoToQueue: the bytes a
/// source put in the view of a released reader go to the queue.
unsafe fn queue_filled(
    held: &state::Held<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    extent: ByobExtent,
) {
    if extent.filled == 0 {
        return;
    }
    let view = f64::from_bits(view.get_nanbox_u64());
    let bytes = perry_runtime::buffer::view_range(view, extent.offset, extent.filled, None)
        .and_then(|filled| read_bytes_from_chunk(filled.to_bits()));
    if let Some(bytes) = bytes {
        let chunk = alloc_uint8array_from_bytes(&bytes);
        with_rs(RsRef(held.id()), |s| {
            s.push_chunk(chunk, bytes.len() as f64)
        });
    }
}

/// With an `autoAllocateChunkSize` every waiting read, a default one too, has a
/// request: the bytes given to the first one are the next chunk for any of them.
unsafe fn enqueue_filled(
    held: &state::Held<'_>,
    view: &perry_runtime::gc::RuntimeHandle<'_>,
    extent: ByobExtent,
) {
    let view = f64::from_bits(view.get_nanbox_u64());
    let chunk = perry_runtime::buffer::view_range(view, extent.offset, extent.filled, None);
    if let Some(chunk) = chunk {
        super::controller::controller_enqueue(controller_value(held.id()), chunk, false);
    }
}

/// ReadableByteStreamControllerReleaseSteps: the parked reads of the released
/// reader reject. The first one's request stays, for the source to answer.
pub(super) unsafe fn release_pending_byob(
    stream_id: usize,
    error: &perry_runtime::gc::RuntimeHandle<'_>,
) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let Some(rejected) = with_rs(RsRef(held.id()), |s| s.release_byob_pending()) else {
        return;
    };
    let rejected = scope.root_nanbox_f64(rejected);
    for k in 0..drained_len(&rejected) {
        let promise = drained_pending_at(&rejected, k).0;
        if !promise.is_null() {
            js_promise_reject(promise, error.get_nanbox_f64());
        }
    }
}

/// ReadableByteStreamControllerProcessPullIntoDescriptorsUsingQueue: serve the
/// parked reads, in order, while the queue has bytes. `detach_head` transfers
/// the first one's buffer, the only one a `byobRequest.view` can expose.
unsafe fn process_pending_using_queue(held: &state::Held<'_>, mut detach_head: bool) {
    while with_rs(RsRef(held.id()), |s| !s.chunks_empty()) == Some(true) {
        let Some(pending) = with_rs(RsRef(held.id()), |s| s.byob_pop_front()).flatten() else {
            return;
        };
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise = scope.root_raw_mut_ptr(pending.promise);
        let view = scope.root_nanbox_u64(pending.view_bits);
        let view = if std::mem::take(&mut detach_head) {
            scope.root_nanbox_f64(retransfer(view.get_nanbox_u64()))
        } else {
            view
        };
        let mut extent = pending.extent;
        fill_from_queue(held, &view, &mut extent);
        let elem_size = view_class(view.get_nanbox_u64()).map_or(1, |(_, size)| size);
        if extent.filled < elem_size {
            park(held, &promise, &view, extent, true);
            return;
        }
        settle(held, &promise, &view, extent);
    }
}

/// Transfer a popped read's buffer once more, so that a `byobRequest.view` the
/// source kept is detached.
unsafe fn retransfer(view_bits: u64) -> f64 {
    let source = f64::from_bits(view_bits);
    perry_runtime::buffer::transfer_view(source, TransferAs::Same).unwrap_or(source)
}

/// `ReadableStreamBYOBRequest.prototype.respond`. `bytesWritten` is Web IDL's
/// `[EnforceRange] unsigned long long`, refused with Node's errors; like Node, a
/// closed stream takes nothing but the number 0.
pub(super) fn byob_request_respond(request: f64, bytes_written: f64) -> f64 {
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let request = scope.root_nanbox_f64(request);
        let argument = scope.root_nanbox_f64(bytes_written);
        let stream = || state::byob_request_stream(request.get_nanbox_f64());
        let closed =
            || with_rs(RsRef(stream()), |s| s.state != ReadableState::Readable).unwrap_or(true);
        throw_if_invalidated(stream());
        if parked_view(stream())
            .is_some_and(|v| perry_runtime::buffer::view_extent(f64::from_bits(v)).is_none())
        {
            throw_type_error_with_code(VIEWED_BUFFER_DETACHED, "ERR_INVALID_STATE");
        }
        let given = JSValue::from_bits(bytes_written.to_bits());
        let n = if closed() && !given.is_number() {
            f64::NAN
        } else {
            perry_runtime::builtins::js_number_coerce(bytes_written)
        };
        // A `valueOf` runs JS, which can answer this request or close the
        // stream: everything below reads the state after it.
        throw_if_invalidated(stream());
        let stream_id = stream();
        let bytes_written = argument.get_nanbox_f64();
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
        if extent.offset + extent.len > buffer_now {
            throw_type_error_with_code(VIEWED_BUFFER_RESIZED, "ERR_INVALID_STATE");
        }
        let closed = closed();
        let valid = if closed { n == 0.0 } else { n >= 1.0 };
        if !valid {
            let message = invalid_value("bytesWritten", bytes_written);
            throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
        }
        if closed {
            close_pending_byob(stream_id, true);
            return f64::from_bits(TAG_UNDEFINED);
        }
        if n > (extent.len - extent.filled) as f64 {
            let message = invalid_value("bytesWritten", bytes_written);
            throw_range_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
        }
        // The buffer moves before the read is taken, so a refusal leaves the
        // request answerable.
        let held = state::Held::new(&scope, stream_id);
        let moved = match super::byte_transfer::transfer_byob_view(f64::from_bits(view_bits)) {
            Ok(moved) => scope.root_nanbox_u64(moved),
            Err(err) => perry_runtime::exception::throw_core(err),
        };
        let Some(pending) = with_rs(RsRef(held.id()), |s| s.byob_pop_front()).flatten() else {
            return f64::from_bits(TAG_UNDEFINED);
        };
        let promise = scope.root_raw_mut_ptr(pending.promise);
        extent.filled += n as usize;
        settle_or_park(&held, &promise, &moved, extent);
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
        if stream_closed != (filled == 0) {
            let message = if stream_closed {
                "Invalid state: View is not zero-length"
            } else {
                "Invalid state: View is zero-length"
            };
            throw_type_error_with_code(message, "ERR_INVALID_STATE");
        }
        // The new view must be the unfilled part of the pending view's region of a buffer of the
        // same byteLength; it is transferred before the read is taken, so a
        // refusal leaves the request answerable.
        let mut extent = parked_extent(stream_id);
        if extent.offset + extent.filled != v_offset
            || extent.buffer != v_buffer
            || filled > extent.len - extent.filled
        {
            let message = invalid_value("view", view);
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
        // An empty view of the read's class, over the buffer the new view brought.
        let view = perry_runtime::buffer::view_range(
            f64::from_bits(moved.get_nanbox_u64()),
            extent.offset,
            0,
            Some(f64::from_bits(class.get_nanbox_u64())),
        )
        .map_or_else(|| empty_value(class.get_nanbox_u64()), f64::to_bits);
        if stream_closed {
            let result = build_iter_result(view, true);
            if !promise.get_raw_mut_ptr::<Promise>().is_null() {
                js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
            }
            close_pending_byob(held.id(), true);
        } else {
            let view = scope.root_nanbox_u64(view);
            extent.filled += filled;
            settle_or_park(&held, &promise, &view, extent);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Node's ERR_INVALID_ARG_VALUE message.
unsafe fn invalid_value(name: &str, value: f64) -> String {
    let received = super::byte_transfer::received(value);
    format!("The argument '{name}' is invalid. Received {received}")
}

/// Controller `enqueue(chunk)` on a byte stream while BYOB reads are parked:
/// the chunk goes through the queue, which serves them in order. Returns true
/// when the chunk was consumed; the caller asks for the next pull.
pub(super) unsafe fn service_pending_with_chunk(stream_id: usize, chunk_bits: u64) -> bool {
    if !has_descriptor(stream_id) {
        return false;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id);
    let chunk = scope.root_nanbox_u64(chunk_bits);
    let released = with_rs(RsRef(held.id()), |s| {
        s.byob_head_is_released().then(|| s.byob_pop_front())
    });
    if let Some(pending) = released.flatten().flatten() {
        let view = scope.root_nanbox_f64(retransfer(pending.view_bits));
        queue_filled(&held, &view, pending.extent);
        if !has_pending(held.id()) {
            return false;
        }
    }
    let chunk_bits = chunk.get_nanbox_u64();
    let size = live_byte_len(f64::from_bits(chunk_bits)) as f64;
    with_rs(RsRef(held.id()), |s| s.push_chunk(chunk_bits, size));
    process_pending_using_queue(&held, true);
    true
}

/// Settle every parked BYOB read as done: with an empty view over its
/// transferred buffer when the stream closed, with undefined (`views` false)
/// when it was cancelled.
pub(super) unsafe fn close_pending_byob(stream_id: usize, views: bool) {
    let Some((drained, extents)) = with_rs(RsRef(stream_id), |s| s.take_byob_pending()) else {
        return;
    };
    // The detached [promise, view, ..] array keeps every entry alive while
    // the buffers transfer.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let drained = scope.root_nanbox_f64(drained);
    for k in 0..drained_len(&drained) {
        let value = if views {
            let moved = retransfer(drained_pending_at(&drained, k).1);
            let offset = extents.get(k as usize).map_or(0, |extent| extent.offset);
            perry_runtime::buffer::view_range(moved, offset, 0, Some(moved))
                .map_or_else(|| empty_value(moved.to_bits()), f64::to_bits)
        } else {
            TAG_UNDEFINED
        };
        let result = build_iter_result(value, true);
        // Read after the allocations: the promise may have moved.
        let promise = drained_pending_at(&drained, k).0;
        if !promise.is_null() {
            js_promise_resolve(promise, f64::from_bits(result));
        }
    }
}

/// Stream errored: outstanding BYOB reads reject with the stored reason.
pub(super) unsafe fn error_pending_byob(stream_id: usize, reason_bits: u64) {
    let Some((drained, _)) = with_rs(RsRef(stream_id), |s| s.take_byob_pending()) else {
        return;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let drained = scope.root_nanbox_f64(drained);
    let reason = scope.root_nanbox_u64(reason_bits);
    for k in 0..drained_len(&drained) {
        let promise = drained_pending_at(&drained, k).0;
        if !promise.is_null() {
            js_promise_reject(promise, f64::from_bits(reason.get_nanbox_u64()));
        }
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
