//! node:stream — WHATWG Web-stream interop (`Readable.toWeb`/`fromWeb`, the
//! adapter pumps, and the fallback stub) split out of
//! node_stream_constructors.rs for the 2000-line file-size gate, #1987.
use super::*;
use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
};
use crate::object::{js_object_alloc, js_object_set_field};
use crate::value::JSValue;
use std::sync::atomic::{AtomicPtr, Ordering};

// ─────────────────────────────────────────────────────────────────
// #2521: Web-stream interop. Node exposes static helpers on the
// stream classes for converting between Node streams and WHATWG streams.
// The Web Streams implementation lives in perry-stdlib and registers the
// compact constructor/reader/writer callbacks below during stdlib init.
// Runtime class-specific helpers use those callbacks to bridge data between
// the two stream models; the historical generic functions remain as fallbacks
// for call sites where HIR did not preserve the stream class name.
// ─────────────────────────────────────────────────────────────────

type WebReadableNewFn = unsafe extern "C" fn(f64, f64, f64, f64) -> f64;
type WebReadableEnqueueFn = unsafe extern "C" fn(f64, f64) -> f64;
type WebReadableCloseFn = unsafe extern "C" fn(f64) -> f64;
type WebReadableErrorFn = unsafe extern "C" fn(f64, f64) -> f64;
type WebWritableNewFn = unsafe extern "C" fn(f64, f64, f64, f64, f64) -> f64;
type WebReadableGetReaderFn = unsafe extern "C" fn(f64) -> f64;
type WebReaderReadFn = unsafe extern "C" fn(f64) -> *mut crate::promise::Promise;
type WebReaderCancelFn = unsafe extern "C" fn(f64, f64) -> *mut crate::promise::Promise;
type WebWritableGetWriterFn = unsafe extern "C" fn(f64) -> f64;
type WebWriterWriteFn = unsafe extern "C" fn(f64, f64) -> *mut crate::promise::Promise;
type WebWriterCloseFn = unsafe extern "C" fn(f64) -> *mut crate::promise::Promise;
type WebWriterAbortFn = unsafe extern "C" fn(f64, f64) -> *mut crate::promise::Promise;

static WEB_READABLE_NEW_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_READABLE_ENQUEUE_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_READABLE_CLOSE_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_READABLE_ERROR_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_WRITABLE_NEW_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_READABLE_GET_READER_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_READER_READ_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_READER_CANCEL_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_WRITABLE_GET_WRITER_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_WRITER_WRITE_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_WRITER_CLOSE_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_WRITER_ABORT_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

type WebReadableFromSourceFn = unsafe extern "C" fn(f64, f64) -> f64;
type WebWritableFromSinkFn = unsafe extern "C" fn(f64, f64) -> f64;
type WebCodecFn = unsafe extern "C" fn(f64) -> f64;
type WebTransformFromTransformerFn = unsafe extern "C" fn(f64, f64, f64) -> f64;

static WEB_READABLE_FROM_SOURCE_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_WRITABLE_FROM_SINK_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WEB_COMPRESS: crate::feature_hooks::Hook<WebCodecFn> = crate::feature_hooks::Hook::empty();
static WEB_DECOMPRESS: crate::feature_hooks::Hook<WebCodecFn> = crate::feature_hooks::Hook::empty();
static WEB_TRANSFORM_FROM_TRANSFORMER_PTR: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

/// By-value construction needs the same provider as direct construction.
///
/// # Safety
/// `readable_from_source`, `writable_from_sink` and `transform_from_transformer` must stay
/// callable, on every thread, for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_web_stream_constructors(
    readable_from_source: WebReadableFromSourceFn,
    writable_from_sink: WebWritableFromSinkFn,
    transform_from_transformer: WebTransformFromTransformerFn,
) {
    WEB_READABLE_FROM_SOURCE_PTR.store(readable_from_source as *mut (), Ordering::Release);
    WEB_WRITABLE_FROM_SINK_PTR.store(writable_from_sink as *mut (), Ordering::Release);
    WEB_TRANSFORM_FROM_TRANSFORMER_PTR
        .store(transform_from_transformer as *mut (), Ordering::Release);
}

/// By-value `CompressionStream` / `DecompressionStream` construction. A
/// compression stream needs the codec and both live transform endpoints.
/// Registered by its own stdlib install (`streams-compression`), not with the
/// other Web stream constructors: the constructors reach every codec,
/// including the ~820 KB Brotli encoder, so only a program that can name
/// these classes may link them.
///
/// # Safety
/// `compress` and `decompress` must stay callable, on every thread, for the life of the
/// process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_web_compression_stream_constructors(
    compress: WebCodecFn,
    decompress: WebCodecFn,
) {
    WEB_COMPRESS.set(compress);
    WEB_DECOMPRESS.set(decompress);
}

/// # Safety
/// `readable_new`, `readable_enqueue`, `readable_close`, `readable_error`, `writable_new`,
/// `readable_get_reader`, `reader_read`, `reader_cancel`, `writable_get_writer`,
/// `writer_write`, `writer_close` and `writer_abort` must stay callable, on every thread,
/// for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_node_stream_web_adapter_callbacks(
    readable_new: WebReadableNewFn,
    readable_enqueue: WebReadableEnqueueFn,
    readable_close: WebReadableCloseFn,
    readable_error: WebReadableErrorFn,
    writable_new: WebWritableNewFn,
    readable_get_reader: WebReadableGetReaderFn,
    reader_read: WebReaderReadFn,
    reader_cancel: WebReaderCancelFn,
    writable_get_writer: WebWritableGetWriterFn,
    writer_write: WebWriterWriteFn,
    writer_close: WebWriterCloseFn,
    writer_abort: WebWriterAbortFn,
) {
    WEB_READABLE_NEW_PTR.store(readable_new as *mut (), Ordering::Release);
    WEB_READABLE_ENQUEUE_PTR.store(readable_enqueue as *mut (), Ordering::Release);
    WEB_READABLE_CLOSE_PTR.store(readable_close as *mut (), Ordering::Release);
    WEB_READABLE_ERROR_PTR.store(readable_error as *mut (), Ordering::Release);
    WEB_WRITABLE_NEW_PTR.store(writable_new as *mut (), Ordering::Release);
    WEB_READABLE_GET_READER_PTR.store(readable_get_reader as *mut (), Ordering::Release);
    WEB_READER_READ_PTR.store(reader_read as *mut (), Ordering::Release);
    WEB_READER_CANCEL_PTR.store(reader_cancel as *mut (), Ordering::Release);
    WEB_WRITABLE_GET_WRITER_PTR.store(writable_get_writer as *mut (), Ordering::Release);
    WEB_WRITER_WRITE_PTR.store(writer_write as *mut (), Ordering::Release);
    WEB_WRITER_CLOSE_PTR.store(writer_close as *mut (), Ordering::Release);
    WEB_WRITER_ABORT_PTR.store(writer_abort as *mut (), Ordering::Release);
}

macro_rules! load_web_callback {
    ($slot:expr_2021, $ty:ty) => {{
        let p = $slot.load(Ordering::Acquire);
        if p.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute::<*mut (), $ty>(p) })
        }
    }};
}

