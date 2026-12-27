//! Node `stream` module — `new Readable(opts)`, `new Writable(opts)`,
//! `new Duplex(opts)`, `new Transform(opts)`, `new PassThrough(opts)`,
//! and `Readable.from(iterable)`. Closes #631.
//!
//! Pre-fix, these constructors fell through to the generic `Expr::New`
//! placeholder (an empty `ObjectHeader`), so `r.on`, `r.pipe`, `.read`
//! etc. were all `undefined`. Any downstream code that touched stream
//! methods crashed with `(undefined).x is not a function`.
//!
//! This module mirrors the closure-fields pattern used by fs streams
//! (`crates/perry-runtime/src/fs.rs::build_stream_object`): allocate
//! an `ObjectHeader` keyed by method names whose values are NaN-boxed
//! closure pointers. Each closure captures the host object pointer in
//! slot 0, so chained calls like `.on(...).on(...).pipe(...)` return
//! `this` and the chain doesn't lose identity.
//!
//! Method semantics are intentionally pragmatic rather than a full Node
//! stream rewrite: common EventEmitter, buffering, read/write/pipe, and
//! pipeline lifecycle paths are implemented here, while deeper async
//! iterator, Web Stream, and backpressure edge cases continue to land as
//! focused compatibility work.

use crate::closure::{
    js_closure_alloc, js_closure_get_capture_f64, js_closure_get_capture_ptr,
    js_closure_set_capture_f64, js_closure_set_capture_ptr, ClosureHeader,
};
#[cfg(test)]
use crate::object::js_object_get_field_by_name_f64;
use crate::object::js_object_set_field_by_name;
#[cfg(test)]
use crate::object::ObjectHeader;
use crate::utf8_stream_decoder::{Grouping, Utf8StreamDecoder};
use crate::value::JSValue;

pub(crate) mod async_iterator;
mod readable_from_iterator;
mod readable_from_promises;

#[path = "node_stream_event_emitter.rs"]
mod event_emitter;
use event_emitter::{
    add_stream_listener_for_event, call_listener_args, call_method, emit_stream_event,
    emit_stream_event_from_array, emit_stream_event_via_method, is_callable_value, ns_once2,
    remove_stream_listener_for_event, stream_listener_count_for_event,
};
pub(crate) use event_emitter::{emit_stream_event_rooted, RootedArgs};

/// Dispatch `event` to the listeners registered on `stream` through node:stream's
/// own emitter registry.
///
/// Exposed for `child_process`: a child's `stdout`/`stderr` is an emitter-backed
/// object with its *own* listener registry, but it carries node:stream's async
/// iterator (see `async_iterator::install_readable_async_iterator_symbol`), whose
/// `data`/`end`/`error` listeners land *here*. Without this bridge the reactor's
/// emit would never reach them and `for await (const chunk of child.stdout)` would
/// hang forever.
pub(crate) fn emit_to_stream_listeners(stream: f64, event: &[u8], args: &[f64]) {
    let _ = emit_stream_event(stream, string_value(event), args);
}

// #3049 — `process.setMaxListeners` reuses the EventEmitter setter
// validation (TypeError/RangeError + fractional/Infinity storage).
pub(crate) use event_emitter::validate_max_listeners;
// node EventEmitter instance state (EventEmitter.init) and the prototype defaults.
pub(crate) use event_emitter::{
    init_event_emitter_capture, init_event_emitter_state, init_event_emitter_state_with_presence,
    install_event_emitter_prototype_state, new_events_object, new_stream_events_object,
    set_shape_mode, StreamEvents,
};
pub use event_emitter::{
    js_node_stream_method_event_names, js_node_stream_method_get_max_listeners,
    js_node_stream_method_listener_count, js_node_stream_method_listeners,
    js_node_stream_method_off, js_node_stream_method_on, js_node_stream_method_once,
    js_node_stream_method_prepend_listener, js_node_stream_method_prepend_once_listener,
    js_node_stream_method_raw_listeners, js_node_stream_method_remove_all_listeners,
    js_node_stream_method_remove_listener, js_node_stream_method_set_max_listeners,
};

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

// #1540: shape band for the WHATWG web-stream interop stubs returned by
// `Readable/Writable/Duplex.toWeb`. Placed above the Duplex band so it
// can't collide as method sets grow.
const WEB_STREAM_SHAPE_ID: u32 = 0x7FFF_FF20;
const READABLE_CHUNKS_KEY: StateData = StateData::ReadableChunks;
const READABLE_SOURCE_ITERATOR_KEY: Slot = Slot::ReadableSourceIterator;
const READABLE_ERROR_KEY: Slot = Slot::ReadableError;
const READABLE_SIGNAL_KEY: Slot = Slot::ReadableSignal;
const READABLE_READ_KEY: Slot = Slot::ReadableRead;
const READABLE_READ_INVOKED_KEY: Slot = Slot::ReadableReadInvoked;
const READABLE_DEFAULT_READ_ERROR_KEY: Slot = Slot::ReadableDefaultReadError;
const STREAM_DRAIN_SCHEDULED_KEY: Slot = Slot::DrainScheduled;
const STREAM_READABLE_SCHEDULED_KEY: Slot = Slot::ReadableScheduled;
const STREAM_END_SCHEDULED_KEY: Slot = Slot::EndScheduled;
const STREAM_END_EMITTED_KEY: Slot = Slot::EndEmitted;
const STREAM_ENDED_KEY: Slot = Slot::Ended;
const EVENT_EMITTER_ASYNC_RESOURCE_KEY: &[u8] = b"__perryEventEmitterAsyncResource";
const WRITABLE_WRITE_KEY: Slot = Slot::WritableWrite;
const WRITABLE_FINISH_SCHEDULED_KEY: Slot = Slot::FinishScheduled;
const WRITABLE_FINISH_EMITTED_KEY: Slot = Slot::FinishEmitted;
const WRITABLE_CORKED_KEY: StateData = StateData::WritableCorked;
const WRITABLE_BUFFERED_KEY: Slot = Slot::WritableBuffered;
const WRITABLE_LENGTH_KEY: StateData = StateData::WritableLength;
const WRITABLE_NEED_DRAIN_KEY: Slot = Slot::WritableNeedDrain;
const WRITABLE_OBJECT_MODE_KEY: Slot = Slot::WritableObjectMode;
const WRITABLE_DECODE_STRINGS_KEY: Slot = Slot::WritableDecodeStrings;
const WRITABLE_DEFAULT_ENCODING_KEY: Slot = Slot::WritableDefaultEncoding;
const WRITABLE_PENDING_FINISH_CALLBACK_KEY: Slot = Slot::WritablePendingFinishCallback;
const WRITABLE_WRITEV_KEY: Slot = Slot::WritableWritev;
const STREAM_DESTROY_KEY: Slot = Slot::Destroy;
const WRITABLE_FINAL_KEY: Slot = Slot::WritableFinal;
const WRITABLE_FINAL_INVOKED_KEY: Slot = Slot::WritableFinalInvoked;
const WRITABLE_FINAL_PENDING_KEY: Slot = Slot::WritableFinalPending;
const TRANSFORM_CALLBACK_KEY: Slot = Slot::TransformCallback;
const TRANSFORM_FLUSH_KEY: Slot = Slot::TransformFlush;
const TRANSFORM_PASSTHROUGH_KEY: Slot = Slot::TransformPassThrough;
const TRANSFORM_FINISHING_KEY: Slot = Slot::TransformFinishing;
/// `end()` ran on a Transform with writes still in flight (node's `ending`).
const TRANSFORM_END_PENDING_KEY: Slot = Slot::TransformEndPending;
/// A Transform (direct, subclass, PassThrough, or a native-payload family).
const TRANSFORM_FLAG_KEY: Slot = Slot::TransformFlag;
// #1534: direction + disturbed bits so the static introspection helpers
// (`Readable.isReadable` / `isDisturbed` / `isErrored`) answer per-stream
// instead of with a uniform stub. Set at construction / on first read.
const READABLE_FLAG_KEY: Slot = Slot::ReadableFlag;
const WRITABLE_FLAG_KEY: Slot = Slot::WritableFlag;
const STREAM_DISTURBED_KEY: Slot = Slot::Disturbed;
// #1539: bytes currently buffered (for `push()`'s highWaterMark return) and
// the effective readable highWaterMark.
const READABLE_BUFFERED_KEY: StateData = StateData::ReadableBuffered;
const READABLE_HWM_KEY: StateData = StateData::ReadableHwm;
const READABLE_PENDING_KEY: Slot = Slot::ReadablePending;
const READABLE_RESUME_SCHEDULED_KEY: Slot = Slot::ReadableResumeScheduled;
const STREAM_PIPES_KEY: StateData = StateData::Pipes;
const READABLE_BASE64_REMAINDER_KEY: Slot = Slot::ReadableBase64Remainder;
/// The bytes of an incomplete UTF-8 or UTF-16 character held between chunks
/// of a decoded readable, as the base64 remainder above holds a group's.
const READABLE_UTF8_REMAINDER_KEY: Slot = Slot::ReadableUtf8Remainder;
const STREAM_PIPE_NO_END_KEY: Slot = Slot::PipeNoEnd;
const STREAM_PIPE_END_PENDING_KEY: Slot = Slot::PipeEndPending;
const STREAM_AUTO_DESTROY_KEY: Slot = Slot::AutoDestroy;
const STREAM_EMIT_CLOSE_KEY: Slot = Slot::EmitClose;
const STREAM_PIPELINE_CALLBACK_DONE_KEY: Slot = Slot::PipelineCallbackDone;
const STREAM_READABLE_LIVE_PUSH_KEY: Slot = Slot::ReadableLivePush;

use destroy_state::{
    destroy_read_stream, destroy_stream, release_request_socket, run_waiting_destroy,
};
pub use destroy_state::{js_node_stream_method_destroy, js_node_stream_method_destroyed};

// ─────────────────────────────────────────────────────────────────
// Stub method bodies. Each receives the closure pointer (slot 0
// holds the host object's NaN-boxed bits cast to i64) plus its
// argument list. Bodies return either `this`, `null`, `true`, or
// `false`, matching the most useful subset of Node's contract for
// chained no-ops.
// ─────────────────────────────────────────────────────────────────

