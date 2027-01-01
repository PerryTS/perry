//! `ReadableStream` construction, `getReader()`, reader acquisition, `locked` and `cancel()`.

use super::{
    AcquireError, JSValue, Promise, ReadableState, RsRef, TAG_FALSE, TAG_TRUE, TAG_UNDEFINED,
    acquire_reader, alloc_readable, alloc_readable_with_strategy, alloc_readable_with_type,
    alloc_uint8array_from_bytes, byob, callback_closure, callback_closures, close_pending,
    ensure_gc_registered, invoke_start, js_promise_new, js_promise_reject, js_promise_rejected,
    js_promise_resolve, js_stream_unwrap_handle, native, objects, pull::settle_read_requests,
    rejected_type_error_with_code, rs_rec, settle_stream_action_promise,
    strategy::size_then_high_water_mark, stream_action_promise, stream_id, stream_object_field,
    stream_value, tee, throw_type_error, throw_type_error_with_code, transform,
    try_call_stream_action, with_rs,
};
use super::{ClosureHeader, state};

/// `new ReadableStream({ start, pull, cancel })` — `start_cb` / `pull_cb`
/// / `cancel_cb` are NaN-boxed `*ClosureHeader` bits (or undefined). The
/// new stream's controller is the stream handle itself; user code calls
/// `controller.enqueue(c)` etc. to drive it.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_new(
    start_bits: f64,
    pull_bits: f64,
    cancel_bits: f64,
    hwm: f64,
) -> f64 {
    js_readable_stream_new_with_source_type(
        start_bits,
        pull_bits,
        cancel_bits,
        hwm,
        f64::from_bits(TAG_UNDEFINED),
    )
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_new_with_source_type(
    start_bits: f64,
    pull_bits: f64,
    cancel_bits: f64,
    hwm: f64,
    source_type: f64,
) -> f64 {
    ensure_gc_registered();
    let id = alloc_readable_with_type(
        callback_closure(start_bits, "source.start"),
        callback_closure(pull_bits, "source.pull"),
        callback_closure(cancel_bits, "source.cancel"),
        hwm,
        value_string_equals(source_type, b"bytes"),
    );
    stream_value(invoke_start(id))
}

/// Runtime registration target for APIs like
/// `fs.promises.FileHandle.readableWebStream()`: create a byte-oriented
/// ReadableStream whose pull callback returns one Uint8Array chunk per call
/// and `undefined` at EOF. Unlike the public constructor path, this does not
/// run an eager initial pull, so file positions are not advanced at stream
/// creation time.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_deferred_byte_source(
    pull_bits: f64,
    cancel_bits: f64,
) -> f64 {
    ensure_gc_registered();
    let id = alloc_readable_with_type(
        0,
        callback_closure(pull_bits, "source.pull"),
        callback_closure(cancel_bits, "source.cancel"),
        1.0,
        true,
    );
    if let Some(s) = rs_rec(RsRef(id)).as_deref_mut() {
        s.started = true;
        s.pull_returns_byte_chunk = true;
    }
    stream_value(id)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_new_with_strategy_and_source_type(
    start_bits: f64,
    pull_bits: f64,
    cancel_bits: f64,
    strategy: f64,
    source_type: f64,
) -> f64 {
    ensure_gc_registered();
    // The strategy getters are JS: the callbacks, the strategy and its size()
    // are rooted across them.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callbacks = [start_bits, pull_bits, cancel_bits].map(|bits| scope.root_nanbox_f64(bits));
    let is_byte_stream = value_string_equals(source_type, b"bytes");
    let (high_water_mark, size) = size_then_high_water_mark(&scope, strategy);
    let size_cb = if is_byte_stream {
        0
    } else {
        size.get_raw_mut_ptr::<ClosureHeader>() as i64
    };
    let [start_cb, pull_cb, cancel_cb] =
        callback_closures(callbacks, ["source.start", "source.pull", "source.cancel"]);
    let id = alloc_readable_with_strategy(
        start_cb,
        pull_cb,
        cancel_cb,
        high_water_mark,
        is_byte_stream,
        size_cb,
    );
    stream_value(invoke_start(id))
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_new_from_source_object(
    source: f64,
    strategy: f64,
) -> f64 {
    from_source_object(source, strategy, state::alloc_rs)
}

pub(super) unsafe fn from_source_object(
    source: f64,
    strategy: f64,
    create: impl FnOnce(super::ReadableStreamData, [i64; 4]) -> RsRef,
) -> f64 {
    // Every field read may run a getter (JS): the source, the strategy and
    // each value already read are rooted across the later reads.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let strategy = scope.root_nanbox_f64(strategy);
    super::strategy::require_object(source.get_nanbox_f64(), "source");
    super::strategy::require_strategy(strategy.get_nanbox_f64(), "strategy");
    ensure_gc_registered();
    let (high_water_mark, size) = size_then_high_water_mark(&scope, strategy.get_nanbox_f64());
    let field =
        |name: &[u8]| scope.root_nanbox_f64(stream_object_field(source.get_nanbox_f64(), name));
    let source_type = stream_object_field(source.get_nanbox_f64(), b"type");
    let is_byte_stream = value_string_equals(source_type, b"bytes");
    let (start, pull, cancel) = (field(b"start"), field(b"pull"), field(b"cancel"));
    let auto_allocate = if is_byte_stream {
        auto_allocate_chunk_size(field(b"autoAllocateChunkSize").get_nanbox_f64())
    } else {
        0.0
    };
    let [start, pull, cancel] = callback_closures(
        [start, pull, cancel],
        ["source.start", "source.pull", "source.cancel"],
    );
    let mut data = super::ReadableStreamData::new(
        super::readable_high_water_mark(high_water_mark, is_byte_stream),
        is_byte_stream,
    );
    data.auto_allocate = auto_allocate;
    let stream = create(
        data,
        [
            start,
            pull,
            cancel,
            if is_byte_stream {
                0
            } else {
                size.get_raw_mut_ptr::<ClosureHeader>() as i64
            },
        ],
    );
    // The receiver of the callbacks; nothing allocated since the birth.
    objects::set_slot(stream.value(), objects::rs::SOURCE, source.get_nanbox_f64());
    stream_value(invoke_start(stream.0))
}

/// The whole part of a size, 0 for undefined. Any finite size from 1 on is
/// accepted, as in Node; a read that allocates one too large is refused.
unsafe fn auto_allocate_chunk_size(value: f64) -> f64 {
    if value.to_bits() == TAG_UNDEFINED {
        return 0.0;
    }
    let size = perry_runtime::builtins::js_number_coerce(value).trunc();
    if !(1.0..f64::INFINITY).contains(&size) {
        let message =
            format!("The property 'source.autoAllocateChunkSize' is invalid. Received {size}");
        throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
    }
    size
}

/// Internal helper: build a single-chunk readable stream from an owned
/// byte buffer. Used by `blob.stream()` and `response.body`.
pub(crate) fn alloc_readable_from_bytes(bytes: Vec<u8>) -> RsRef {
    ensure_gc_registered();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let stream = state::Held::new(&scope, alloc_readable_with_type(0, 0, 0, 0.0, true));
    unsafe {
        let chunk_bits = alloc_uint8array_from_bytes(&bytes);
        if let Some(s) = rs_rec(RsRef(stream.id())).as_deref_mut() {
            s.started = true;
            if !bytes.is_empty() {
                s.push_chunk(chunk_bits, bytes.len() as f64);
            }
            s.is_buffered = true;
            s.state = ReadableState::Closed;
        }
    }
    RsRef(stream.id())
}

/// A byte stream every read of which rejects with `reason`.
pub(crate) fn alloc_errored_readable(reason: f64) -> RsRef {
    ensure_gc_registered();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let id = alloc_readable_with_type(0, 0, 0, 0.0, true);
    if let Some(s) = rs_rec(RsRef(id)).as_deref_mut() {
        s.started = true;
        s.state = ReadableState::Errored;
        s.set_error_value(reason.get_nanbox_f64().to_bits());
    }
    RsRef(id)
}

/// A default (not byte) readable stream that is already closed and empty.
pub(crate) fn alloc_closed_readable() -> RsRef {
    ensure_gc_registered();
    let id = alloc_readable(0, 0, 0, 1.0);
    {
        if let Some(s) = rs_rec(RsRef(id)).as_deref_mut() {
            s.started = true;
            s.state = ReadableState::Closed;
        }
    }
    RsRef(id)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_get_reader(stream_handle: f64) -> f64 {
    js_readable_stream_get_reader_with_options(stream_handle, f64::from_bits(TAG_UNDEFINED))
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_get_reader_with_options(
    stream_handle: f64,
    options: f64,
) -> f64 {
    if super::trace_calls() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        if N.fetch_add(1, Ordering::Relaxed) < 40 {
            eprintln!("[STREAM] get_reader stream={:#x}", stream_handle.to_bits());
        }
    }
    // `options.mode` may be a getter (JS): the stream is rooted across it.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id(js_stream_unwrap_handle(stream_handle)));
    let byob_requested = option_string_equals(options, b"mode", b"byob");
    let id = held.id();
    if byob_requested {
        let is_non_byte_stream = {
            rs_rec(RsRef(id))
                .as_deref()
                .map(|s| !s.is_byte_stream)
                .unwrap_or(false)
        };
        if is_non_byte_stream {
            throw_type_error("ReadableStream BYOB reader requires a byte stream");
        }
    }

    ensure_gc_registered();
    match acquire_reader(RsRef(id), byob_requested) {
        Ok(reader) => reader.value(),
        Err(AcquireError::Locked) => throw_type_error_with_code(
            "Invalid state: ReadableStream is locked",
            "ERR_INVALID_STATE",
        ),
        Err(AcquireError::Missing) => f64::from_bits(TAG_UNDEFINED),
    }
}

pub(super) unsafe fn option_string_equals(options: f64, name: &[u8], expected: &[u8]) -> bool {
    let value =
        perry_runtime::value::js_get_property(options, name.as_ptr() as i64, name.len() as i64);
    value_string_equals(value, expected)
}

pub(super) unsafe fn value_string_equals(value: f64, expected: &[u8]) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_any_string() {
        return false;
    }

    let ptr = perry_runtime::value::js_get_string_pointer_unified(value)
        as *const perry_runtime::StringHeader;
    if !perry_runtime::value::addr_class::is_above_handle_band(ptr as usize) {
        return false;
    }

    let len = (*ptr).byte_len as usize;
    if len != expected.len() {
        return false;
    }

    let data = (ptr as *const u8).add(std::mem::size_of::<perry_runtime::StringHeader>());
    std::slice::from_raw_parts(data, len) == expected
}

pub(super) unsafe fn js_string_value_to_string(value: f64, coerce: bool) -> Option<String> {
    let bytes = js_string_value_bytes(value, coerce)?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The string's bytes in WTF-8: a surrogate without its pair is three bytes.
pub(super) unsafe fn js_string_value_bytes(value: f64, coerce: bool) -> Option<Vec<u8>> {
    let jsval = JSValue::from_bits(value.to_bits());
    if !coerce && !jsval.is_any_string() {
        return None;
    }
    let ptr = if coerce {
        perry_runtime::value::js_jsvalue_to_string(value) as *const perry_runtime::StringHeader
    } else {
        perry_runtime::value::js_get_string_pointer_unified(value)
            as *const perry_runtime::StringHeader
    };
    if !perry_runtime::value::addr_class::is_above_handle_band(ptr as usize) {
        return None;
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<perry_runtime::StringHeader>());
    Some(std::slice::from_raw_parts(data, len).to_vec())
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_locked(stream_handle: f64) -> f64 {
    let id = stream_id(stream_handle);
    let locked = with_rs(RsRef(id), |s| s.reader_handle().is_some()).unwrap_or(false);
    f64::from_bits(if locked { TAG_TRUE } else { TAG_FALSE })
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_readable_stream_cancel(
    stream_handle: f64,
    reason: f64,
) -> *mut Promise {
    js_readable_stream_cancel_inner(stream_handle, reason, false)
}

pub(super) unsafe fn js_readable_stream_cancel_inner(
    stream_handle: f64,
    reason: f64,
    allow_locked: bool,
) -> *mut Promise {
    // The promise's allocation and the JS after it (the writable abort, the
    // source's cancel()) can move the stream, the reason and the source's
    // cancel(): all are rooted before the promise is made and read back.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = state::Held::new(&scope, stream_id(stream_handle));
    let reason_root = scope.root_nanbox_f64(reason);
    let id = held.id();
    let mut locked_reject = false;
    let mut already_closed = false;
    let mut stored_error = None;
    let mut receiver = f64::from_bits(TAG_UNDEFINED);
    let cb = {
        match rs_rec(RsRef(id)).as_deref_mut() {
            Some(s) => {
                if !allow_locked && s.reader_handle().is_some() {
                    locked_reject = true;
                    0
                } else if s.state == ReadableState::Errored {
                    // ReadableStreamCancel step 3: an errored stream answers
                    // with its stored error; the source (whose algorithms the
                    // error cleared) is not consulted.
                    s.disturbed = true;
                    stored_error = Some(s.error_value());
                    0
                } else if s.state == ReadableState::Closed && s.chunks_empty() {
                    // Step 2: nothing to cancel. A BYOB read parked across the
                    // close still belongs to the source's `respond(0)`.
                    s.disturbed = true;
                    already_closed = true;
                    0
                } else {
                    s.canceled = true;
                    s.disturbed = true;
                    s.state = ReadableState::Closed;
                    s.clear_chunks();
                    receiver = s.source();
                    s.cancel_cb()
                }
            }
            None => 0,
        }
    };
    if locked_reject {
        return rejected_type_error_with_code(
            "Invalid state: ReadableStream is locked",
            "ERR_INVALID_STATE",
        );
    }
    if let Some(error) = stored_error {
        return js_promise_rejected(f64::from_bits(error));
    }
    let cb_root = scope.root_raw_mut_ptr(cb as *mut ClosureHeader);
    let receiver = scope.root_nanbox_f64(receiver);
    #[cfg(test)]
    super::pipe_gc::collect_at(super::pipe_gc::Point::PromiseBirth);
    let promise_root = scope.root_raw_mut_ptr(js_promise_new());
    if already_closed {
        js_promise_resolve(
            promise_root.get_raw_mut_ptr(),
            f64::from_bits(TAG_UNDEFINED),
        );
        return promise_root.get_raw_mut_ptr();
    }
    byob::resolve_reader_closed(held.id());
    settle_read_requests(held.id());
    byob::close_pending_byob(held.id(), false);
    native::cancel_native(held.id());
    let tee_cancellation = tee::tee_cancel_branch(
        held.id(),
        promise_root.get_raw_mut_ptr(),
        reason_root.get_nanbox_f64(),
    );
    let mut cancel_action = state::transform_of_readable(RsRef(held.id()))
        .map(|t| scope.root_raw_mut_ptr(transform::source_cancel(t, reason_root.get_nanbox_f64())));
    if cb != 0 {
        let cb = cb_root.get_raw_mut_ptr::<ClosureHeader>() as i64;
        match try_call_stream_action(cb, receiver.get_nanbox_f64(), reason_root.get_nanbox_f64()) {
            Ok(result) => {
                cancel_action = stream_action_promise(result).map(|a| scope.root_raw_mut_ptr(a));
            }
            Err(error) => {
                let error = scope.root_nanbox_u64(error);
                close_pending(held.id());
                js_promise_reject(promise_root.get_raw_mut_ptr(), error.get_nanbox_f64());
                return promise_root.get_raw_mut_ptr();
            }
        }
    }
    // close_pending allocates a result for each pending read and settles it:
    // the promise and the action are read back after it, and the promise
    // once more after its own settle.
    close_pending(held.id());
    if !tee_cancellation {
        settle_stream_action_promise(
            promise_root.get_raw_mut_ptr(),
            cancel_action.map(|action| action.get_raw_mut_ptr::<Promise>()),
        );
    }
    promise_root.get_raw_mut_ptr()
}