/// `new ReadableStream(source, strategy)`, `new WritableStream(sink,
/// strategy)` and `new TransformStream(transformer, writableStrategy,
/// readableStrategy)` for a constructor reached as a value. The defaults are
/// the ones the direct `new ReadableStream(...)` lowering passes
/// (`lower_call/builtin.rs`). `None` when no Web Streams implementation is
/// linked.
pub(crate) unsafe fn construct_web_stream(
    identity: crate::object::BuiltinConstructorIdentity,
    args: &[f64],
) -> Option<f64> {
    use crate::object::BuiltinConstructorIdentity as Id;
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let arg = |index: usize, default: f64| args.get(index).copied().unwrap_or(default);
    match identity {
        Id::ReadableStream => {
            let construct =
                load_web_callback!(WEB_READABLE_FROM_SOURCE_PTR, WebReadableFromSourceFn)?;
            Some(construct(arg(0, undefined), arg(1, undefined)))
        }
        Id::WritableStream => {
            let construct = load_web_callback!(WEB_WRITABLE_FROM_SINK_PTR, WebWritableFromSinkFn)?;
            if JSValue::from_bits(arg(0, undefined).to_bits()).is_null() {
                crate::fs::validate::throw_type_error_with_code(
                    "The \"sink\" argument must be of type object",
                    "ERR_INVALID_ARG_TYPE",
                );
            }
            Some(construct(arg(0, undefined), arg(1, 1.0)))
        }
        Id::CompressionStream => Some(WEB_COMPRESS.get()?(arg(0, undefined))),
        Id::DecompressionStream => Some(WEB_DECOMPRESS.get()?(arg(0, undefined))),
        Id::TransformStream => {
            let construct = load_web_callback!(
                WEB_TRANSFORM_FROM_TRANSFORMER_PTR,
                WebTransformFromTransformerFn
            )?;
            Some(construct(arg(0, undefined), arg(1, 1.0), arg(2, 0.0)))
        }
        _ => None,
    }
}

fn web_readable_new() -> Option<WebReadableNewFn> {
    load_web_callback!(WEB_READABLE_NEW_PTR, WebReadableNewFn)
}

fn web_readable_enqueue() -> Option<WebReadableEnqueueFn> {
    load_web_callback!(WEB_READABLE_ENQUEUE_PTR, WebReadableEnqueueFn)
}

fn web_readable_close() -> Option<WebReadableCloseFn> {
    load_web_callback!(WEB_READABLE_CLOSE_PTR, WebReadableCloseFn)
}

fn web_readable_error() -> Option<WebReadableErrorFn> {
    load_web_callback!(WEB_READABLE_ERROR_PTR, WebReadableErrorFn)
}

fn web_writable_new() -> Option<WebWritableNewFn> {
    load_web_callback!(WEB_WRITABLE_NEW_PTR, WebWritableNewFn)
}

fn web_readable_get_reader() -> Option<WebReadableGetReaderFn> {
    load_web_callback!(WEB_READABLE_GET_READER_PTR, WebReadableGetReaderFn)
}

fn web_reader_read() -> Option<WebReaderReadFn> {
    load_web_callback!(WEB_READER_READ_PTR, WebReaderReadFn)
}

fn web_reader_cancel() -> Option<WebReaderCancelFn> {
    load_web_callback!(WEB_READER_CANCEL_PTR, WebReaderCancelFn)
}

fn web_writable_get_writer() -> Option<WebWritableGetWriterFn> {
    load_web_callback!(WEB_WRITABLE_GET_WRITER_PTR, WebWritableGetWriterFn)
}

fn web_writer_write() -> Option<WebWriterWriteFn> {
    load_web_callback!(WEB_WRITER_WRITE_PTR, WebWriterWriteFn)
}

fn web_writer_close() -> Option<WebWriterCloseFn> {
    load_web_callback!(WEB_WRITER_CLOSE_PTR, WebWriterCloseFn)
}

fn web_writer_abort() -> Option<WebWriterAbortFn> {
    load_web_callback!(WEB_WRITER_ABORT_PTR, WebWriterAbortFn)
}

fn closure_value(closure: *mut ClosureHeader) -> f64 {
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

fn closure_with_stream(info: *const crate::closure::JsFunctionInfo, node_stream: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let node_stream = scope.root_nanbox_f64(node_stream);
    let closure = scope.root_raw_mut_ptr(js_closure_alloc(info, 1));
    closure.with_mut_ptr(|closure| {
        js_closure_set_capture_f64(closure, 0, node_stream.get_nanbox_f64())
    });
    closure.with_mut_ptr(closure_value)
}

fn build_enumerable_object(fields: &[(&[u8], f64)]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let values = fields.iter().map(|(_, value)| *value).collect::<Vec<_>>();
    let values = scope.root_nanbox_f64_slice(&values);
    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, fields.len() as u32));
    let keys = scope.root_raw_mut_ptr(crate::array::js_array_alloc(fields.len() as u32));
    for (idx, (name, _)) in fields.iter().enumerate() {
        let key = scope.root_nanbox_f64(string_value(name));
        keys.set_raw_mut_ptr(
            keys.with_mut_ptr(|keys| crate::array::js_array_push_f64(keys, key.get_nanbox_f64())),
        );
        obj.with_mut_ptr(|obj| {
            js_object_set_field(
                obj,
                idx as u32,
                JSValue::from_bits(values[idx].get_nanbox_u64()),
            )
        });
    }
    obj.with_mut_ptr(|obj| keys.with_mut_ptr(|keys| crate::object::js_object_set_keys(obj, keys)));
    obj.with_const_ptr(|obj: *const u8| box_pointer(obj))
}

fn build_web_read_result(value: f64, done: bool) -> f64 {
    build_enumerable_object(&[(b"done", bool_value(done)), (b"value", value)])
}

fn property_value(value: f64, name: crate::runtime_state_key::NamedStateKey) -> f64 {
    name.read_value(value)
}

fn call_method_no_args(receiver: f64, name: crate::runtime_state_key::NamedStateKey) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    unsafe { name.call_value(receiver.get_nanbox_f64(), std::ptr::null(), 0) }
}

/// The web stream's reader gives up, node's `destroyer(stream, reason)`: without
/// a reason a stream that is not finished gets an AbortError.
fn destroy_foreign_readable(stream: f64, reason: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let reason = scope.root_nanbox_f64(reason);
    if crate::value::js_is_truthy(reason.get_nanbox_f64()) == 0
        && (js_node_stream_is_readable(stream.get_nanbox_f64()).to_bits() == TAG_TRUE
            || js_node_stream_is_writable(stream.get_nanbox_f64()).to_bits() == TAG_TRUE
            || is_open_socket(&stream))
    {
        reason.set_nanbox_f64(crate::event_target::abort::js_abort_error_value());
    }
    release_request_socket(&stream);
    let args = [reason.get_nanbox_f64()];
    unsafe {
        let _ = crate::runtime_state_key!(b"destroy").call_value(
            stream.get_nanbox_f64(),
            args.as_ptr(),
            args.len(),
        );
    }
}

/// A socket, a child's stdout among them, keeps its state in its own payload:
/// its fields say whether a side of it is still open.
fn is_open_socket(stream: &crate::gc::RuntimeHandle<'_>) -> bool {
    let is_true = |name| property_value(stream.get_nanbox_f64(), name).to_bits() == TAG_TRUE;
    crate::node_stream::async_iterator::is_net_socket(stream.get_nanbox_f64())
        && !is_true(crate::runtime_state_key!(b"destroyed"))
        && (is_true(crate::runtime_state_key!(b"readable"))
            || is_true(crate::runtime_state_key!(b"writable")))
}

fn call_stream_callback(callback: f64, err: f64) {
    if !is_callable_value(callback) {
        return;
    }
    let arg = if err.to_bits() == TAG_UNDEFINED {
        f64::from_bits(TAG_NULL)
    } else {
        err
    };
    unsafe {
        let _ = crate::closure::js_native_call_value(
            callback,
            crate::closure::plain_call_receiver(),
            [arg].as_ptr(),
            1,
        );
    }
}