#[inline]
fn method_receiver(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    // Slot 0 was set by `build_object` to the NaN-boxed bits of the
    // host object value cast to i64; reverse the cast.
    if !closure.is_null() {
        let bits = js_closure_get_capture_ptr(closure, 0) as u64;
        // A `TAG_UNDEFINED` slot-0 marks a *prototype-method value* (e.g.
        // `Stream.prototype.on`, installed by `attach_event_emitter_prototype_methods`)
        // rather than an instance-bound method: it has no fixed receiver and must
        // read the call-site `this` (the method's receiver parameter, which
        // `Function.prototype.call`/`apply` supply), so `Stream.prototype.on.call(streamInstance, ev, fn)`
        // — readable-stream's `Readable.prototype.on` wrapper — registers the
        // listener on the instance, not on the prototype. `build_object` always
        // captures a real object pointer, so existing instance-bound closures
        // never hit this branch.
        if bits != crate::value::TAG_UNDEFINED {
            return f64::from_bits(bits);
        }
    }
    this.as_f64()
}

#[inline]
fn this_value(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    constructors::ensure_lazy_stream(method_receiver(closure, this))
}

/// Emitter methods also serve stream receivers. Only a stream owner can
/// create lazy stream state, and that owner installs the existing hook.
#[inline]
fn emitter_this_value(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    crate::stream_hooks::ensure_lazy_stream(method_receiver(closure, this))
}

/// The receiver of an emitter method, which reads `this[key]` first.
#[inline]
fn emitter_receiver(closure: *const ClosureHeader, this: crate::closure::JsThis, key: &str) -> f64 {
    let target = emitter_this_value(closure, this);
    throw_if_nullish(target, key);
    target
}

#[inline]
fn throw_if_nullish(target: f64, key: &str) {
    let value = JSValue::from_bits(target.to_bits());
    if value.is_null() || value.is_undefined() {
        let null = u32::from(value.is_null());
        crate::error::js_throw_type_error_property_access(null, key.as_ptr(), key.len());
    }
}

/// `writable.setDefaultEncoding(encoding)`.
extern "C" fn ns_set_default_encoding(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    encoding: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let encoding = scope.root_nanbox_f64(encoding);
    let stream = scope.root_nanbox_f64(this_value(closure, this));
    let encoding = crate::validators::default_encoding(encoding.get_nanbox_f64());
    let key = hidden_writable_default_encoding_key();
    // process.stdout inherits the method and has no writable state.
    if get_hidden_value(stream.get_nanbox_f64(), key).is_some() {
        set_hidden_value(stream.get_nanbox_f64(), key, encoding);
    }
    stream.get_nanbox_f64()
}
extern "C" fn ns_chain3(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
    _b: f64,
    _c: f64,
) -> f64 {
    this_value(closure, this)
}

fn call_old_stream_on(old_stream: f64, event: &[u8], listener: *const ClosureHeader) {
    if listener.is_null() {
        return;
    }
    let event = crate::string::js_string_from_bytes(event.as_ptr(), event.len() as u32);
    let event_value = f64::from_bits(JSValue::string_ptr(event).bits());
    let listener_value = f64::from_bits(JSValue::pointer(listener as *const u8).bits());
    let args = [event_value, listener_value];
    let method = crate::runtime_state_key!(b"on");
    unsafe {
        let _ = method.call_value(old_stream, args.as_ptr(), args.len());
    }
}

extern "C" fn ns_wrap_data(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = js_closure_get_capture_f64(closure, 0);
    let _ = push_chunk(stream, chunk);
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_wrap_end(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = js_closure_get_capture_f64(closure, 0);
    let _ = push_chunk(stream, f64::from_bits(TAG_NULL));
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_wrap_error(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = js_closure_get_capture_f64(closure, 0);
    destroy_stream(stream, err);
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_wrap_close(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = js_closure_get_capture_f64(closure, 0);
    destroy_stream(stream, f64::from_bits(TAG_UNDEFINED));
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_wrap1(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    old_stream: f64,
) -> f64 {
    let stream = this_value(closure, this);
    let data = js_closure_alloc(crate::fn_info!(ns_wrap_data, 1; with_declared(1)), 1);
    let end = js_closure_alloc(crate::fn_info!(ns_wrap_end, 0; with_declared(0)), 1);
    let error = js_closure_alloc(crate::fn_info!(ns_wrap_error, 1; with_declared(1)), 1);
    let close = js_closure_alloc(crate::fn_info!(ns_wrap_close, 0; with_declared(0)), 1);
    js_closure_set_capture_f64(data, 0, stream);
    js_closure_set_capture_f64(end, 0, stream);
    js_closure_set_capture_f64(error, 0, stream);
    js_closure_set_capture_f64(close, 0, stream);

    call_old_stream_on(old_stream, b"data", data);
    call_old_stream_on(old_stream, b"end", end);
    call_old_stream_on(old_stream, b"error", error);
    call_old_stream_on(old_stream, b"close", close);
    call_old_stream_on(old_stream, b"destroy", close);
    stream
}

extern "C" fn ns_readable_from_drain(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream =
        scope.root_nanbox_f64(f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64));
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    follow_replaced_state(stream.get_nanbox_f64());
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_drain_scheduled_key(),
        f64::from_bits(TAG_FALSE),
    );
    // The flow of a state ends with its 'end': one given there has its own.
    if !state_record::is_ended_former_state(stream.get_nanbox_f64(), state.get_nanbox_f64()) {
        drain_readable_from_events(stream.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_readable_event_microtask(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    follow_replaced_state(stream);
    if !has_truthy_hidden(stream, hidden_readable_scheduled_key()) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    set_hidden_value(
        stream,
        hidden_readable_scheduled_key(),
        f64::from_bits(TAG_FALSE),
    );
    if read_more::read_failed(stream) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // node's `emitReadable_`: a destroyed stream emits nothing. After 'end' the
    // automatic destroy can come before this tick, which node's never does.
    if (stream_destroyed(stream) || readable_errored(stream))
        && !has_truthy_hidden(stream, hidden_end_emitted_key())
    {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let _ = emit_stream_event(stream, literal_string_value(b"readable"), &[]);
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_readable_end_microtask(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    set_hidden_value(
        stream,
        hidden_end_scheduled_key(),
        f64::from_bits(TAG_FALSE),
    );
    // In node only a `read()` of a stream ends it. Without one, following the
    // state would take it back from the stream that reads from it now.
    let was_read = js_closure_get_capture_f64(closure, 1).to_bits() == TAG_TRUE;
    if !was_read && state_record::state_is_of_another(stream) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    follow_replaced_state(stream);
    if pending_readable_chunk_count(stream) == 0 && !stream_destroyed(stream) {
        emit_readable_end_once(stream);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_readable_resume_tick(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // `resume` listeners can collect before the flush (#11828).
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream =
        scope.root_nanbox_f64(f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64));
    let state = js_closure_get_capture_f64(closure, 1);
    let given = follow_replaced_state(stream.get_nanbox_f64());
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_readable_resume_scheduled_key(),
        f64::from_bits(TAG_FALSE),
    );
    // In node this tick comes before the 'end' of its state. A state that the
    // program gave the stream at that 'end' waits for a tick of its own.
    if state_record::is_ended_former_state(stream.get_nanbox_f64(), state) {
        if readable_is_flowing(stream.get_nanbox_f64()) {
            schedule_readable_resume(stream.get_nanbox_f64());
        }
        return f64::from_bits(TAG_UNDEFINED);
    }
    if read_more::has_rest(stream.get_nanbox_f64()) {
        let _ = emit_stream_event(
            stream.get_nanbox_f64(),
            literal_string_value(b"resume"),
            &[],
        );
        read_more::hand_out_rest(stream.get_nanbox_f64());
    } else if stream_destroyed(stream.get_nanbox_f64())
        && if given {
            !has_writable_side(stream.get_nanbox_f64())
        } else {
            readable_is_flowing(stream.get_nanbox_f64())
                && !state_record::sides_differ(stream.get_nanbox_f64())
                && !has_truthy_hidden(stream.get_nanbox_f64(), Slot::CloseEmitted)
        }
    {
        if !given {
            let event = literal_string_value(b"resume");
            let _ = emit_stream_event(stream.get_nanbox_f64(), event, &[]);
        }
        read_more::hand_out_destroyed(stream.get_nanbox_f64());
    } else if hands_out_nothing(stream.get_nanbox_f64()) {
        // An unread request ends, and is destroyed for it, before a `resume()`
        // of the 'finish' listener gets here: 'resume' is still due before
        // 'close', paused again or not, and nothing is left to read or deliver.
        if http_incoming::is_incoming_message(stream.get_nanbox_f64())
            && !has_truthy_hidden(stream.get_nanbox_f64(), Slot::CloseEmitted)
        {
            let _ = emit_stream_event(
                stream.get_nanbox_f64(),
                literal_string_value(b"resume"),
                &[],
            );
        }
    } else if readable_is_flowing(stream.get_nanbox_f64())
        || readable_from_iterator::read_by_listener(stream.get_nanbox_f64())
    {
        // node's `resume_`: `read(0)` unless a `_read` is in flight, then
        // 'resume', the flow, and `read(0)` again while flowing.
        let hook = has_read_hook(stream.get_nanbox_f64());
        if hook && !read_in_flight(stream.get_nanbox_f64()) {
            read_ahead(stream.get_nanbox_f64(), 0.0);
        }
        let _ = emit_stream_event(
            stream.get_nanbox_f64(),
            literal_string_value(b"resume"),
            &[],
        );
        flush_pending_readable_chunks(stream.get_nanbox_f64());
        read_more::hand_out_rest(stream.get_nanbox_f64());
        schedule_readable_from_drain(stream.get_nanbox_f64());
        if !hook
            || (readable_is_flowing(stream.get_nanbox_f64())
                && !read_in_flight(stream.get_nanbox_f64()))
        {
            invoke_read_once(stream.get_nanbox_f64());
        }
    } else if has_read_hook(stream.get_nanbox_f64()) {
        // Paused again since: only the `read(0)`.
        read_ahead(stream.get_nanbox_f64(), 0.0);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_writable_finish_microtask(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_u64(js_closure_get_capture_ptr(closure, 0) as u64);
    let stream = rooted.get_nanbox_f64();
    set_hidden_value(
        stream,
        hidden_finish_scheduled_key(),
        f64::from_bits(TAG_FALSE),
    );
    let destroyed = writable_destroyed(stream);
    // node's `needFinish`: an error or `destroy()` since `end()` cancels
    // `finish`, unless a `_final` (a Transform always has one) completed.
    let errored = destroyed
        || (!stream_auto_destroy_enabled(stream) && writable_errored_value(stream).is_some());
    let cancelled = errored
        && !is_transform_stream(stream)
        && !has_truthy_hidden(stream, hidden_writable_final_invoked_key());
    // `end()`'s callback stays for a `destroy()` (`error_buffer`), as in node.
    if cancelled {
        return f64::from_bits(TAG_UNDEFINED);
    }
    if !has_truthy_hidden(stream, hidden_finish_emitted_key()) {
        set_hidden_value(
            stream,
            hidden_finish_emitted_key(),
            f64::from_bits(TAG_TRUE),
        );
        mark_writable_finished(stream);
        if let Some(callback) = take_pending_writable_finish_callback(stream) {
            call_listener_args(stream, callback, &[]);
        }
        let finish = literal_string_value(b"finish");
        emit_stream_event_via_method(rooted.get_nanbox_f64(), finish);
        // `destroy()` has queued its own `close`.
        if destroyed {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let stream = rooted.get_nanbox_f64();
        let readable_done = get_hidden_value(stream, hidden_readable_flag_key()).is_none()
            || has_truthy_hidden(stream, hidden_end_emitted_key());
        if readable_done && stream_auto_destroy_enabled(stream) {
            if get_hidden_value(stream, STREAM_DESTROY_KEY).is_some() {
                destroy_stream(stream, f64::from_bits(TAG_UNDEFINED));
            } else {
                mark_stream_destroyed(stream);
                mark_stream_closed_and_emit_close(stream, false);
            }
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_construct_callback_done(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    if run_waiting_destroy(stream.get_nanbox_f64(), err) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    if err.to_bits() != TAG_UNDEFINED && err.to_bits() != TAG_NULL {
        set_hidden_value(
            stream.get_nanbox_f64(),
            Slot::ConstructPending,
            f64::from_bits(TAG_FALSE),
        );
        destroy_stream(stream.get_nanbox_f64(), err);
    } else if let Some(event) = get_hidden_value(stream.get_nanbox_f64(), Slot::ConstructEvent) {
        emit_stream_event(stream.get_nanbox_f64(), event, &[]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_writable_final_callback_done(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = js_closure_get_capture_f64(closure, 0);
    set_hidden_value(
        stream,
        hidden_writable_final_pending_key(),
        f64::from_bits(TAG_FALSE),
    );
    if writable_destroyed(stream) {
        // `destroy()` cancelled the finish and reports to the `end()` callback.
        return f64::from_bits(TAG_UNDEFINED);
    }
    let callback = take_pending_writable_finish_callback(stream);
    if err.to_bits() != TAG_UNDEFINED && err.to_bits() != TAG_NULL {
        fail_end(stream, callback, err);
    } else {
        schedule_writable_finish_then_transform_end(stream, callback);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `_final` or a flush failed: destroy the stream, then tell `end()`'s callback.
fn fail_end(stream: f64, callback: Option<f64>, err: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let callback = callback.map(|callback| scope.root_nanbox_f64(callback));
    let err = scope.root_nanbox_f64(err);
    if let Some(callback) = callback {
        call_listener_args(
            stream.get_nanbox_f64(),
            callback.get_nanbox_f64(),
            &[err.get_nanbox_f64()],
        );
    }
    let sync = write_state::writable_sync(stream.get_nanbox_f64());
    write_state::error_or_destroy(stream.get_nanbox_f64(), err.get_nanbox_f64(), sync);
}

extern "C" fn ns_emit_rest(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    rest: f64,
) -> f64 {
    emit_stream_event_from_array(
        emitter_receiver(closure, this, "_events"),
        event,
        raw_ptr_from_value(rest) as *const _,
    )
}

/// The prototype's emit body consumes the caller's argument slice directly.
/// This same body is callable from holder entries and reflected method values.
unsafe extern "C" fn ns_emit_args(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let args = if args.is_null() || len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args, len)
    };
    if let Some(result) =
        crate::object::native_this_alias::on_client_request(this.as_f64(), "emit", args)
    {
        return result;
    }
    let target = emitter_receiver(closure, this, "_events");
    match args.split_first() {
        Some((event, rest)) => event_emitter::emit_stream_event(target, *event, rest),
        None => event_emitter::emit_stream_event(target, f64::from_bits(TAG_UNDEFINED), &[]),
    }
}

/// Recognize the actual body after ordinary method resolution. A bound
/// function or any other override keeps the general call path.
fn emitter_body(value: JSValue) -> Option<*const ClosureHeader> {
    if !value.is_pointer() {
        return None;
    }
    let closure = value.as_pointer::<ClosureHeader>();
    let info = crate::closure::closure_info(closure)?;
    (info.code == ns_emit_args as *const u8).then_some(closure)
}

pub(crate) fn emitter_target(method: f64, receiver: f64) -> Option<f64> {
    let closure = emitter_body(JSValue::from_bits(method.to_bits()))?;
    Some(emitter_this_value(
        closure,
        crate::closure::JsThis::from_f64(receiver),
    ))
}

/// Whether calling `method`, read as `emit` from `emitter`, is the built-in
/// emit on it.
#[unsafe(no_mangle)]
pub extern "C" fn js_is_emitter_emit(method: f64, emitter: f64) -> i32 {
    emitter_target(method, emitter).is_some_and(|on| on.to_bits() == emitter.to_bits()) as i32
}

/// Test witness for argument-list emit dispatch: when `recv`'s shapes
/// resolve the requested name to an ordinary data property holding
/// the emitter `emit` body (every emitter prototype and stream table installs
/// the one body), run it with the call's arguments as they arrived -- the
/// body's rest array would only be unpacked again. `None`, having done
/// nothing, for anything else (an override, an accessor, a receiver the
/// shapes cannot answer for): the caller's ordinary dispatch handles it.
///
/// # Safety
/// `args_ptr` holds `argc` values (or is null with `argc == 0`).
#[cfg(test)]
pub(crate) unsafe fn emitter_emit_call(
    recv: f64,
    key: i64,
    name: &[u8],
    args_ptr: *const f64,
    argc: usize,
) -> Option<f64> {
    let value = match event_emitter::shape_method(recv, key, name) {
        Some(value) => JSValue::from_bits(value.to_bits()),
        None => {
            crate::object::native_get::try_data_get_bytes(JSValue::from_bits(recv.to_bits()), name)?
        }
    };
    let closure = emitter_body(value)?;
    let args: &[f64] = if args_ptr.is_null() || argc == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args_ptr, argc)
    };
    // No allocation precedes the read of the closure's receiver capture; the
    // emit roots everything it holds before it allocates.
    let target = emitter_this_value(closure, crate::closure::JsThis::from_f64(recv));
    Some(match args.split_first() {
        Some((event, rest)) => event_emitter::emit_stream_event(target, *event, rest),
        None => event_emitter::emit_stream_event(target, f64::from_bits(TAG_UNDEFINED), &[]),
    })
}

extern "C" fn ns_resume0(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    resume_readable_stream(this_value(closure, this))
}

extern "C" fn ns_pause0(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    pause_readable_stream(this_value(closure, this))
}

extern "C" fn ns_is_paused0(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    f64::from_bits(if readable_is_paused(this_value(closure, this)) {
        TAG_TRUE
    } else {
        TAG_FALSE
    })
}

extern "C" fn ns_async_dispose(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    // Building the error allocates.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(this_value(closure, this));
    let error = abort_error();
    destroy_stream(stream.get_nanbox_f64(), error);
    resolved_promise(f64::from_bits(TAG_UNDEFINED))
}

extern "C" fn ns_read1(closure: *const ClosureHeader, this: crate::closure::JsThis, n: f64) -> f64 {
    let stream = this_value(closure, this);
    async_iterator::note_direct_read(stream);
    read_and_emit(stream, n)
}

extern "C" fn ns_set_encoding1(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    encoding: f64,
) -> f64 {
    set_readable_encoding(this_value(closure, this), encoding)
}

/// Shared `push(chunk)` accounting (#1539): track the buffered byte count and
/// return `true` while it stays below `highWaterMark`, `false` once it
/// reaches/exceeds it — matching Node's backpressure signal. Pushing
/// `null`/`undefined` (EOF) returns `false`.
fn push_chunk(stream: f64, chunk: f64) -> f64 {
    push_chunk_as(stream, chunk, UTF8_TAG)
}

/// `push(chunk, encoding)`: `encoding` is the tag of what a string chunk holds.
fn push_chunk_as(stream: f64, chunk: f64, encoding: i32) -> f64 {
    if stream_destroyed(stream) {
        return f64::from_bits(TAG_FALSE);
    }
    let answered = note_push(stream);
    let jsval = JSValue::from_bits(chunk.to_bits());
    if jsval.is_null() || jsval.is_undefined() {
        if !read_more::read_failed(stream) {
            flush_readable_decoder(stream);
        }
        // node's `onEofChunk`: `state.ended` only. The stream stays
        // `readable` until `'end'` is emitted, and `'end'` waits for a
        // reader: a stream nobody has asked for data (`flowing` still null,
        // nothing delivered) ends on its first `read()` / `resume()`.
        mark_readable_eof(stream);
        refresh_readable_aborted_flag(stream);
        // node's `onEofChunk` -> `emitReadable_`: `'readable'` fires for the
        // EOF itself (`state.length || state.ended`), so a reader waiting in
        // `readable` learns of it with or without data still buffered; its
        // `read()` then finds the end.
        queue_readable_event(stream);
        let scope = crate::gc::RuntimeHandleScope::new();
        let rooted = scope.root_nanbox_f64(stream);
        if async_iterator::end_read_at_eof(stream) {
            return f64::from_bits(TAG_FALSE);
        }
        let stream = rooted.get_nanbox_f64();
        // A paused, unread request also waits for read(0). Scheduling the
        // generic end job here would suppress the HTTP tick at response finish.
        let flow = readable_flowing_value(stream);
        if (flow.to_bits() == TAG_NULL
            || (flow.to_bits() == TAG_FALSE && http_incoming::is_incoming_message(stream)))
            && !has_truthy_hidden(stream, hidden_disturbed_key())
        {
            return f64::from_bits(TAG_FALSE);
        }
        // node's `endReadable` runs from the `read()` that finds the buffer
        // empty after EOF. With chunks still waiting for the flow, that is
        // the flow that drains them (`flush_pending_readable_chunks`), not
        // this push: `r.push(x); r.push(null)` before the first `resume_`
        // ends in that `resume_`, after an earlier stream's tick that pushed
        // its own EOF to an empty buffer.
        if pending_readable_chunk_count(stream) > 0 {
            return f64::from_bits(TAG_FALSE);
        }
        schedule_readable_end(stream);
        return f64::from_bits(TAG_FALSE);
    }
    // node's `readableAddChunk` drops a chunk of an errored stream.
    if read_more::read_failed(stream) {
        return f64::from_bits(TAG_FALSE);
    }
    let [ended, reader] = state_record::read_slots(stream, [hidden_ended_key(), Slot::SourceRead]);
    if ended.to_bits() == TAG_TRUE {
        if readable_object_mode(stream) || chunk_byte_len(chunk) > 0 {
            proto_methods::push_after_eof(stream);
        }
        return f64::from_bits(TAG_FALSE);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let total = push_value(stream.get_nanbox_f64(), chunk, encoding);
    if reader.to_bits() != TAG_UNDEFINED {
        // A loop that waits for its source takes what was pushed from outside.
        async_iterator::read_for_waiting_read(stream.get_nanbox_f64());
    }
    maybe_read_more(stream.get_nanbox_f64(), answered);
    match total {
        Some(total) => push_chunk_backpressure_result(stream.get_nanbox_f64(), total),
        None => f64::from_bits(TAG_TRUE),
    }
}

/// Buffer or emit a chunk as the mode of the stream has it. `None` when the
/// decoder holds all of it back.
fn push_value(stream: f64, chunk: f64, encoding: i32) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = readable_string_as_bytes(&stream, chunk, encoding);
    let stream = stream.get_nanbox_f64();
    let chunk = decode_readable_chunk_for_encoding(stream, chunk)?;
    Some(append_readable_output_chunk(stream, chunk))
}

/// The tag of `js_encoding_tag_from_value` for UTF-8.
const UTF8_TAG: i32 = 0;

/// The tag of the second argument of `push()` and `unshift()`.
fn chunk_encoding_tag(encoding: f64) -> i32 {
    if JSValue::from_bits(encoding.to_bits()).is_any_string() {
        crate::buffer::js_encoding_tag_from_value(encoding)
    } else {
        UTF8_TAG
    }
}

/// A string that goes into a byte stream is its bytes, unless the stream gives
/// strings of that same encoding.
fn readable_string_as_bytes(
    stream: &crate::gc::RuntimeHandle<'_>,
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

fn append_readable_output_chunk(stream: f64, chunk: f64) -> f64 {
    let added = if readable_object_mode(stream) {
        1.0
    } else {
        readable_chunk_len(stream, chunk) as f64
    };
    let prev = get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0);
    let total = prev + added;
    set_hidden_value(stream, StateData::ReadableBuffered, total);
    if added > 0.0 {
        push_readable_buffered_chunk(stream, chunk);
        mark_readable_live_push(stream);
        schedule_readable_event(stream);
        if readable_is_flowing(stream)
            && !should_defer_initial_data_emit(stream)
            && !read_is_sync(stream)
            && pending_readable_chunk_count(stream) == 0
        {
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

fn decode_readable_chunk_for_encoding(stream: f64, chunk: f64) -> Option<f64> {
    let Some(encoding) = readable_encoding_tag(stream) else {
        return Some(chunk);
    };
    if JSValue::from_bits(chunk.to_bits()).is_any_string() {
        return Some(chunk);
    }
    let raw = raw_ptr_from_value(chunk);
    if raw < 0x10000 || !crate::buffer::is_registered_buffer(raw) {
        return Some(chunk);
    }
    let Some(grouping) = Grouping::of_encoding(encoding) else {
        return Some(buffer_chunk_to_encoded_string(raw, encoding));
    };
    let mut bytes = Vec::new();
    append_buffer_bytes(raw, &mut bytes);
    let mut decoder = held_readable_decoder(stream, grouping);
    let complete = decoder.take_complete(&bytes, grouping);
    hold_readable_bytes(stream, grouping, decoder.pending_bytes());
    // Node emits no chunk when all of it waits for the next one.
    (!complete.is_empty()).then(|| encoded_string_from_bytes(&complete, encoding))
}

/// EOF ends the decoder: what it still holds is the last chunk.
fn flush_readable_decoder(stream: f64) {
    let Some(encoding) = readable_encoding_tag(stream) else {
        return;
    };
    let Some(grouping) = Grouping::of_encoding(encoding) else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    decode_buffered_readable_chunks(&stream);
    let mut decoder = held_readable_decoder(stream.get_nanbox_f64(), grouping);
    hold_readable_bytes(stream.get_nanbox_f64(), grouping, &[]);
    let rest = decoder.take_all(&[], grouping);
    if !rest.is_empty() {
        let rest = encoded_string_from_bytes(&rest, encoding);
        append_readable_output_chunk(stream.get_nanbox_f64(), rest);
    }
}

/// `setEncoding`: a new decoder, which first takes what is buffered. A later
/// push must find the group those chunks end with, not go before them.
fn set_readable_encoding(stream: f64, encoding: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let encoding = normalize_readable_encoding(encoding);
    set_visible_readable_encoding(stream.get_nanbox_f64(), encoding);
    if readable_encoding_tag(stream.get_nanbox_f64()).is_some() {
        readable_from_iterator::read_items_alone(&stream);
        for grouping in [Grouping::Utf8, Grouping::Base64] {
            hold_readable_bytes(stream.get_nanbox_f64(), grouping, &[]);
        }
        if has_truthy_hidden(stream.get_nanbox_f64(), hidden_ended_key()) {
            flush_readable_decoder(stream.get_nanbox_f64());
        } else {
            decode_buffered_readable_chunks(&stream);
        }
    }
    stream.get_nanbox_f64()
}

/// How many bytes the decoder holds back for the next chunk.
fn held_readable_len(stream: f64) -> usize {
    readable_encoding_tag(stream)
        .and_then(Grouping::of_encoding)
        .map_or(0, |grouping| {
            held_readable_decoder(stream, grouping)
                .pending_bytes()
                .len()
        })
}

/// Decodes the chunks that were buffered as bytes, unless a flow takes them: the
/// pending list, which it takes from, mirrors the buffer otherwise.
fn decode_buffered_readable_chunks(stream: &crate::gc::RuntimeHandle<'_>) {
    let s = stream.get_nanbox_f64();
    let len = readable_hidden_chunks(s)
        .filter(|chunks| is_array_like_value(*chunks))
        .map(|chunks| crate::array::js_array_length(raw_ptr_from_value(chunks) as *const _));
    if !readable_is_flowing(s) || len == Some(pending_readable_chunk_count(s)) {
        decode_readable_buffer(stream);
    }
}

fn decode_readable_buffer(stream: &crate::gc::RuntimeHandle<'_>) {
    let s = || stream.get_nanbox_f64();
    let Some(chunks) = readable_hidden_chunks(s()).filter(|chunks| is_array_like_value(*chunks))
    else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let chunks = scope.root_nanbox_f64(chunks);
    let len = rooted_array_len(&chunks);
    if (0..len).all(|i| JSValue::from_bits(rooted_array_at(&chunks, i).to_bits()).is_any_string()) {
        return;
    }
    let decoded = rooted_empty_array(&scope);
    for i in 0..len {
        if let Some(chunk) = decode_readable_chunk_for_encoding(s(), rooted_array_at(&chunks, i)) {
            rooted_array_push(&decoded, chunk);
        }
    }
    let mut buffered = rooted_array_len(&decoded) as usize;
    if !readable_object_mode(s()) && buffered > 0 {
        // node leaves one chunk.
        let text = scope.root_nanbox_f64(readable_read::joined_text(&decoded));
        buffered = readable_chunk_len(s(), text.get_nanbox_f64());
        decoded.set_nanbox_f64(rooted_empty_array(&scope).get_nanbox_f64());
        rooted_array_push(&decoded, text.get_nanbox_f64());
    }
    let pending = rooted_array_copy(&scope, &decoded, u32::MAX);
    set_hidden_value(s(), hidden_chunks_key(), decoded.get_nanbox_f64());
    set_hidden_value(s(), hidden_readable_pending_key(), pending.get_nanbox_f64());
    set_hidden_value(s(), hidden_buffered_key(), buffered as f64);
}

fn readable_remainder_key(grouping: Grouping) -> Slot {
    if grouping == Grouping::Base64 {
        hidden_readable_base64_remainder_key()
    } else {
        hidden_readable_utf8_remainder_key()
    }
}

/// The stream keeps the held bytes in a hidden field, not the decoder itself.
fn held_readable_decoder(stream: f64, grouping: Grouping) -> Utf8StreamDecoder {
    let mut held = Vec::new();
    if let Some(value) = get_hidden_value(stream, readable_remainder_key(grouping)) {
        append_buffer_bytes(raw_ptr_from_value(value), &mut held);
    }
    Utf8StreamDecoder::resume(&held, grouping)
}

fn hold_readable_bytes(stream: f64, grouping: Grouping, bytes: &[u8]) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let value = if bytes.is_empty() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        buffer_value_from_bytes(bytes)
    };
    set_hidden_value(
        stream.get_nanbox_f64(),
        readable_remainder_key(grouping),
        value,
    );
}

fn buffer_chunk_to_encoded_string(raw: usize, encoding: i32) -> f64 {
    let ptr =
        crate::buffer::js_buffer_to_string(raw as *const crate::buffer::BufferHeader, encoding);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn encoded_string_from_bytes(bytes: &[u8], encoding: i32) -> f64 {
    let ptr = crate::buffer::decode_bytes_to_string(bytes, encoding)
        .unwrap_or_else(|error| error.throw());
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn readable_encoding_tag(stream: f64) -> Option<i32> {
    let encoding = readable_encoding_value(stream);
    if JSValue::from_bits(encoding.to_bits()).is_any_string() {
        Some(crate::buffer::js_encoding_tag_from_value(encoding))
    } else {
        None
    }
}

/// Byte length of a stream chunk for `push()`'s highWaterMark accounting:
/// the UTF-8 byte length for strings, the byte length for buffers, and `1`
/// (object-mode count) for anything else.
fn chunk_byte_len(chunk: f64) -> usize {
    let jsval = JSValue::from_bits(chunk.to_bits());
    if jsval.is_any_string() {
        let ptr = crate::value::js_get_string_pointer_unified(chunk) as *const crate::StringHeader;
        if !ptr.is_null() && (ptr as usize) >= 0x10000 {
            return unsafe { (*ptr).byte_len as usize };
        }
        return 0;
    }
    non_string_chunk_len(chunk)
}

/// What a chunk counts for in the buffer of a readable byte stream: the bytes,
/// or the UTF-16 units of the text when the stream has an encoding.
fn readable_chunk_len(stream: f64, chunk: f64) -> usize {
    if !JSValue::from_bits(chunk.to_bits()).is_any_string() {
        return non_string_chunk_len(chunk);
    }
    if get_hidden_value(stream, Slot::ReadableEncoding)
        .is_some_and(|encoding| JSValue::from_bits(encoding.to_bits()).is_any_string())
    {
        return readable_read::text_units(chunk);
    }
    chunk_byte_len(chunk)
}

fn non_string_chunk_len(chunk: f64) -> usize {
    let raw = raw_ptr_from_value(chunk);
    if raw >= 0x10000 && crate::buffer::is_registered_buffer(raw) {
        return crate::buffer::bytes::no_gc(|scope| {
            crate::buffer::bytes::bytes(chunk, scope).map_or(0, |bytes| bytes.len())
        });
    }
    1
}

fn push_chunk_backpressure_result(stream: f64, total: f64) -> f64 {
    let hwm = get_hidden_value(stream, hidden_hwm_key()).unwrap_or_else(|| default_hwm(false));
    if total < hwm {
        f64::from_bits(TAG_TRUE)
    } else {
        f64::from_bits(TAG_FALSE)
    }
}

/// `readable.push(chunk)` for the untyped/`as any` object-method path.
extern "C" fn ns_push2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    chunk: f64,
    encoding: f64,
) -> f64 {
    let stream = readable_push_receiver(this, closure);
    let encoding = chunk_encoding_tag(encoding);
    follow_replaced_state(stream);
    if get_hidden_value(stream, hidden_readable_flag_key()).is_some() {
        return push_chunk_as(stream, chunk, encoding);
    }
    // A direct _flush can push the digest before the first read or write.
    let scope = crate::gc::RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(chunk);
    let stream = constructors::ensure_lazy_stream(stream);
    if get_hidden_value(stream, hidden_readable_flag_key()).is_none() {
        throw_readable_push_invalid_receiver();
    }
    push_chunk_as(stream, chunk.get_nanbox_f64(), encoding)
}

fn readable_push_receiver(this: crate::closure::JsThis, closure: *const ClosureHeader) -> f64 {
    let implicit = this.as_f64();
    if implicit.to_bits() != TAG_UNDEFINED {
        return implicit;
    }
    if closure.is_null() {
        return this_value(closure, this);
    }
    throw_readable_push_invalid_receiver()
}

#[cold]
fn throw_readable_push_invalid_receiver() -> ! {
    crate::node_submodules::diagnostics::throw_type_error_no_code(
        b"Cannot read properties of undefined (reading '_readableState')",
    )
}

/// What `unshift()` puts in front of the buffer of a byte stream. With an encoding
/// it is text that goes past the decoder, which holds the bytes at the other end.
fn unshifted_chunk(stream: &crate::gc::RuntimeHandle<'_>, chunk: f64, encoding: i32) -> f64 {
    let s = || stream.get_nanbox_f64();
    if readable_object_mode(s()) {
        return chunk;
    }
    let own = readable_encoding_tag(s());
    let chunk = readable_string_as_bytes(stream, chunk, encoding);
    let raw = raw_ptr_from_value(chunk);
    if let Some(own) = own.filter(|_| raw >= 0x10000 && crate::buffer::is_registered_buffer(raw)) {
        return buffer_chunk_to_encoded_string(raw, own);
    }
    chunk
}

fn unshift_chunk(stream: f64, chunk: f64, encoding: i32) -> f64 {
    if stream_destroyed(stream) {
        return f64::from_bits(TAG_FALSE);
    }
    let jsval = JSValue::from_bits(chunk.to_bits());
    if jsval.is_null() || jsval.is_undefined() {
        return push_chunk(stream, chunk);
    }
    if read_more::read_failed(stream) {
        return f64::from_bits(TAG_FALSE);
    }
    if has_truthy_hidden(stream, hidden_end_emitted_key()) {
        destroy_stream(stream, readable_unshift_after_end_error());
        return f64::from_bits(TAG_FALSE);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = unshifted_chunk(&stream, chunk, encoding);
    let stream = stream.get_nanbox_f64();
    let added = read_more::chunk_units(stream, chunk);
    let prev = get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0);
    let total = prev + added;
    set_hidden_value(stream, StateData::ReadableBuffered, total);
    if added > 0.0 {
        unshift_readable_buffered_chunk(stream, chunk);
        mark_readable_live_push(stream);
        schedule_readable_event(stream);
        if readable_is_flowing(stream) {
            consume_readable_buffered_front_on_live_emit(stream, chunk);
            emit_readable_data(stream, chunk);
        } else {
            unshift_pending_readable_chunk(stream, chunk);
        }
    }
    let hwm = get_hidden_value(stream, hidden_hwm_key()).unwrap_or_else(|| default_hwm(false));
    if total < hwm {
        f64::from_bits(TAG_TRUE)
    } else {
        f64::from_bits(TAG_FALSE)
    }
}

fn readable_unshift_after_end_error() -> f64 {
    let msg = b"stream.unshift() after end event";
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_STREAM_UNSHIFT_AFTER_END_EVENT");
    let err = crate::error::js_error_new_with_message(s);
    crate::value::js_nanbox_pointer(err as i64)
}

extern "C" fn ns_unshift2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    chunk: f64,
    encoding: f64,
) -> f64 {
    unshift_chunk(
        this_value(closure, this),
        chunk,
        chunk_encoding_tag(encoding),
    )
}

/// `readable.compose(stream)` (#1539): the instance-method form of
/// `stream.compose`, routed through the shared compose builder so the same
/// data-flow and error handling paths cover module and prototype calls.
extern "C" fn ns_compose1(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(this_value(closure, this));
    let arg = scope.root_nanbox_f64(arg);
    let stages = rooted_empty_array(&scope);
    rooted_array_push(&stages, source.get_nanbox_f64());
    rooted_array_push(&stages, arg.get_nanbox_f64());
    compose::compose(&stages)
}

extern "C" fn ns_pipe2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    dest: f64,
    options: f64,
) -> f64 {
    if pipe_destination_is_missing(dest) {
        throw_readable_pipe_missing_destination();
    }
    let stream = this_value(closure, this);
    pipe_stream_to_destination(stream, dest, pipe_options_end(options))
}

extern "C" fn ns_unpipe1(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    dest: f64,
) -> f64 {
    let stream = this_value(closure, this);
    if dest.to_bits() == TAG_UNDEFINED {
        unpipe_all_destinations(stream);
    } else {
        unpipe_destination(stream, dest);
    }
    stream
}

mod pipe_listeners;
use pipe_listeners::{
    destination_listener, finish_pipe_destination, pipe_close_callback, pipe_drain_callback,
    pipe_error_callback, pipe_finish_callback, pipe_finish_destination_callback,
    pipe_listener_value, pipe_unpipe_callback, set_pipe_listener_captures,
};

fn install_pipe_destination_listeners(src: f64, dest: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let src = scope.root_nanbox_f64(src);
    let dest = scope.root_nanbox_f64(dest);
    let unpipe = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(pipe_unpipe_callback, 1; with_declared(1)),
        6,
    ));
    let error = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(pipe_error_callback, 1; with_declared(1)),
        6,
    ));
    let close = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(pipe_close_callback, 0; with_declared(0)),
        6,
    ));
    let finish = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(pipe_finish_callback, 0; with_declared(0)),
        6,
    ));
    let value =
        |listener: &crate::gc::RuntimeHandle<'_>| listener.with_const_ptr(pipe_listener_value);
    for listener in [&unpipe, &error, &close, &finish] {
        // Boxing a listener allocates nothing, so the captures name current cells.
        let values = [value(&unpipe), value(&error), value(&close), value(&finish)];
        listener.with_mut_ptr(|listener| {
            set_pipe_listener_captures(
                listener,
                src.get_nanbox_f64(),
                dest.get_nanbox_f64(),
                values[0],
                values[1],
                values[2],
                values[3],
            )
        });
    }
    for (event, listener) in [
        (b"unpipe".as_slice(), &unpipe),
        (b"error".as_slice(), &error),
        (b"close".as_slice(), &close),
        (b"finish".as_slice(), &finish),
    ] {
        destination_listener(dest.get_nanbox_f64(), event, value(listener), false);
    }
}

/// A destroyed source never resumes, and its `pause()` does nothing: each chunk
/// it still hands out to a full destination would add one more listener.
fn add_pipe_drain_listener(src: f64, dest: f64) {
    if stream_destroyed(src) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let src = scope.root_nanbox_f64(src);
    let dest = scope.root_nanbox_f64(dest);
    let listener = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(pipe_drain_callback, 0; with_declared(0)),
        3,
    ));
    let value = listener.with_const_ptr(pipe_listener_value);
    listener.with_mut_ptr(|listener| {
        js_closure_set_capture_f64(listener, 0, src.get_nanbox_f64());
        js_closure_set_capture_f64(listener, 1, dest.get_nanbox_f64());
        js_closure_set_capture_f64(listener, 2, value);
    });
    destination_listener(dest.get_nanbox_f64(), b"drain", value, false);
}

fn schedule_pipe_destination_finish(dest: f64) {
    let closure = js_closure_alloc(
        crate::fn_info!(pipe_finish_destination_callback, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_f64(closure, 0, dest);
    crate::builtins::js_queue_microtask(closure as i64);
}

fn schedule_pipe_destination_finish_check(dest: f64) {
    let closure = js_closure_alloc(
        crate::fn_info!(pipe_finish_destination_callback, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_f64(closure, 0, dest);
    crate::timer::schedule_native_immediate(closure as i64, &[], "Immediate");
}

fn request_pipe_destination_finish(dest: f64) {
    if writable_length(dest) > 0.0 {
        set_hidden_value(
            dest,
            hidden_stream_pipe_end_pending_key(),
            f64::from_bits(TAG_TRUE),
        );
        schedule_pipe_destination_finish_check(dest);
    } else {
        finish_pipe_destination(dest);
    }
}

fn finish_pending_pipe_destination_if_ready(dest: f64) {
    if !has_truthy_hidden(dest, hidden_stream_pipe_end_pending_key()) || writable_length(dest) > 0.0
    {
        return;
    }
    set_hidden_value(
        dest,
        hidden_stream_pipe_end_pending_key(),
        f64::from_bits(TAG_FALSE),
    );
    schedule_pipe_destination_finish(dest);
}

fn pipe_destination_is_missing(dest: f64) -> bool {
    let value = JSValue::from_bits(dest.to_bits());
    value.is_undefined() || value.is_null()
}

extern "C" fn transform_flush_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
    value: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let [err, value] = [err, value].map(|v| scope.root_nanbox_f64(v));
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_transform_finishing_key(),
        f64::from_bits(TAG_FALSE),
    );
    if writable_destroyed(stream.get_nanbox_f64()) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let callback = take_pending_writable_finish_callback(stream.get_nanbox_f64());
    if !matches!(err.get_nanbox_f64().to_bits(), TAG_UNDEFINED | TAG_NULL) {
        fail_end(stream.get_nanbox_f64(), callback, err.get_nanbox_f64());
        return f64::from_bits(TAG_UNDEFINED);
    }
    let callback = callback.map(|callback| scope.root_nanbox_f64(callback));
    push_callback_value(stream.get_nanbox_f64(), value.get_nanbox_f64());
    finish_stream(
        stream.get_nanbox_f64(),
        callback.map(|callback| callback.get_nanbox_f64()),
    );
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn ns_write3(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    chunk: f64,
    enc: f64,
    cb: f64,
) -> f64 {
    let stream = this_value(closure, this);
    write_program_chunk(stream, chunk, enc, cb)
}

extern "C" fn ns_end3(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    chunk: f64,
    encoding: f64,
    cb: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(this_value(closure, this));
    finish_stream_with_args(stream.get_nanbox_f64(), chunk, encoding, cb);
    stream.get_nanbox_f64()
}

extern "C" fn ns_cork0(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    cork_stream(this_value(closure, this))
}

extern "C" fn ns_uncork0(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    uncork_stream(this_value(closure, this))
}

fn invoke_writable_write(stream: f64, chunk: f64, enc: f64, len: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(chunk);
    let enc = scope.root_nanbox_f64(enc);
    let callback = scope.root_nanbox_f64(callback);
    // The prototypes' `_write` is a builtin: a stream with no user hook
    // writes through its hidden one (`proto_methods::is_builtin_hook`), and
    // with neither through the builtin, which asks `_writev`.
    let write = scope
        .root_nanbox_f64(crate::runtime_state_key!(b"_write").read_value(stream.get_nanbox_f64()));
    if user_hook_value(write.get_nanbox_f64()).is_none() {
        if let Some(hidden) = writable_hidden_write(stream.get_nanbox_f64()) {
            write.set_nanbox_f64(hidden);
        }
    }
    if !is_callable_value(write.get_nanbox_f64()) {
        throw_missing_stream_method("The _write() method is not implemented");
    }
    set_hidden_value(stream.get_nanbox_f64(), StateData::WritableWriteLen, len);
    set_hidden_value(
        stream.get_nanbox_f64(),
        Slot::WritableWriteCallback,
        callback.get_nanbox_f64(),
    );
    let state = scope.root_nanbox_f64(
        crate::runtime_state_key!(b"_writableState").read_value(stream.get_nanbox_f64()),
    );
    let cb = crate::runtime_state_key!(b"onwrite").read_value(state.get_nanbox_f64());
    let args = [chunk.get_nanbox_f64(), enc.get_nanbox_f64(), cb];
    unsafe {
        let _ = crate::closure::native_call_value_this(
            write.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
            args.as_ptr(),
            args.len(),
        );
    }
}

/// node's `stream._writev(chunks, state.onwrite)`: one write of `len` whose
/// completion, like that of `_write`, is `onwrite`.
fn invoke_writable_writev(stream: f64, chunks: f64, len: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunks = scope.root_nanbox_f64(chunks);
    let callback = scope.root_nanbox_f64(callback);
    set_hidden_value(stream.get_nanbox_f64(), StateData::WritableWriteLen, len);
    set_hidden_value(
        stream.get_nanbox_f64(),
        Slot::WritableWriteCallback,
        callback.get_nanbox_f64(),
    );
    let state = scope.root_nanbox_f64(
        crate::runtime_state_key!(b"_writableState").read_value(stream.get_nanbox_f64()),
    );
    let cb = crate::runtime_state_key!(b"onwrite").read_value(state.get_nanbox_f64());
    let cb = scope.root_nanbox_f64(cb);
    let Some(writev) = writable_hidden_writev(stream.get_nanbox_f64()) else {
        return;
    };
    let args = [chunks.get_nanbox_f64(), cb.get_nanbox_f64()];
    unsafe {
        let _ = crate::closure::native_call_value_this(
            writev,
            crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
            args.as_ptr(),
            args.len(),
        );
    }
}

fn writable_write_after_end_error() -> f64 {
    let msg = b"write after end";
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_STREAM_WRITE_AFTER_END");
    let err = crate::error::js_error_new_with_message(s);
    crate::value::js_nanbox_pointer(err as i64)
}

fn already_finished_error() -> f64 {
    let msg = b"Cannot call end after a stream was finished";
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_STREAM_ALREADY_FINISHED");
    let err = crate::error::js_error_new_with_message(s);
    crate::value::js_nanbox_pointer(err as i64)
}

fn readable_default_read_error() -> f64 {
    let msg = b"The _read() method is not implemented";
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_METHOD_NOT_IMPLEMENTED");
    let err = crate::error::js_error_new_with_message(s);
    crate::value::js_nanbox_pointer(err as i64)
}

fn push_callback_value(stream: f64, value: f64) {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_null() && !jsval.is_undefined() {
        let _ = push_chunk(stream, value);
    }
}

#[cold]
fn throw_missing_stream_method(message: &str) -> ! {
    let s = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_METHOD_NOT_IMPLEMENTED");
    crate::exception::throw_core(crate::error::CoreError::error(s))
}

#[cold]
fn throw_writable_null_chunk() -> ! {
    let msg = b"May not write null values to stream";
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_STREAM_NULL_VALUES");
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

#[cold]
fn throw_readable_from_invalid_iterable(value: f64) -> ! {
    let message = format!(
        "The \"iterable\" argument must be an instance of Iterable. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn normalize_write_args(stream: f64, chunk: f64, enc: f64, cb: f64) -> (f64, f64, f64) {
    let (encoding, callback) = if is_callable_value(enc) {
        (f64::from_bits(TAG_NULL), enc)
    } else {
        (enc, cb)
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let (chunk, encoding) = normalize_writable_write_chunk(stream, chunk, encoding);
    (chunk, encoding, callback.get_nanbox_f64())
}

fn normalize_writable_write_chunk(stream: f64, chunk: f64, encoding: f64) -> (f64, f64) {
    // Object mode passes both on as they are, except to a codec: a number is a
    // flush record there ([`native_hooks::begin_write`]).
    if has_truthy_hidden(stream, hidden_writable_object_mode_key())
        && native_hooks::native_write_target(stream).is_none()
    {
        return (chunk, encoding);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(chunk);
    let encoding = scope.root_nanbox_f64(encoding);
    if !matches!(encoding.get_nanbox_u64(), TAG_UNDEFINED | TAG_NULL)
        && !has_truthy_hidden(stream.get_nanbox_f64(), hidden_writable_object_mode_key())
    {
        let (chunk, encoding) = (chunk.get_nanbox_f64(), encoding.get_nanbox_f64());
        crate::validators::validate_write_encoding(chunk, encoding);
    }
    let value = JSValue::from_bits(chunk.get_nanbox_f64().to_bits());
    if value.is_any_string() {
        let encoding =
            normalize_writable_string_encoding(stream.get_nanbox_f64(), encoding.get_nanbox_f64());
        if !writable_should_decode_string(stream.get_nanbox_f64()) {
            return (chunk.get_nanbox_f64(), encoding);
        }
        let enc_tag = crate::buffer::js_encoding_tag_from_value(encoding);
        let bits = chunk.get_nanbox_f64().to_bits();
        let buf = crate::buffer::js_buffer_from_value(bits as i64, enc_tag);
        let buf = scope.root_nanbox_f64(box_pointer(buf as *const u8));
        let name = literal_string_value(b"buffer");
        return (buf.get_nanbox_f64(), name);
    }
    let raw = raw_ptr_from_value(chunk.get_nanbox_f64());
    if raw >= 0x10000 && crate::buffer::is_registered_buffer(raw) {
        let name = literal_string_value(b"buffer");
        return (chunk.get_nanbox_f64(), name);
    }
    (chunk.get_nanbox_f64(), encoding.get_nanbox_f64())
}

/// `defaultEncoding` stands for a falsy or non-string encoding. In object mode
/// a codec gets the argument as it is, and reads such a string as utf8.
fn normalize_writable_string_encoding(stream: f64, encoding: f64) -> f64 {
    if JSValue::from_bits(encoding.to_bits()).is_any_string()
        && crate::value::js_is_truthy(encoding) != 0
    {
        encoding
    } else if has_truthy_hidden(stream, hidden_writable_object_mode_key()) {
        literal_string_value(b"utf8")
    } else {
        writable_default_encoding(stream)
    }
}

fn writable_should_decode_string(stream: f64) -> bool {
    !has_truthy_hidden(stream, hidden_writable_object_mode_key())
        && has_truthy_hidden(stream, hidden_writable_decode_strings_key())
}

fn writable_default_encoding(stream: f64) -> f64 {
    get_hidden_value(stream, hidden_writable_default_encoding_key())
        .unwrap_or_else(|| literal_string_value(b"utf8"))
}

fn writable_backpressure_return(stream: f64) -> f64 {
    let len = writable_length(stream);
    let hwm = get_hidden_value(stream, StateData::WritableHwm).unwrap_or(16384.0);
    let ok = len < hwm || len == 0.0;
    // Only 'drain' clears it: an earlier write may have been refused.
    if !ok {
        set_writable_need_drain(stream, true);
    }
    f64::from_bits(if ok { TAG_TRUE } else { TAG_FALSE })
}

fn writable_chunk_len(stream: f64, chunk: f64) -> f64 {
    if has_truthy_hidden(stream, hidden_writable_object_mode_key()) {
        1.0
    } else {
        chunk_byte_len(chunk) as f64
    }
}

fn emit_writable_chunk(stream: f64, chunk: f64) {
    // Custom Duplex sinks own readable output by calling push(); the generic
    // Perry fallback auto-echoes only when there is no user write sink.
    if has_truthy_hidden(stream, Slot::WritableCustomSink) {
        return;
    }
    if has_truthy_hidden(stream, hidden_readable_flag_key()) {
        if readable_is_flowing(stream) {
            emit_readable_data(stream, chunk);
        } else {
            buffer_pending_readable_chunk(stream, chunk);
        }
    }
}

fn finish_stream(stream: f64, callback: Option<f64>) {
    let pair_peer = get_hidden_value(stream, Slot::DuplexPairPeer);
    // Ending the writable side ends the readable side only for Perry's echo
    // fallback, whose readable output IS the writes (`emit_writable_chunk`).
    // A Duplex with its own sink (`write` option, `fromWeb`) or a pair peer
    // ends its readable side when that side pushes EOF, as node does.
    if pair_peer.is_none() && !has_truthy_hidden(stream, Slot::WritableCustomSink) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let rooted = scope.root_nanbox_f64(stream);
        let callback = callback.map(|cb| scope.root_nanbox_f64(cb));
        if !has_truthy_hidden(rooted.get_nanbox_f64(), hidden_ended_key()) {
            // This EOF is node's `push(null)`, which ends the decoder first.
            flush_readable_decoder(rooted.get_nanbox_f64());
            mark_readable_eof(rooted.get_nanbox_f64());
            refresh_readable_aborted_flag(rooted.get_nanbox_f64());
            // node set `ending` before `final` ran, so a write from this
            // 'readable' listener is a write after end.
            mark_writable_ended(rooted.get_nanbox_f64());
            emit_transform_eof_readable(rooted.get_nanbox_f64());
            finish_stream_after_eof(
                rooted.get_nanbox_f64(),
                callback.map(|cb| cb.get_nanbox_f64()),
            );
            return;
        }
        mark_readable_eof(rooted.get_nanbox_f64());
        refresh_readable_aborted_flag(rooted.get_nanbox_f64());
        finish_stream_after_eof(
            rooted.get_nanbox_f64(),
            callback.map(|cb| cb.get_nanbox_f64()),
        );
        return;
    }
    finish_stream_after_eof(stream, callback);
}

/// node's `onEofChunk` for the `push(null)` a Transform's `final` makes: its
/// readable side is never `sync` outside `_read`, so `'readable'` fires
/// before `end()` returns (`emitReadable_`), ahead of any `'readable'`
/// already queued for a chunk.
fn emit_transform_eof_readable(stream: f64) {
    if is_transform_stream(stream)
        && !read_more::read_is_sync(stream)
        && !stream_destroyed(stream)
        && stream_listener_count_for_event(stream, literal_string_value(b"readable")) > 0
    {
        let _ = emit_stream_event(stream, literal_string_value(b"readable"), &[]);
    }
}

fn finish_stream_after_eof(stream: f64, callback: Option<f64>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let callback = callback.map(|cb| scope.root_nanbox_f64(cb));
    mark_writable_ended(stream);
    let (stream, callback) = (s.get_nanbox_f64(), callback.map(|cb| cb.get_nanbox_f64()));
    if writable_length(stream) > 0.0
        || writable_writing(stream)
        || has_truthy_hidden(stream, Slot::ConstructPending)
    {
        set_pending_writable_finish_callback(stream, callback);
        return;
    }
    schedule_writable_finish_then_transform_end(stream, callback);
}

fn finish_stream_with_args(stream: f64, chunk: f64, encoding: f64, cb: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_nanbox_f64(stream);
    let (chunk, encoding, callback) = normalize_end_args(chunk, encoding, cb);
    let callback = callback.map(|cb| scope.root_nanbox_f64(cb));
    let callback = || callback.as_ref().map(|cb| cb.get_nanbox_f64());
    let ended = writable_side_ended(stream);
    let refused = has_end_chunk(chunk) && (ended || writable_destroyed(stream));
    if has_end_chunk(chunk) {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let _ = write_program_chunk(stream, chunk, encoding, undefined);
    }
    flush_writable_buffered(s.get_nanbox_f64());
    let stream = s.get_nanbox_f64();
    if refused || ended || stream_errored(stream) {
        if let Some(callback) = callback() {
            end_without_ending(stream, callback, refused, ended);
        }
        return;
    }
    start_to_end(&s);
    // node adds the callback last: a `_final` that failed already gives its
    // error to a tick, behind the events of the stream.
    if let Some(callback) = callback() {
        let stream = s.get_nanbox_f64();
        if let Some(err) = writable_errored_value(stream).filter(|_| stream_errored(stream)) {
            queue_refused_callback(callback, err);
        } else {
            join_pending_writable_finish_callback(stream, callback);
        }
    }
}

fn start_to_end(s: &crate::gc::RuntimeHandle<'_>) {
    let stream = s.get_nanbox_f64();
    // node's `needFinish`: a destroyed stream runs no `_final` or flush and
    // emits no 'finish'.
    if writable_destroyed(stream) {
        mark_writable_ended(stream);
        return;
    }
    // G2: a transform's flush (or a native stream's Final step) runs only once
    // every write has completed, as node's prefinish does.
    if is_transform_stream(stream) && (writable_length(stream) > 0.0 || writable_writing(stream)) {
        // node's `ending`: no more writes, `writableEnded` reads true, but the
        // readable side stays open for the outputs still to come.
        set_visible_writable_ended(s.get_nanbox_f64(), true);
        set_visible_writable(s.get_nanbox_f64(), false);
        set_hidden_value(
            s.get_nanbox_f64(),
            hidden_transform_end_pending_key(),
            f64::from_bits(TAG_TRUE),
        );
        return;
    }
    if !finish_transform_stream(s.get_nanbox_f64(), None) {
        finish_stream(s.get_nanbox_f64(), None);
    }
}

/// The callback of an `end()` that does not start to end the stream.
fn end_without_ending(stream: f64, callback: f64, refused: bool, ended: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let error = if refused && ended {
        writable_write_after_end_error()
    } else if refused {
        writable_destroyed_error("write")
    } else if has_truthy_hidden(stream, hidden_finish_emitted_key()) {
        already_finished_error()
    } else if writable_destroyed(stream) {
        writable_destroyed_error("end")
    } else if stream_errored(stream) {
        writable_errored_value(stream).unwrap_or(f64::from_bits(TAG_UNDEFINED))
    } else {
        return join_pending_writable_finish_callback(stream, callback.get_nanbox_f64());
    };
    queue_refused_callback(callback.get_nanbox_f64(), error);
}

fn normalize_end_args(chunk: f64, encoding: f64, cb: f64) -> (f64, f64, Option<f64>) {
    if is_callable_value(chunk) {
        return (
            f64::from_bits(TAG_UNDEFINED),
            f64::from_bits(TAG_UNDEFINED),
            Some(chunk),
        );
    }
    if is_callable_value(encoding) {
        return (chunk, f64::from_bits(TAG_NULL), Some(encoding));
    }
    let callback = if is_callable_value(cb) {
        Some(cb)
    } else {
        None
    };
    (chunk, encoding, callback)
}

fn has_end_chunk(chunk: f64) -> bool {
    let value = JSValue::from_bits(chunk.to_bits());
    !value.is_null() && !value.is_undefined()
}

fn stream_value_from_handle(stream_handle: i64) -> f64 {
    if stream_handle == 0 {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        // A stream handle may be an id: the unknown-word constructor routes it.
        let stream = crate::value::js_nanbox_pointer(stream_handle);
        follow_replaced_state(stream);
        stream
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_emit(stream_handle: i64, event: f64, arg: f64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_emit_value(stream, event, arg) {
        return result;
    }
    let mut args = crate::array::js_array_alloc(0);
    if arg.to_bits() != TAG_UNDEFINED {
        args = crate::array::js_array_push_f64(args, arg);
    }
    emit_stream_event_from_array(stream, event, args)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_emit_args(
    stream_handle: i64,
    event: f64,
    args_ptr: i64,
) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    let first_arg = if args_ptr == 0 {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        let args = args_ptr as *mut crate::array::ArrayHeader;
        if crate::array::js_array_length(args) > 0 {
            f64::from_bits(crate::array::js_array_get(args, 0).bits())
        } else {
            f64::from_bits(TAG_UNDEFINED)
        }
    };
    if let Some(result) = crate::fs_hook_slots::utf8_stream_emit_value(stream, event, first_arg) {
        return result;
    }
    emit_stream_event_from_array(stream, event, args_ptr as *const crate::array::ArrayHeader)
}

/// `readable.push(chunk)` on a typed stream instance (#1539). Tracks the
/// buffered byte count and returns `true` while it stays below the stream's
/// highWaterMark, `false` once it reaches/exceeds it — Node's backpressure
/// signal. The hidden buffered/hwm fields are seeded by `init_readable_state`
/// at construction. Pushing `null`/`undefined` (EOF) returns `false`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_push_encoded(
    stream_handle: i64,
    chunk: f64,
    encoding: f64,
) -> f64 {
    push_chunk_as(
        stream_value_from_handle(stream_handle),
        chunk,
        chunk_encoding_tag(encoding),
    )
}

pub fn js_node_stream_method_push(stream_handle: i64, chunk: f64) -> f64 {
    push_chunk(stream_value_from_handle(stream_handle), chunk)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_unshift_encoded(
    stream_handle: i64,
    chunk: f64,
    encoding: f64,
) -> f64 {
    unshift_chunk(
        stream_value_from_handle(stream_handle),
        chunk,
        chunk_encoding_tag(encoding),
    )
}

/// `stream.readableHighWaterMark` property getter on a typed instance
/// (#1539). Returns the effective readable highWaterMark stored at
/// construction (default 16384).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable_hwm(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    get_hidden_value(stream, StateData::ReadableHwm).unwrap_or(16384.0)
}

/// `stream.readableLength` property getter on a typed instance.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable_length(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0)
}

/// `stream.readableObjectMode` property getter on a typed instance.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable_object_mode(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    get_hidden_value(stream, Slot::ReadableObjectMode).unwrap_or_else(|| f64::from_bits(TAG_FALSE))
}

/// `stream.readable` property getter on a typed readable-side instance.
/// Mirrors `Readable.isReadable(stream)` for the current stub state.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable(stream_handle: i64) -> f64 {
    js_node_stream_is_readable(stream_value_from_handle(stream_handle))
}

/// `stream.readableEnded` property getter on a typed readable-side instance.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable_ended(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    // Node's `readableEnded` is `endEmitted`; "EOF pushed" is `ended`.
    if has_truthy_hidden(stream, hidden_end_emitted_key()) {
        f64::from_bits(TAG_TRUE)
    } else {
        f64::from_bits(TAG_FALSE)
    }
}

/// `stream.readableEncoding` property getter on typed readable-side instances.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable_encoding(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if get_hidden_value(stream, hidden_readable_flag_key()).is_none() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    readable_encoding_value(stream)
}

/// `stream.writableHighWaterMark` property getter on a typed instance
/// (#1539).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_writable_hwm(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    get_hidden_value(stream, StateData::WritableHwm).unwrap_or(16384.0)
}

/// `stream.writableLength` property getter on a typed instance.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_writable_length(stream_handle: i64) -> f64 {
    writable_length(stream_value_from_handle(stream_handle))
}

/// `stream.writableNeedDrain` property getter on a typed instance.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_writable_need_drain(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    f64::from_bits(if writable_need_drain(stream) {
        TAG_TRUE
    } else {
        TAG_FALSE
    })
}

/// `stream.writableObjectMode` property getter on a typed instance.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_writable_object_mode(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    get_hidden_value(stream, Slot::WritableObjectMode).unwrap_or_else(|| f64::from_bits(TAG_FALSE))
}