/// An `'error'` listener for the life of the web stream, node's `eos()`: the
/// error reaches the web stream's reader, so it is not an unhandled event.
extern "C" fn web_adapter_ignore_error(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _reason: f64,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

/// Whether the source closed before its end: node's `eos()` then reports
/// ERR_STREAM_PREMATURE_CLOSE, never a normal end.
fn closed_before_end(stream: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let destroyed = property_value(
        stream.get_nanbox_f64(),
        crate::runtime_state_key!(b"destroyed"),
    );
    destroyed.to_bits() == TAG_TRUE
        && property_value(
            stream.get_nanbox_f64(),
            crate::runtime_state_key!(b"readableEnded"),
        )
        .to_bits()
            == TAG_FALSE
}

fn premature_close(reason: &crate::gc::RuntimeHandle<'_>) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    JSValue::from_bits(reason.get_nanbox_u64()).is_pointer() && {
        let expected = scope.root_nanbox_f64(string_value(b"ERR_STREAM_PREMATURE_CLOSE"));
        let code = property_value(reason.get_nanbox_f64(), crate::runtime_state_key!(b"code"));
        crate::string::js_string_equals_value(code, expected.get_nanbox_f64()) != 0
    }
}

/// Error the web stream. A premature close is an AbortError there.
fn error_web_readable(controller: f64, reason: f64) {
    let Some(error) = web_readable_error() else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let controller = scope.root_nanbox_f64(controller);
    let reason = scope.root_nanbox_f64(reason);
    if premature_close(&reason) {
        reason.set_nanbox_f64(crate::event_target::abort::js_abort_error_value());
    }
    unsafe {
        error(controller.get_nanbox_f64(), reason.get_nanbox_f64());
    }
}

fn settle_readable_pull(controller: f64, stream: f64, result: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let controller = scope.root_nanbox_f64(controller);
    let stream = scope.root_nanbox_f64(stream);
    let result = scope.root_nanbox_f64(result);
    let done = scope.root_nanbox_f64(property_value(
        result.get_nanbox_f64(),
        crate::runtime_state_key!(b"done"),
    ));
    if crate::value::js_is_truthy(done.get_nanbox_f64()) != 0 {
        if stream.get_nanbox_u64() != TAG_UNDEFINED && closed_before_end(stream.get_nanbox_f64()) {
            // Born before the controller is read: its allocation can move it.
            let reason = scope.root_nanbox_f64(pipeline_premature_close_error());
            error_web_readable(controller.get_nanbox_f64(), reason.get_nanbox_f64());
            return;
        }
        if let Some(close) = web_readable_close() {
            unsafe {
                close(controller.get_nanbox_f64());
            }
        }
        return;
    }
    if let Some(enqueue) = web_readable_enqueue() {
        let value = scope.root_nanbox_f64(property_value(
            result.get_nanbox_f64(),
            crate::runtime_state_key!(b"value"),
        ));
        if stream.get_nanbox_u64() == TAG_UNDEFINED {
            // undici's `extractBody`: `Buffer.from(value)`, which throws for a
            // value that has no bytes.
            let undefined = f64::from_bits(TAG_UNDEFINED);
            let bytes =
                crate::buffer::js_buffer_from_args(value.get_nanbox_f64(), undefined, undefined);
            value.set_nanbox_f64(box_pointer(bytes as *const u8));
        }
        unsafe {
            enqueue(controller.get_nanbox_f64(), value.get_nanbox_f64());
        }
    }
}

extern "C" fn foreign_readable_pull_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    result: f64,
) -> f64 {
    if !closure.is_null() {
        settle_readable_pull(
            js_closure_get_capture_f64(closure, 0),
            js_closure_get_capture_f64(closure, 1),
            result,
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn foreign_readable_pull_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if !closure.is_null() {
        error_web_readable(js_closure_get_capture_f64(closure, 0), reason);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Pull one chunk through the source's async iterator. An empty buffer is not
/// the end: a socket, a request body or a transform has its next chunk later.
/// Returning the chained promise keeps the Web-stream pull in flight until the
/// source yields, ends, or rejects (#9616), and the iterator keeps the source
/// paused while no pull waits. An `undefined` stream capture is a plain async
/// iterable, whose rejection is the web stream's error unchanged.
extern "C" fn foreign_readable_to_web_pull(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    controller: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let controller = scope.root_nanbox_f64(controller);
    let iterator = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    let next = scope.root_nanbox_f64(call_method_no_args(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(b"next"),
    ));
    if crate::promise::js_value_is_promise(next.get_nanbox_f64()) == 0 {
        settle_readable_pull(
            controller.get_nanbox_f64(),
            stream.get_nanbox_f64(),
            next.get_nanbox_f64(),
        );
        return f64::from_bits(TAG_UNDEFINED);
    }

    let fulfilled = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(foreign_readable_pull_fulfilled, 1; with_declared(1)),
        2,
    ));
    let rejected = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(foreign_readable_pull_rejected, 1; with_declared(1)),
        1,
    ));
    fulfilled.with_mut_ptr(|fulfilled| {
        js_closure_set_capture_f64(fulfilled, 0, controller.get_nanbox_f64());
        js_closure_set_capture_f64(fulfilled, 1, stream.get_nanbox_f64());
    });
    rejected.with_mut_ptr(|rejected| {
        js_closure_set_capture_f64(rejected, 0, controller.get_nanbox_f64())
    });
    let promise = scope
        .root_raw_mut_ptr(crate::value::js_nanbox_get_pointer(next.get_nanbox_f64())
            as *mut crate::promise::Promise);
    let chained = promise.with_mut_ptr(|promise| {
        fulfilled.with_const_ptr(|fulfilled| {
            if stream.get_nanbox_u64() == TAG_UNDEFINED {
                return crate::promise::js_promise_then(promise, fulfilled, std::ptr::null());
            }
            rejected.with_const_ptr(|rejected| {
                crate::promise::js_promise_then(promise, fulfilled, rejected)
            })
        })
    });
    box_pointer(chained as *const u8)
}

extern "C" fn async_iterable_to_web_cancel(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _reason: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    call_method_no_args(
        js_closure_get_capture_f64(closure, 0),
        crate::runtime_state_key!(b"return"),
    )
}

/// The web stream undici's `extractBody` makes of an async iterable: each read
/// takes the next item, so data that arrives later is part of the stream.
/// `None`, before any JS has run, when no Web Streams implementation is linked.
pub fn async_iterable_to_web(iterable: f64) -> Option<f64> {
    let readable_new = web_readable_new()?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterable = scope.root_nanbox_f64(iterable);
    let symbol = crate::symbol::well_known_symbol("asyncIterator");
    let symbol = f64::from_bits(JSValue::pointer(symbol as *const u8).bits());
    let method =
        unsafe { crate::symbol::js_object_get_symbol_property(iterable.get_nanbox_f64(), symbol) };
    let iterator = scope.root_nanbox_f64(unsafe {
        crate::closure::js_native_call_value(
            method,
            crate::closure::JsThis::from_f64(iterable.get_nanbox_f64()),
            std::ptr::null(),
            0,
        )
    });
    let pull = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(foreign_readable_to_web_pull, 1; with_declared(1)),
        2,
    ));
    let cancel = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(async_iterable_to_web_cancel, 1; with_declared(1)),
        1,
    ));
    pull.with_mut_ptr(|pull| {
        js_closure_set_capture_f64(pull, 0, iterator.get_nanbox_f64());
        js_closure_set_capture_f64(pull, 1, f64::from_bits(TAG_UNDEFINED));
    });
    cancel.with_mut_ptr(|cancel| js_closure_set_capture_f64(cancel, 0, iterator.get_nanbox_f64()));
    Some(pull.with_mut_ptr(|pull| {
        cancel.with_mut_ptr(|cancel| unsafe {
            readable_new(
                f64::from_bits(TAG_UNDEFINED),
                closure_value(pull),
                closure_value(cancel),
                0.0,
            )
        })
    }))
}