/// `stream.readableAborted` property getter on a typed readable-side instance.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable_aborted(stream_handle: i64) -> f64 {
    readable_aborted_value(stream_value_from_handle(stream_handle))
}

/// `stream.closed` property getter on typed stream instances.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_closed(stream_handle: i64) -> f64 {
    constructors::bool_value(readable_side_flag(
        stream_value_from_handle(stream_handle),
        Slot::Closed,
    ))
}

/// `stream.errored` property getter on typed stream instances.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_errored(stream_handle: i64) -> f64 {
    errored_value(stream_value_from_handle(stream_handle)).unwrap_or(f64::from_bits(TAG_NULL))
}

/// `stream.readableDidRead` property getter on typed readable-side instances.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable_did_read(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    f64::from_bits(if has_truthy_hidden(stream, hidden_disturbed_key()) {
        TAG_TRUE
    } else {
        TAG_FALSE
    })
}

/// `stream.writableCorked` property getter on a typed writable-side instance.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_writable_corked(stream_handle: i64) -> f64 {
    writable_corked_count(stream_value_from_handle(stream_handle))
}

/// `stream.writable` property getter on typed writable-side instances.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_writable(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if get_hidden_value(stream, hidden_writable_flag_key()).is_none() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let unavailable = writable_side_ended(stream)
        || writable_destroyed(stream)
        || writable_errored_value(stream).is_some();
    f64::from_bits(if unavailable { TAG_FALSE } else { TAG_TRUE })
}

/// `stream.writableEnded` property getter on typed writable-side instances.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_writable_ended(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if get_hidden_value(stream, hidden_writable_flag_key()).is_none() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    f64::from_bits(if writable_side_ended(stream) {
        TAG_TRUE
    } else {
        TAG_FALSE
    })
}

/// `stream.writableFinished` property getter on typed writable-side instances.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_writable_finished(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if get_hidden_value(stream, hidden_writable_flag_key()).is_none() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    f64::from_bits(if has_truthy_hidden(stream, hidden_finish_emitted_key()) {
        TAG_TRUE
    } else {
        TAG_FALSE
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_allow_half_open(stream_handle: i64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    get_hidden_value(stream, crate::runtime_state_key!(b"allowHalfOpen"))
        .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_read(stream_handle: i64, n: f64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    async_iterator::note_direct_read(stream);
    read_and_emit(stream, n)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_set_encoding(stream_handle: i64, encoding: f64) -> f64 {
    set_readable_encoding(stream_value_from_handle(stream_handle), encoding)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_resume(stream_handle: i64) -> f64 {
    resume_readable_stream(stream_value_from_handle(stream_handle))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_pause(stream_handle: i64) -> f64 {
    pause_readable_stream(stream_value_from_handle(stream_handle))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_is_paused(stream_handle: i64) -> f64 {
    f64::from_bits(
        if readable_is_paused(stream_value_from_handle(stream_handle)) {
            TAG_TRUE
        } else {
            TAG_FALSE
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_readable_flowing(stream_handle: i64) -> f64 {
    readable_flowing_value(stream_value_from_handle(stream_handle))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_pipe(stream_handle: i64, dest: f64, options: f64) -> f64 {
    if pipe_destination_is_missing(dest) {
        throw_readable_pipe_missing_destination();
    }
    let stream = stream_value_from_handle(stream_handle);
    pipe_stream_to_destination(stream, dest, pipe_options_end(options))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_unpipe(stream_handle: i64, dest: f64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if dest.to_bits() == TAG_UNDEFINED {
        unpipe_all_destinations(stream);
    } else {
        unpipe_destination(stream, dest);
    }
    stream
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_write(
    stream_handle: i64,
    chunk: f64,
    enc: f64,
    cb: f64,
) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_write_value(stream, chunk) {
        return result;
    }
    write_program_chunk(stream, chunk, enc, cb)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_write3(
    stream_handle: i64,
    chunk: f64,
    enc: f64,
    cb: f64,
) -> f64 {
    js_node_stream_method_write(stream_handle, chunk, enc, cb)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_end(stream_handle: i64, chunk: f64) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_end_value(stream, chunk) {
        return result;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    finish_stream_with_args(
        stream.get_nanbox_f64(),
        chunk,
        f64::from_bits(TAG_UNDEFINED),
        f64::from_bits(TAG_UNDEFINED),
    );
    stream.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_end3(
    stream_handle: i64,
    chunk: f64,
    encoding: f64,
    cb: f64,
) -> f64 {
    let stream = stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_end_value(stream, chunk) {
        return result;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    finish_stream_with_args(stream.get_nanbox_f64(), chunk, encoding, cb);
    stream.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_cork(stream_handle: i64) -> f64 {
    cork_stream(stream_value_from_handle(stream_handle))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_uncork(stream_handle: i64) -> f64 {
    uncork_stream(stream_value_from_handle(stream_handle))
}

// Topical sub-modules split out of this file for the 2000-line file-size
// gate (#1987). Each child does `use super::*` for the shared constants and
// helpers; this file re-globs them with `pub use` so existing call sites keep
// resolving by bare name AND the `pub extern "C"` FFI entry points stay
// reachable at `perry_runtime::node_stream::*` for the other crates (e.g.
// perry-stdlib). Glob re-export caps each item at its own visibility, so the
// `pub(super)` helpers remain crate-internal.
#[path = "node_stream_keys.rs"]
mod keys;
use keys::*;

#[path = "node_stream_dispatch.rs"]
pub(crate) mod dispatch;
pub(crate) use dispatch::*;

#[path = "node_stream_iter_helpers.rs"]
mod iter_helpers;
use iter_helpers::*;

mod operators;

#[path = "node_stream_rooted_values.rs"]
mod rooted_values;
use rooted_values::*;

#[path = "node_stream_pipeline.rs"]
mod pipeline;
use pipeline::*;

#[path = "node_stream_readwrite.rs"]
mod readwrite;
pub use readwrite::*;

mod compose;
pub(crate) mod eos;
mod live_pipeline;
mod read_more;
#[path = "node_stream_readable_read.rs"]
mod readable_read;
use read_more::{
    cancel_readable_event, maybe_read_more, note_push, queue_readable_event, read_ahead,
    read_in_flight, read_is_sync, schedule_readable_event,
};
use readable_read::*;

#[path = "node_stream_compose_live.rs"]
mod compose_live;
use compose_live::*;

#[path = "node_stream_state_view.rs"]
mod state_view;
use state_view::*;
pub(crate) use state_view::{birth_high_water_mark, set_reading_more_on_sealed_state};

#[path = "node_stream_json.rs"]
mod json_stream;
pub(crate) use json_stream::*;

#[path = "node_stream_constructors.rs"]
mod constructors;
pub(crate) use constructors::{
    init_readable_in_slots, init_readable_native, note_birth_carriers, pipeline_with_options,
};
pub(crate) mod http_incoming;
pub use constructors::*;

#[path = "node_stream_keepalive.rs"]
mod keepalive;

#[path = "node_stream_destroy_state.rs"]
mod destroy_state;

mod file_stream;
pub(crate) mod native_hooks;
mod proto_methods;
mod state_record;
pub(crate) use constructors::instance_birth;
pub(crate) use file_stream::{adopt_file_stream_overrides, file_stream_id, set_file_stream_id};
pub(crate) use proto_methods::{
    build_legacy_stream_prototype, build_passthrough_prototype, build_stream_prototype,
    is_builtin_stream_method, stream_prototype_value, user_hook_value, StreamProto,
};
use state_record::*;
pub(crate) use state_record::{
    follow_replaced_state, is_stream_record_word, js_node_http_request_lean_flags,
    mark_http_incoming, record_alias_word, response_own_state, store_record_alias_word,
};
#[cfg(test)]
pub(crate) use state_record::{
    js_node_http_request_set_lean_flags, test_read_inert_slot, test_record_slot_bits,
    test_write_inert_slot,
};
mod write_state;
pub use constructors::{init_transform_in_place, init_writable_payload_in_place};
use write_state::*;
pub(crate) use write_state::{
    queue_refused_callback, queue_write_callback, writable_destroyed_error,
};

#[cfg(test)]
#[path = "node_stream/read_consume_tests.rs"]
mod read_consume_tests;
#[cfg(test)]
mod readable_eof_tests;

#[cfg(test)]
#[path = "node_stream_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "node_stream_tests_extra.rs"]
mod tests_extra;

#[cfg(test)]
#[path = "node_stream_state_tests.rs"]
mod state_tests;

/// `stream.<name>.bind(stream)`: a stream method as a value that keeps its
/// receiver. G1 puts the methods on the prototypes, so a method read off an
/// instance is node's unbound function; tests that call it detached bind it,
/// as JS code must.
#[cfg(test)]
pub(super) fn bound_method(stream: f64, name: &'static [u8]) -> f64 {
    let method = crate::object::js_object_get_field_by_name_f64(
        raw_ptr_from_value(stream) as *const crate::object::ObjectHeader,
        hidden_key(name),
    );
    unsafe { crate::closure::js_function_bind(method, [stream].as_ptr(), 1) }
}

/// The bytes of a stream chunk (Buffer, typed array or string), for runtime
/// consumers outside node:stream (child_process exec output).
pub(crate) fn chunk_bytes(value: f64, out: &mut Vec<u8>) {
    append_chunk_bytes(value, out, 0);
}

/// Test seams for `gc::tests::native_payload_streams`.
#[cfg(test)]
pub(crate) fn test_append_chunk_bytes(value: f64, out: &mut Vec<u8>) {
    append_chunk_bytes(value, out, 0);
}

#[cfg(test)]
pub(crate) fn test_buffer_value_from_bytes(bytes: &[u8]) -> f64 {
    buffer_value_from_bytes(bytes)
}