extern "C" fn foreign_readable_to_web_cancel(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if closure.is_null() {
        return resolved_promise(f64::from_bits(TAG_UNDEFINED));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    let reason = scope.root_nanbox_f64(reason);
    let returned = scope.root_nanbox_f64(call_method_no_args(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(b"return"),
    ));
    destroy_foreign_readable(stream.get_nanbox_f64(), reason.get_nanbox_f64());
    returned.get_nanbox_f64()
}

/// `cancel(reason)` destroys the source with the reason, and its `_destroy`
/// closes what it reads. The iterator keeps its listeners until the source has
/// closed.
extern "C" fn node_to_web_readable_cancel(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if !closure.is_null() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
        let reason = scope.root_nanbox_f64(reason);
        destroy_foreign_readable(stream.get_nanbox_f64(), reason.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// The cancel function of either adapter: a foreign source's iterator is
/// closed first, since it may own the resource behind the stream.
fn cancel_info(node_stream: f64) -> *const crate::closure::JsFunctionInfo {
    if async_iterator::is_foreign_readable(node_stream) {
        crate::fn_info!(foreign_readable_to_web_cancel, 1; with_declared(1))
    } else {
        crate::fn_info!(node_to_web_readable_cancel, 1; with_declared(1))
    }
}

/// `node_stream`'s async iterator for a web stream over it.
fn adapter_iterator(node_stream: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let node_stream = scope.root_nanbox_f64(node_stream);
    let iterator = scope.root_nanbox_f64(async_iterator::build_readable_async_iterator(
        node_stream.get_nanbox_f64(),
        true,
    ));
    if !async_iterator::is_foreign_readable(node_stream.get_nanbox_f64()) {
        let ignore = scope.root_raw_mut_ptr(js_closure_alloc(
            crate::fn_info!(web_adapter_ignore_error, 1; with_declared(1)),
            0,
        ));
        let event = scope.root_nanbox_f64(string_value(b"error"));
        let args = [event.get_nanbox_f64(), ignore.with_mut_ptr(closure_value)];
        unsafe {
            crate::runtime_state_key!(b"on").call_value(
                node_stream.get_nanbox_f64(),
                args.as_ptr(),
                args.len(),
            );
        }
    }
    iterator.get_nanbox_f64()
}

fn node_readable_to_web(node_stream: f64) -> Option<f64> {
    let readable_new = web_readable_new()?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let node_stream = scope.root_nanbox_f64(node_stream);
    let iterator = scope.root_nanbox_f64(adapter_iterator(node_stream.get_nanbox_f64()));
    let pull = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(foreign_readable_to_web_pull, 1; with_declared(1)),
        2,
    ));
    let cancel = scope.root_raw_mut_ptr(js_closure_alloc(
        cancel_info(node_stream.get_nanbox_f64()),
        2,
    ));
    for closure in [&pull, &cancel] {
        closure.with_mut_ptr(|closure| {
            js_closure_set_capture_f64(closure, 0, iterator.get_nanbox_f64());
            js_closure_set_capture_f64(closure, 1, node_stream.get_nanbox_f64());
        });
    }
    Some(pull.with_mut_ptr(|pull| {
        cancel.with_mut_ptr(|cancel| unsafe {
            readable_new(
                f64::from_bits(TAG_UNDEFINED),
                closure_value(pull),
                closure_value(cancel),
                1.0,
            )
        })
    }))
}

extern "C" fn fallback_foreign_reader_read(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return resolved_promise(build_web_read_result(f64::from_bits(TAG_UNDEFINED), true));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let next = scope.root_nanbox_f64(call_method_no_args(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(b"next"),
    ));
    if crate::promise::js_value_is_promise(next.get_nanbox_f64()) == 0 {
        return resolved_promise(web_read_result_of(next.get_nanbox_f64()));
    }
    let reaction = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(fallback_read_result, 1; with_declared(1)),
        0,
    ));
    let next = scope
        .root_raw_mut_ptr(crate::value::js_nanbox_get_pointer(next.get_nanbox_f64())
            as *mut crate::promise::Promise);
    let read = next.with_mut_ptr(|next| {
        reaction.with_const_ptr(|reaction| {
            crate::promise::js_promise_then(next, reaction, std::ptr::null())
        })
    });
    box_pointer(read as *const u8)
}

extern "C" fn fallback_read_result(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    result: f64,
) -> f64 {
    web_read_result_of(result)
}

/// An iterator's `{ value, done }` as a reader's `{ done, value }`.
fn web_read_result_of(result: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(result);
    let done = property_value(result.get_nanbox_f64(), crate::runtime_state_key!(b"done"));
    let done = crate::value::js_is_truthy(done) != 0;
    let value = property_value(result.get_nanbox_f64(), crate::runtime_state_key!(b"value"));
    build_web_read_result(value, done)
}

extern "C" fn fallback_foreign_get_reader(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    let read = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(fallback_foreign_reader_read, 0; with_declared(0)),
        1,
    ));
    read.with_mut_ptr(|read| js_closure_set_capture_f64(read, 0, iterator.get_nanbox_f64()));
    let cancel = scope.root_raw_mut_ptr(js_closure_alloc(cancel_info(stream.get_nanbox_f64()), 2));
    cancel.with_mut_ptr(|cancel| {
        js_closure_set_capture_f64(cancel, 0, iterator.get_nanbox_f64());
        js_closure_set_capture_f64(cancel, 1, stream.get_nanbox_f64());
    });
    read.with_mut_ptr(|read| {
        cancel.with_mut_ptr(|cancel| {
            build_enumerable_object(&[
                (b"read", closure_value(read)),
                (b"cancel", closure_value(cancel)),
            ])
        })
    })
}

fn fallback_node_readable_to_web(node_stream: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let node_stream = scope.root_nanbox_f64(node_stream);
    let iterator = scope.root_nanbox_f64(adapter_iterator(node_stream.get_nanbox_f64()));
    let get_reader = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(fallback_foreign_get_reader, 0; with_declared(0)),
        2,
    ));
    get_reader.with_mut_ptr(|get_reader| {
        js_closure_set_capture_f64(get_reader, 0, iterator.get_nanbox_f64());
        js_closure_set_capture_f64(get_reader, 1, node_stream.get_nanbox_f64());
    });
    let cancel = scope.root_raw_mut_ptr(js_closure_alloc(
        cancel_info(node_stream.get_nanbox_f64()),
        2,
    ));
    cancel.with_mut_ptr(|cancel| {
        js_closure_set_capture_f64(cancel, 0, iterator.get_nanbox_f64());
        js_closure_set_capture_f64(cancel, 1, node_stream.get_nanbox_f64());
    });
    get_reader.with_mut_ptr(|get_reader| {
        cancel.with_mut_ptr(|cancel| {
            build_enumerable_object(&[
                (b"getReader", closure_value(get_reader)),
                (b"cancel", closure_value(cancel)),
            ])
        })
    })
}

// What the closures of one `Writable.toWeb` share, a GC array.
const TO_WEB_STREAM: u32 = 0;
const TO_WEB_CONTROLLER: u32 = 1;
/// The promise of a write that waits for `'drain'`.
const TO_WEB_DRAIN: u32 = 2;
/// The promise of `close()`, which waits for the stream to be done.
const TO_WEB_CLOSED: u32 = 3;

fn to_web_state<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    closure: *const ClosureHeader,
) -> crate::gc::RuntimeHandle<'s> {
    scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0))
}

/// A new promise in `slot`, for the sink to answer with.
fn to_web_promise(state: &crate::gc::RuntimeHandle<'_>, slot: u32) -> f64 {
    let promise = box_pointer(crate::promise::js_promise_new() as *const u8);
    rooted_array_set(state, slot, promise);
    promise
}

/// Settle the promise in `slot`, if there is one, and forget it.
fn settle_to_web(state: &crate::gc::RuntimeHandle<'_>, slot: u32, error: Option<f64>) -> bool {
    let promise = rooted_array_at(state, slot);
    if promise.to_bits() == TAG_UNDEFINED {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(promise);
    let error = error.map(|error| scope.root_nanbox_f64(error));
    rooted_array_set(state, slot, f64::from_bits(TAG_UNDEFINED));
    let promise = crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64())
        as *mut crate::promise::Promise;
    match error {
        Some(error) => crate::promise::js_promise_reject(promise, error.get_nanbox_f64()),
        None => crate::promise::js_promise_resolve(promise, f64::from_bits(TAG_UNDEFINED)),
    }
    true
}

extern "C" fn node_to_web_writable_start(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    controller: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    rooted_array_set(
        &to_web_state(&scope, closure),
        TO_WEB_CONTROLLER,
        controller,
    );
    f64::from_bits(TAG_UNDEFINED)
}

/// Throws what the `write()` of the stream throws, which fails the web stream.
extern "C" fn node_to_web_writable_write(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = to_web_state(&scope, closure);
    let chunk = scope.root_nanbox_f64(chunk);
    let stream = || rooted_array_at(&state, TO_WEB_STREAM);
    let object_mode = property_value(stream(), crate::runtime_state_key!(b"writableObjectMode"));
    let raw = raw_ptr_from_value(chunk.get_nanbox_f64());
    if crate::value::js_is_truthy(object_mode) == 0
        && JSValue::from_bits(chunk.get_nanbox_u64()).is_pointer()
        && crate::buffer::is_any_array_buffer(raw)
    {
        let bytes = crate::buffer::js_uint8array_new(chunk.get_nanbox_f64());
        chunk.set_nanbox_f64(box_pointer(bytes as *const u8));
    }
    let args = [chunk.get_nanbox_f64()];
    let more = unsafe {
        crate::runtime_state_key!(b"write").call_value(stream(), args.as_ptr(), args.len())
    };
    let need_drain = property_value(stream(), crate::runtime_state_key!(b"writableNeedDrain"));
    if crate::value::js_is_truthy(more) != 0 || crate::value::js_is_truthy(need_drain) == 0 {
        return f64::from_bits(TAG_UNDEFINED);
    }
    to_web_promise(&state, TO_WEB_DRAIN)
}

extern "C" fn node_to_web_writable_drained(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    settle_to_web(&to_web_state(&scope, closure), TO_WEB_DRAIN, None);
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn node_to_web_writable_close(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = to_web_state(&scope, closure);
    let stream = || rooted_array_at(&state, TO_WEB_STREAM);
    let ended = property_value(stream(), crate::runtime_state_key!(b"writableEnded"));
    if crate::value::js_is_truthy(ended) != 0 {
        rooted_array_set(&state, TO_WEB_CONTROLLER, f64::from_bits(TAG_UNDEFINED));
        return f64::from_bits(TAG_UNDEFINED);
    }
    let closed = scope.root_nanbox_f64(to_web_promise(&state, TO_WEB_CLOSED));
    call_method_no_args(stream(), crate::runtime_state_key!(b"end"));
    closed.get_nanbox_f64()
}

extern "C" fn node_to_web_writable_abort(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = to_web_state(&scope, closure);
    destroy_foreign_readable(rooted_array_at(&state, TO_WEB_STREAM), reason);
    f64::from_bits(TAG_UNDEFINED)
}

/// The stream is done, or it failed: so are the write and the `close()` that
/// wait for it, and a web stream that was still open.
extern "C" fn node_to_web_writable_done(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = to_web_state(&scope, closure);
    let failed = !matches!(error.to_bits(), TAG_UNDEFINED | TAG_NULL);
    let error = scope.root_nanbox_f64(error);
    if !failed {
        if settle_to_web(&state, TO_WEB_CLOSED, None) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        error.set_nanbox_f64(crate::event_target::abort::js_abort_error_value());
    } else if premature_close(&error) {
        error.set_nanbox_f64(crate::event_target::abort::js_abort_error_value());
    }
    settle_to_web(&state, TO_WEB_DRAIN, Some(error.get_nanbox_f64()));
    settle_to_web(&state, TO_WEB_CLOSED, Some(error.get_nanbox_f64()));
    let controller = scope.root_nanbox_f64(rooted_array_at(&state, TO_WEB_CONTROLLER));
    rooted_array_set(&state, TO_WEB_CONTROLLER, f64::from_bits(TAG_UNDEFINED));
    if controller.get_nanbox_u64() != TAG_UNDEFINED {
        let args = [error.get_nanbox_f64()];
        unsafe {
            crate::runtime_state_key!(b"error").call_value(
                controller.get_nanbox_f64(),
                args.as_ptr(),
                args.len(),
            )
        };
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `size(chunk)` of the web stream over a byte stream.
extern "C" fn node_to_web_chunk_size(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(chunk);
    // A named read answers nothing for a primitive string.
    if JSValue::from_bits(chunk.get_nanbox_u64()).is_any_string() {
        return crate::value::js_value_length_f64(chunk.get_nanbox_f64());
    }
    if !matches!(chunk.get_nanbox_u64(), TAG_UNDEFINED | TAG_NULL) {
        for key in [
            crate::runtime_state_key!(b"byteLength"),
            crate::runtime_state_key!(b"length"),
        ] {
            let size = property_value(chunk.get_nanbox_f64(), key);
            if !matches!(size.to_bits(), TAG_UNDEFINED | TAG_NULL) {
                return size;
            }
        }
    }
    1.0
}

/// `Writable.toWeb` of any stream with `write` and `on`, through its public
/// methods as in node: a socket, an HTTP message or one of node:stream.
fn node_writable_to_web(node_stream: f64) -> Option<f64> {
    let writable_new = web_writable_new()?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(node_stream);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    if !eos::is_writable(&stream).unwrap_or(false) {
        let writable = unsafe { writable_new(undefined, undefined, undefined, undefined, 1.0) };
        let writable = scope.root_nanbox_f64(writable);
        let closed = call_method_no_args(
            writable.get_nanbox_f64(),
            crate::runtime_state_key!(b"close"),
        );
        if crate::promise::js_value_is_promise(closed) != 0 {
            crate::promise::js_promise_mark_internally_handled(
                crate::value::js_nanbox_get_pointer(closed) as *mut _,
            );
        }
        return Some(writable.get_nanbox_f64());
    }
    let state = rooted_empty_array(&scope);
    rooted_array_push(&state, stream.get_nanbox_f64());
    for _ in TO_WEB_CONTROLLER..=TO_WEB_CLOSED {
        rooted_array_push(&state, undefined);
    }
    let done = rooted_closure(
        &scope,
        crate::fn_info!(node_to_web_writable_done, 1; with_declared(1)),
        &[&state],
    );
    eos::eos(&stream, &eos::EosOptions::ALL, None, &done);
    let drained = rooted_closure(
        &scope,
        crate::fn_info!(node_to_web_writable_drained, 0; with_declared(0)),
        &[&state],
    );
    destination_listener(
        stream.get_nanbox_f64(),
        b"drain",
        drained.get_nanbox_f64(),
        false,
    );
    let start = rooted_closure(
        &scope,
        crate::fn_info!(node_to_web_writable_start, 1; with_declared(1)),
        &[&state],
    );
    let write = rooted_closure(
        &scope,
        crate::fn_info!(node_to_web_writable_write, 1; with_declared(1)),
        &[&state],
    );
    let close = rooted_closure(
        &scope,
        crate::fn_info!(node_to_web_writable_close, 0; with_declared(0)),
        &[&state],
    );
    let abort = rooted_closure(
        &scope,
        crate::fn_info!(node_to_web_writable_abort, 1; with_declared(1)),
        &[&state],
    );
    let mark = property_value(
        stream.get_nanbox_f64(),
        crate::runtime_state_key!(b"writableHighWaterMark"),
    );
    let mark = if JSValue::from_bits(mark.to_bits()).is_number() {
        mark
    } else {
        1.0
    };
    let object_mode = property_value(
        stream.get_nanbox_f64(),
        crate::runtime_state_key!(b"writableObjectMode"),
    );
    let strategy = if crate::value::js_is_truthy(object_mode) != 0 {
        mark
    } else {
        let size = rooted_closure(
            &scope,
            crate::fn_info!(node_to_web_chunk_size, 1; with_declared(1)),
            &[],
        );
        build_enumerable_object(&[(b"highWaterMark", mark), (b"size", size.get_nanbox_f64())])
    };
    Some(unsafe {
        writable_new(
            start.get_nanbox_f64(),
            write.get_nanbox_f64(),
            close.get_nanbox_f64(),
            abort.get_nanbox_f64(),
            strategy,
        )
    })
}

extern "C" fn fallback_web_writer_write(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    if !closure.is_null() {
        let node_stream = js_closure_get_capture_f64(closure, 0);
        let _ = write_writable_chunk(
            node_stream,
            chunk,
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(TAG_UNDEFINED),
        );
    }
    resolved_promise(f64::from_bits(TAG_UNDEFINED))
}

extern "C" fn fallback_web_writer_close(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if !closure.is_null() {
        finish_stream_with_args(
            js_closure_get_capture_f64(closure, 0),
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(TAG_UNDEFINED),
        );
    }
    resolved_promise(f64::from_bits(TAG_UNDEFINED))
}

extern "C" fn fallback_web_writer_abort(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if !closure.is_null() {
        destroy_stream(js_closure_get_capture_f64(closure, 0), reason);
    }
    resolved_promise(f64::from_bits(TAG_UNDEFINED))
}

extern "C" fn fallback_web_writable_get_writer(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let node_stream = js_closure_get_capture_f64(closure, 0);
    build_enumerable_object(&[
        (
            b"write",
            closure_with_stream(
                crate::fn_info!(fallback_web_writer_write, 1; with_declared(1)),
                node_stream,
            ),
        ),
        (
            b"close",
            closure_with_stream(
                crate::fn_info!(fallback_web_writer_close, 0; with_declared(0)),
                node_stream,
            ),
        ),
        (
            b"abort",
            closure_with_stream(
                crate::fn_info!(fallback_web_writer_abort, 1; with_declared(1)),
                node_stream,
            ),
        ),
    ])
}

fn fallback_node_writable_to_web(node_stream: f64) -> f64 {
    build_enumerable_object(&[
        (
            b"getWriter",
            closure_with_stream(
                crate::fn_info!(fallback_web_writable_get_writer, 0; with_declared(0)),
                node_stream,
            ),
        ),
        (
            b"abort",
            closure_with_stream(
                crate::fn_info!(fallback_web_writer_abort, 1; with_declared(1)),
                node_stream,
            ),
        ),
    ])
}

// `Readable.toWeb` read as a value (`stream.Readable.toWeb(s)` through a
// `require("node:stream")` namespace, `const f = Readable.toWeb`) is the same
// function as the direct call: a real `ReadableStream` when the web-streams
// adapter is linked, the stub only when it is not. The stub has no `tee` and no async
// iterator, which Next.js's `nodeReadableToWebReadableStream(...).tee()` / `for await`
// over the prelude need.
pub(crate) fn js_node_stream_readable_to_web_method_value(node_stream: f64) -> f64 {
    js_node_stream_readable_to_web(node_stream)
}

pub(crate) fn js_node_stream_writable_to_web_method_value(node_stream: f64) -> f64 {
    js_node_stream_writable_to_web(node_stream)
}

pub(crate) fn js_node_stream_duplex_to_web_method_value(node_stream: f64) -> f64 {
    js_node_stream_duplex_to_web(node_stream)
}

fn web_pair_object(readable: f64, writable: f64) -> f64 {
    build_enumerable_object(&[(b"readable", readable), (b"writable", writable)])
}

/// Read `web_stream` into `node_stream`. The reader, if the operand has one.
fn install_web_readable_adapter(node_stream: f64, web_stream: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(node_stream);
    let get_reader = web_readable_get_reader()?;
    let reader = unsafe { get_reader(web_stream) };
    if reader.to_bits() == TAG_UNDEFINED {
        return None;
    }
    let reader = scope.root_nanbox_f64(reader);
    let read = js_closure_alloc(
        crate::fn_info!(web_to_node_readable_read, 1; with_declared(1)),
        2,
    );
    js_closure_set_capture_f64(read, 0, stream.get_nanbox_f64());
    js_closure_set_capture_f64(read, 1, reader.get_nanbox_f64());
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_read_key(),
        closure_value(read),
    );
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_default_read_error_key(),
        f64::from_bits(TAG_FALSE),
    );
    Some(reader.get_nanbox_f64())
}

extern "C" fn web_to_node_readable_read(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _size: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let node_stream = js_closure_get_capture_f64(closure, 0);
    let reader = js_closure_get_capture_f64(closure, 1);
    read_web_chunk(node_stream, reader);
    f64::from_bits(TAG_UNDEFINED)
}

/// One chunk for one `_read`: the stream asks again when it wants more.
fn read_web_chunk(node_stream: f64, reader: f64) {
    if stream_destroyed(node_stream) || stream_hidden_ended(node_stream) {
        return;
    }
    let Some(read) = web_reader_read() else {
        return;
    };
    // Each step can collect, and the stream is needed to the end.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(node_stream);
    let promise = scope.root_raw_mut_ptr(unsafe { read(reader) });
    if promise.with_mut_ptr(|promise: *mut crate::promise::Promise| promise.is_null()) {
        return;
    }
    let settled = |info| rooted_closure(&scope, info, &[&stream]);
    let fulfilled =
        settled(crate::fn_info!(web_to_node_readable_read_fulfilled, 1; with_declared(1)));
    let rejected =
        settled(crate::fn_info!(web_to_node_readable_read_rejected, 1; with_declared(1)));
    let closure =
        |handle: &RuntimeHandle<'_>| raw_ptr_from_value(handle.get_nanbox_f64()) as *mut _;
    promise.with_mut_ptr(|promise| {
        crate::promise::js_promise_attach_handlers(promise, closure(&fulfilled), closure(&rejected))
    });
}

extern "C" fn web_to_node_readable_read_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    result: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let node_stream = js_closure_get_capture_f64(closure, 0);
    let done = property_value(result, crate::runtime_state_key!(b"done"));
    if crate::value::js_is_truthy(done) != 0 {
        let _ = push_chunk(node_stream, f64::from_bits(TAG_NULL));
        return f64::from_bits(TAG_UNDEFINED);
    }
    let value = property_value(result, crate::runtime_state_key!(b"value"));
    let _ = push_chunk(node_stream, value);
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn web_to_node_readable_read_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if !closure.is_null() {
        let node_stream = js_closure_get_capture_f64(closure, 0);
        destroy_stream(node_stream, reason);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Write `node_stream` into `web_stream`. The writer, if the operand has one.
fn install_web_writable_adapter(node_stream: f64, web_stream: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(node_stream);
    let get_writer = web_writable_get_writer()?;
    let writer = unsafe { get_writer(web_stream) };
    if writer.to_bits() == TAG_UNDEFINED {
        return None;
    }
    let writer = scope.root_nanbox_f64(writer);
    let hook = |info| rooted_closure(&scope, info, &[&writer]);
    let write = hook(crate::fn_info!(web_to_node_writable_write, 3; with_declared(3)));
    let final_cb = hook(crate::fn_info!(web_to_node_writable_final, 1; with_declared(1)));
    let node_stream = stream.get_nanbox_f64();
    set_hidden_value(node_stream, hidden_write_key(), write.get_nanbox_f64());
    let node_stream = stream.get_nanbox_f64();
    set_hidden_value(
        node_stream,
        hidden_writable_final_key(),
        final_cb.get_nanbox_f64(),
    );
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_writable_final_invoked_key(),
        f64::from_bits(TAG_FALSE),
    );
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_writable_final_pending_key(),
        f64::from_bits(TAG_FALSE),
    );
    Some(writer.get_nanbox_f64())
}

extern "C" fn web_to_node_writable_write(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
    _encoding: f64,
    callback: f64,
) -> f64 {
    if closure.is_null() {
        call_stream_callback(callback, f64::from_bits(TAG_UNDEFINED));
        return f64::from_bits(TAG_UNDEFINED);
    }
    let writer = js_closure_get_capture_f64(closure, 0);
    if let Some(write) = web_writer_write() {
        let promise = unsafe { write(writer, chunk) };
        attach_web_writable_callback(promise, callback, f64::from_bits(TAG_UNDEFINED));
    } else {
        call_stream_callback(callback, f64::from_bits(TAG_UNDEFINED));
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn web_to_node_writable_final(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    if closure.is_null() {
        call_stream_callback(callback, f64::from_bits(TAG_UNDEFINED));
        return f64::from_bits(TAG_UNDEFINED);
    }
    let writer = js_closure_get_capture_f64(closure, 0);
    if let Some(close) = web_writer_close() {
        let promise = unsafe { close(writer) };
        attach_web_writable_callback(promise, callback, f64::from_bits(TAG_UNDEFINED));
    } else {
        call_stream_callback(callback, f64::from_bits(TAG_UNDEFINED));
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `_destroy` of a `fromWeb` stream: end the web streams under it, and
/// answer with the error it got, whatever they say.
extern "C" fn web_to_node_destroy(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
    callback: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [writer, reader] =
        [0, 1].map(|slot| scope.root_nanbox_f64(js_closure_get_capture_f64(closure, slot)));
    let err = scope.root_nanbox_f64(err);
    let callback = scope.root_nanbox_f64(callback);
    let given = |side: &RuntimeHandle<'_>| side.get_nanbox_u64() != TAG_UNDEFINED;
    let no_error = matches!(err.get_nanbox_u64(), TAG_NULL | TAG_UNDEFINED);
    let promise = |promise: *mut crate::promise::Promise| {
        scope.root_nanbox_f64(if promise.is_null() {
            f64::from_bits(TAG_UNDEFINED)
        } else {
            box_pointer(promise as *const u8)
        })
    };
    let ended = given(&writer).then(|| unsafe {
        // A writable alone ends as if it had finished; half of a pair aborts.
        match (web_writer_close(), web_writer_abort()) {
            (Some(close), _) if no_error && !given(&reader) => close(writer.get_nanbox_f64()),
            (_, Some(abort)) => abort(writer.get_nanbox_f64(), err.get_nanbox_f64()),
            _ => std::ptr::null_mut(),
        }
    });
    let ended = promise(ended.unwrap_or(std::ptr::null_mut()));
    let cancelled = given(&reader).then(|| match web_reader_cancel() {
        Some(cancel) => unsafe { cancel(reader.get_nanbox_f64(), err.get_nanbox_f64()) },
        None => std::ptr::null_mut(),
    });
    let cancelled = promise(cancelled.unwrap_or(std::ptr::null_mut()));
    after_web_end(&[&ended, &cancelled], &callback, &err);
    f64::from_bits(TAG_UNDEFINED)
}

/// Call `callback(err)` once every promise of `waits` settled.
fn after_web_end(
    waits: &[&RuntimeHandle<'_>],
    callback: &RuntimeHandle<'_>,
    err: &RuntimeHandle<'_>,
) {
    let Some(at) = waits
        .iter()
        .position(|wait| wait.get_nanbox_u64() != TAG_UNDEFINED)
    else {
        call_stream_callback(callback.get_nanbox_f64(), err.get_nanbox_f64());
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let undefined = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    let next = waits.get(at + 1).copied().unwrap_or(&undefined);
    let info = crate::fn_info!(web_to_node_ended, 1; with_declared(1));
    let settled = rooted_closure(&scope, info, &[callback, err, next]);
    let settled = raw_ptr_from_value(settled.get_nanbox_f64()) as *mut ClosureHeader;
    let promise = raw_ptr_from_value(waits[at].get_nanbox_f64()) as *mut crate::promise::Promise;
    crate::promise::js_promise_attach_handlers(promise, settled, settled);
}

extern "C" fn web_to_node_ended(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [callback, err, next] =
        [0, 1, 2].map(|slot| scope.root_nanbox_f64(js_closure_get_capture_f64(closure, slot)));
    after_web_end(&[&next], &callback, &err);
    f64::from_bits(TAG_UNDEFINED)
}

/// `undefined` for a side the stream does not have.
fn install_web_destroy(stream: &RuntimeHandle<'_>, writer: f64, reader: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [writer, reader] = [writer, reader].map(|side| scope.root_nanbox_f64(side));
    let info = crate::fn_info!(web_to_node_destroy, 2; with_declared(2));
    let destroy = rooted_closure(&scope, info, &[&writer, &reader]);
    set_hidden_value(
        stream.get_nanbox_f64(),
        STREAM_DESTROY_KEY,
        destroy.get_nanbox_f64(),
    );
}

/// Call `callback` with `error`, or with why `promise` was rejected.
fn attach_web_writable_callback(promise: *mut crate::promise::Promise, callback: f64, error: f64) {
    if promise.is_null() {
        call_stream_callback(callback, error);
        return;
    }
    let fulfilled = js_closure_alloc(
        crate::fn_info!(web_to_node_writable_fulfilled, 1; with_declared(1)),
        2,
    );
    js_closure_set_capture_f64(fulfilled, 0, callback);
    js_closure_set_capture_f64(fulfilled, 1, error);
    let rejected = js_closure_alloc(
        crate::fn_info!(web_to_node_writable_rejected, 1; with_declared(1)),
        1,
    );
    js_closure_set_capture_f64(rejected, 0, callback);
    crate::promise::js_promise_attach_handlers(promise, fulfilled, rejected);
}

extern "C" fn web_to_node_writable_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    if !closure.is_null() {
        call_stream_callback(
            js_closure_get_capture_f64(closure, 0),
            js_closure_get_capture_f64(closure, 1),
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn web_to_node_writable_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if !closure.is_null() {
        call_stream_callback(js_closure_get_capture_f64(closure, 0), reason);
    }
    f64::from_bits(TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_readable_to_web(node_stream: f64) -> f64 {
    node_readable_to_web(node_stream).unwrap_or_else(|| fallback_node_readable_to_web(node_stream))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_writable_to_web(node_stream: f64) -> f64 {
    node_writable_to_web(node_stream).unwrap_or_else(|| fallback_node_writable_to_web(node_stream))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_duplex_to_web(node_stream: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(node_stream);
    let side = |web: fn(f64) -> Option<f64>, fallback: fn(f64) -> f64| {
        let side = web(stream.get_nanbox_f64());
        scope.root_nanbox_f64(side.unwrap_or_else(|| fallback(stream.get_nanbox_f64())))
    };
    let writable = side(node_writable_to_web, fallback_node_writable_to_web);
    let readable = side(node_readable_to_web, fallback_node_readable_to_web);
    web_pair_object(readable.get_nanbox_f64(), writable.get_nanbox_f64())
}

/// node's `ERR_INVALID_ARG_TYPE` for a `fromWeb` operand that is not the web
/// stream it names: `what` is `"readableStream" argument` or
/// `"pair.readable" property`.
fn throw_not_web_stream(what: &str, class: &str, value: f64) -> ! {
    let message = format!(
        "The {what} must be an instance of {class}. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

/// `readable`, reading from `web_stream` if that is a `ReadableStream`.
fn readable_over(readable: f64, web_stream: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let readable = scope.root_nanbox_f64(readable);
    let reader = install_web_readable_adapter(readable.get_nanbox_f64(), web_stream)?;
    install_web_destroy(&readable, f64::from_bits(TAG_UNDEFINED), reader);
    Some(readable.get_nanbox_f64())
}

/// `writable`, writing to `web_stream` if that is a `WritableStream`.
fn writable_over(writable: f64, web_stream: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let writable = scope.root_nanbox_f64(writable);
    let writer = install_web_writable_adapter(writable.get_nanbox_f64(), web_stream)?;
    install_web_destroy(&writable, writer, f64::from_bits(TAG_UNDEFINED));
    Some(writable.get_nanbox_f64())
}

/// `Readable.fromWeb(readableStream, options)`. An operand without a web
/// reader is not a `ReadableStream`: a TypeError, as in node.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_readable_from_web(web_stream: f64, opts: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let web_stream = scope.root_nanbox_f64(web_stream);
    let readable = js_node_stream_readable_new(opts);
    readable_over(readable, web_stream.get_nanbox_f64()).unwrap_or_else(|| {
        throw_not_web_stream(
            "\"readableStream\" argument",
            "ReadableStream",
            web_stream.get_nanbox_f64(),
        )
    })
}

/// `Writable.fromWeb(writableStream, options)`; an operand without a web
/// writer is a TypeError, as in node.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_writable_from_web(web_stream: f64, opts: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let web_stream = scope.root_nanbox_f64(web_stream);
    let writable = js_node_stream_writable_new(opts);
    writable_over(writable, web_stream.get_nanbox_f64()).unwrap_or_else(|| {
        throw_not_web_stream(
            "\"writableStream\" argument",
            "WritableStream",
            web_stream.get_nanbox_f64(),
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_duplex_from_web(pair: f64, opts: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let pair = scope.root_nanbox_f64(pair);
    let opts = scope.root_nanbox_f64(opts);
    let side = |name| scope.root_nanbox_f64(property_value(pair.get_nanbox_f64(), name));
    let readable_web = side(crate::runtime_state_key!(b"readable"));
    let writable_web = side(crate::runtime_state_key!(b"writable"));
    let duplex = scope.root_nanbox_f64(js_node_stream_duplex_new(opts.get_nanbox_f64()));
    let install = |web: &RuntimeHandle<'_>, adapter: fn(f64, f64) -> Option<f64>| {
        let given = web.get_nanbox_u64() != TAG_UNDEFINED;
        let end = given.then(|| adapter(duplex.get_nanbox_f64(), web.get_nanbox_f64()));
        scope.root_nanbox_f64(end.flatten().unwrap_or(undefined))
    };
    let reader = install(&readable_web, install_web_readable_adapter);
    let writer = install(&writable_web, install_web_writable_adapter);
    if writer.get_nanbox_u64() != TAG_UNDEFINED {
        set_hidden_value(
            duplex.get_nanbox_f64(),
            Slot::WritableCustomSink,
            f64::from_bits(TAG_TRUE),
        );
    } else if reader.get_nanbox_u64() == TAG_UNDEFINED {
        // Neither side is a web stream. This is the end of the generic
        // `fromWeb` too (it routes every `{ readable, writable }` here), so
        // falling back to it would come straight back.
        throw_not_web_stream(
            "\"pair.readable\" property",
            "ReadableStream",
            readable_web.get_nanbox_f64(),
        )
    }
    install_web_destroy(&duplex, writer.get_nanbox_f64(), reader.get_nanbox_f64());
    duplex.get_nanbox_f64()
}

/// A WHATWG-stream-shaped stub: an object carrying both `getReader` and
/// `getWriter` method stubs. A real `ReadableStream` only has `getReader`
/// and a `WritableStream` only `getWriter`, but the single `js_node_stream_to_web`
/// entry can't tell which class `.toWeb` was called on (the NativeMethodCall
/// drops the class), so the union shape lets `Readable.toWeb`,
/// `Writable.toWeb`, and the `{ readable, writable }` pair from
/// `Duplex.toWeb` all satisfy their `typeof x.getReader/getWriter === "function"`
/// existence checks. Data isn't forwarded between the Node and WHATWG
/// universes — that's the remaining #1540 gap.
pub(super) fn build_web_stream_stub() -> f64 {
    let methods: [(&str, StubFn); 2] = [
        (
            "getReader",
            crate::fn_info!(ns_undefined0, 0; with_declared(0)),
        ),
        (
            "getWriter",
            crate::fn_info!(ns_undefined0, 0; with_declared(0)),
        ),
    ];
    let obj = build_object(&methods, WEB_STREAM_SHAPE_ID + methods.len() as u32);
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

/// `Readable.toWeb` / `Writable.toWeb` / `Duplex.toWeb` — returns a
/// web-stream-shaped stub (#1540). For Duplex the result also exposes
/// `readable` / `writable` web-stream stubs so `pair.readable.getReader`
/// / `pair.writable.getWriter` resolve.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_to_web(node_stream: f64) -> f64 {
    let readable = get_hidden_value(node_stream, hidden_readable_flag_key()).is_some();
    let writable = get_hidden_value(node_stream, hidden_writable_flag_key()).is_some();
    match (readable, writable) {
        (true, true) => return js_node_stream_duplex_to_web(node_stream),
        (true, false) => return js_node_stream_readable_to_web(node_stream),
        (false, true) => return js_node_stream_writable_to_web(node_stream),
        (false, false) => {}
    }

    let top = build_web_stream_stub();
    set_hidden_value(
        top,
        crate::runtime_state_key!(b"readable"),
        build_web_stream_stub(),
    );
    set_hidden_value(
        top,
        crate::runtime_state_key!(b"writable"),
        build_web_stream_stub(),
    );
    top
}

/// Generic `.fromWeb` fallback used when the lowering cannot preserve the
/// static stream class. Prefer real adapters when the input shape makes a
/// direction clear, then fall back to the legacy Duplex stub.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_from_web(web_stream: f64) -> f64 {
    let readable_web = property_value(web_stream, crate::runtime_state_key!(b"readable"));
    let writable_web = property_value(web_stream, crate::runtime_state_key!(b"writable"));
    if readable_web.to_bits() != TAG_UNDEFINED || writable_web.to_bits() != TAG_UNDEFINED {
        return js_node_stream_duplex_from_web(web_stream, f64::from_bits(TAG_UNDEFINED));
    }

    let undefined = f64::from_bits(TAG_UNDEFINED);
    let readable = js_node_stream_readable_new(undefined);
    readable_over(readable, web_stream)
        .or_else(|| writable_over(js_node_stream_writable_new(undefined), web_stream))
        .unwrap_or_else(|| js_node_stream_duplex_new(undefined))
}
