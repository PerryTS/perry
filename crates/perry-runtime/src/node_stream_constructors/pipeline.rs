//! node:stream — `Duplex.from`, `compose`, `finished`, `pipeline` and
//! `duplexPair` (split out of node_stream_constructors.rs for the 2000-line
//! file-size gate, #1987).
use super::builders::{read_from, set_from_destroy};
use super::*;
use crate::closure::{js_closure_get_capture_f64, ClosureHeader};

/// The Duplex of `Duplex.from`. A side it has no body for was never open, as
/// with the constructor option: the other side's end closes the stream. Its
/// writable side is in object mode when `sink` is.
fn duplex_from_sides(readable: bool, sink: Option<f64>) -> f64 {
    let on = |on| f64::from_bits(if on { TAG_TRUE } else { TAG_FALSE });
    let scope = crate::gc::RuntimeHandleScope::new();
    let sink = sink.map(|sink| scope.root_nanbox_f64(sink));
    let options = crate::object::js_object_alloc_plain(4);
    let options = scope.root_nanbox_f64(box_pointer(options.cast()));
    if readable {
        crate::runtime_state_key!(b"readableObjectMode")
            .write_value(options.get_nanbox_f64(), on(true));
        crate::runtime_state_key!(b"readableHighWaterMark")
            .write_value(options.get_nanbox_f64(), 1.0);
    } else {
        crate::runtime_state_key!(b"readable").write_value(options.get_nanbox_f64(), on(false));
    }
    if let Some(sink) = &sink {
        let mode = crate::runtime_state_key!(b"writableObjectMode");
        let objects = mode.read_value(sink.get_nanbox_f64());
        let objects = on(crate::value::js_is_truthy(objects) != 0);
        mode.write_value(options.get_nanbox_f64(), objects);
    } else {
        crate::runtime_state_key!(b"writable").write_value(options.get_nanbox_f64(), on(false));
    }
    js_node_stream_duplex_new(options.get_nanbox_f64())
}

/// The stream a `Duplex.from` reads.
const DUPLEX_SOURCE_KEY: &[u8] = b"duplexSourceReadable";

/// The stream a `Duplex.from` writes to.
const DUPLEX_SINK_KEY: &[u8] = b"duplexWrappedWritable";

/// The source or the sink failed: so does the Duplex, in use or not.
extern "C" fn duplex_half_failed(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
) -> f64 {
    destroy_stream(js_closure_get_capture_f64(closure, 0), err);
    f64::from_bits(TAG_UNDEFINED)
}

/// The source or the sink closed. Before its end, that fails the Duplex too.
extern "C" fn duplex_half_closed(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let duplex = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let half = js_closure_get_capture_f64(closure, 1);
    let early = if js_closure_get_capture_f64(closure, 2).to_bits() == TAG_TRUE {
        !sink_finished(half)
    } else {
        source_closed_before_end(half)
    };
    if early {
        let err = pipeline_premature_close_error();
        destroy_stream(duplex.get_nanbox_f64(), err);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `eos()` on the source or the sink of a `Duplex.from`.
fn watch_duplex_half(
    duplex: &crate::gc::RuntimeHandle<'_>,
    half: &crate::gc::RuntimeHandle<'_>,
    is_sink: bool,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let failed = rooted_closure(
        &scope,
        crate::fn_info!(duplex_half_failed, 1; with_declared(1)),
        &[duplex],
    );
    destination_listener(
        half.get_nanbox_f64(),
        b"error",
        failed.get_nanbox_f64(),
        false,
    );
    let is_sink = scope.root_nanbox_f64(f64::from_bits(if is_sink { TAG_TRUE } else { TAG_FALSE }));
    let closed = rooted_closure(
        &scope,
        crate::fn_info!(duplex_half_closed, 0),
        &[duplex, half, &is_sink],
    );
    destination_listener(
        half.get_nanbox_f64(),
        b"close",
        closed.get_nanbox_f64(),
        false,
    );
}

/// node's `destroyer(sink, err)`: a sink that has not finished is aborted.
pub(super) fn destroy_duplex_sink(duplex: f64, err: f64) {
    let Some(sink) = get_hidden_value(duplex, crate::runtime_state_key!(DUPLEX_SINK_KEY)) else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let sink = scope.root_nanbox_f64(sink);
    let err = scope.root_nanbox_f64(err);
    if sink_finished(sink.get_nanbox_f64()) {
        return;
    }
    let err = if matches!(err.get_nanbox_u64(), TAG_NULL | TAG_UNDEFINED) {
        abort_error()
    } else {
        err.get_nanbox_f64()
    };
    let err = scope.root_nanbox_f64(err);
    if has_own_machinery(sink.get_nanbox_f64()) {
        // A sink that failed calls its write callbacks, which bring us here,
        // before its `'error'` listeners. A second destroy would drop those.
        let destroyed = crate::runtime_state_key!(b"destroyed").read_value(sink.get_nanbox_f64());
        if crate::value::js_is_truthy(destroyed) == 0 {
            let destroy = crate::runtime_state_key!(b"destroy");
            unsafe {
                destroy.call_value(sink.get_nanbox_f64(), [err.get_nanbox_f64()].as_ptr(), 1)
            };
        }
    } else {
        destroy_stream(sink.get_nanbox_f64(), err.get_nanbox_f64());
    }
}

/// A sink that is no stream of this module, such as an fs.WriteStream: it is
/// driven through its public methods.
fn has_own_machinery(sink: f64) -> bool {
    object_ptr_from_value(sink).is_some() && !is_classic_stream_instance_value(sink)
}

fn sink_finished(sink: f64) -> bool {
    if has_own_machinery(sink) {
        let finished = crate::runtime_state_key!(b"writableFinished").read_value(sink);
        crate::value::js_is_truthy(finished) != 0
    } else {
        has_truthy_hidden(sink, hidden_finish_emitted_key())
    }
}

/// node's `destroyer(source, err)`: a source the Duplex did not read to its end
/// is aborted. `false` when the Duplex does not read a stream.
pub(super) fn destroy_duplex_source(duplex: f64, err: f64) -> bool {
    let Some(source) = get_hidden_value(duplex, crate::runtime_state_key!(DUPLEX_SOURCE_KEY))
    else {
        return false;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let unfinished = !has_truthy_hidden(duplex, hidden_end_emitted_key());
    let err = if unfinished && matches!(err.to_bits(), TAG_NULL | TAG_UNDEFINED) {
        abort_error()
    } else {
        err
    };
    destroy_stream(source.get_nanbox_f64(), err);
    true
}

fn attach_duplex_readable_source(duplex: f64, source: f64) {
    // The source's iterator and `_read` are user code, which can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let duplex = scope.root_nanbox_f64(duplex);
    let source = scope.root_nanbox_f64(source);
    // A stream is read through its iterator: its buffer is not all of it.
    if is_classic_stream_instance_value(source.get_nanbox_f64())
        && js_node_stream_has_readable_side(source.get_nanbox_f64())
    {
        // It can fail before the first read, so the source gets a listener now.
        let held = super::super::async_iterator::held_readable_iterator(source.get_nanbox_f64());
        if let Some(iterator) =
            held.or_else(|| crate::array::call_symbol_async_iterator(source.get_nanbox_f64()))
        {
            let iterator = scope.root_nanbox_f64(iterator);
            watch_duplex_half(&duplex, &source, false);
            set_hidden_value(
                duplex.get_nanbox_f64(),
                crate::runtime_state_key!(DUPLEX_SOURCE_KEY),
                source.get_nanbox_f64(),
            );
            source.set_nanbox_f64(iterator.get_nanbox_f64());
        }
    }
    if is_invalid_readable_from_input(source.get_nanbox_f64()) {
        // A promise: its value is the one chunk.
        match collect_pipeline_chunks(source.get_nanbox_f64()) {
            Ok(chunks) => source.set_nanbox_f64(chunks),
            Err(err) => {
                destroy_stream(duplex.get_nanbox_f64(), err);
                return;
            }
        }
    }
    read_from(duplex.get_nanbox_f64(), source.get_nanbox_f64());
}

fn node_stream_duplex_from_source_chunks(source: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let duplex = scope.root_nanbox_f64(duplex_from_sides(true, None));
    attach_duplex_readable_source(duplex.get_nanbox_f64(), source.get_nanbox_f64());
    duplex.get_nanbox_f64()
}

pub(super) extern "C" fn duplex_from_writable_write_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
    encoding: f64,
    cb: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let writable = js_closure_get_capture_f64(closure, 0);
    if has_own_machinery(writable) {
        let args = [chunk, encoding, cb];
        return unsafe {
            crate::runtime_state_key!(b"write").call_value(writable, args.as_ptr(), args.len())
        };
    }
    js_node_stream_method_write(raw_ptr_from_value(writable) as i64, chunk, encoding, cb)
}

pub(super) extern "C" fn duplex_from_writable_final_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    cb: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // `end` runs the writable's `_final` and listeners, which can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let writable = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let cb = scope.root_nanbox_f64(cb);
    // The Duplex finishes when its sink does. A sink that fails instead
    // destroys the Duplex (`watch_duplex_half`), and `cb` is never called.
    let own = has_own_machinery(writable.get_nanbox_f64());
    let waits = (own || is_classic_stream_instance_value(writable.get_nanbox_f64()))
        && !sink_finished(writable.get_nanbox_f64());
    if waits {
        destination_listener(
            writable.get_nanbox_f64(),
            b"finish",
            cb.get_nanbox_f64(),
            false,
        );
    }
    if takes_writes(writable.get_nanbox_f64()) {
        if own {
            let end = crate::runtime_state_key!(b"end");
            unsafe { end.call_value(writable.get_nanbox_f64(), std::ptr::null(), 0) };
        } else {
            js_node_stream_method_end(
                raw_ptr_from_value(writable.get_nanbox_f64()) as i64,
                f64::from_bits(TAG_UNDEFINED),
            );
        }
    }
    if !waits {
        call_listener_args(writable.get_nanbox_f64(), cb.get_nanbox_f64(), &[]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `isWritable(sink)`: not ended and not destroyed.
fn takes_writes(sink: f64) -> bool {
    if has_own_machinery(sink) {
        return crate::runtime_state_key!(b"writable")
            .read_value(sink)
            .to_bits()
            != TAG_FALSE;
    }
    !is_classic_stream_instance_value(sink)
        || (!has_truthy_hidden(sink, Slot::Destroyed)
            && crate::value::js_is_truthy(crate::runtime_state_key!(b"writable").read_value(sink))
                != 0)
}

/// Store the rooted closure `closure` in `target`'s state slot `key`.
fn set_hidden_closure(
    target: &crate::gc::RuntimeHandle<'_>,
    key: Slot,
    closure: &crate::gc::RuntimeHandle<'_>,
) {
    set_hidden_value(target.get_nanbox_f64(), key, closure.get_nanbox_f64());
}

fn install_duplex_from_writable(duplex: f64, writable: f64) {
    if raw_ptr_from_value(duplex) < 0x10000 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let duplex = scope.root_nanbox_f64(duplex);
    let writable = scope.root_nanbox_f64(writable);
    let write = rooted_closure(
        &scope,
        crate::fn_info!(duplex_from_writable_write_callback, 3),
        &[&writable],
    );
    set_hidden_closure(&duplex, hidden_write_key(), &write);

    let final_cb = rooted_closure(
        &scope,
        crate::fn_info!(duplex_from_writable_final_callback, 1),
        &[&writable],
    );
    set_hidden_closure(&duplex, hidden_writable_final_key(), &final_cb);

    set_hidden_value(
        duplex.get_nanbox_f64(),
        Slot::WritableCustomSink,
        f64::from_bits(TAG_TRUE),
    );
    if object_ptr_from_value(writable.get_nanbox_f64()).is_some() {
        set_hidden_value(
            duplex.get_nanbox_f64(),
            crate::runtime_state_key!(DUPLEX_SINK_KEY),
            writable.get_nanbox_f64(),
        );
        set_from_destroy(duplex.get_nanbox_f64());
        watch_duplex_half(&duplex, &writable, true);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_duplex_from_options(body: f64, _opts: f64) -> f64 {
    if crate::object::js_instanceof(body, crate::node_submodules::blob::CLASS_ID_BLOB).to_bits()
        == TAG_TRUE
    {
        // Its bytes are the one chunk.
        let bytes = unsafe {
            crate::runtime_state_key!(b"arrayBuffer").call_value(body, std::ptr::null(), 0)
        };
        return node_stream_duplex_from_source_chunks(bytes);
    }
    if is_fs_write_stream(body)
        || (is_classic_stream_instance_value(body) && !js_node_stream_has_readable_side(body))
    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let writable = scope.root_nanbox_f64(body);
        let open = takes_writes(writable.get_nanbox_f64());
        let sink = open.then(|| writable.get_nanbox_f64());
        let duplex = scope.root_nanbox_f64(duplex_from_sides(false, sink));
        if open {
            install_duplex_from_writable(duplex.get_nanbox_f64(), writable.get_nanbox_f64());
        }
        return duplex.get_nanbox_f64();
    }
    if object_ptr_from_value(body).is_some() && !is_classic_stream_instance_value(body) {
        // Collecting the readable side runs user code that can collect.
        let scope = crate::gc::RuntimeHandleScope::new();
        let body = scope.root_nanbox_f64(body);
        let readable_key = crate::runtime_state_key!(b"readable");
        let readable = match get_hidden_value(body.get_nanbox_f64(), readable_key) {
            Some(readable) => Some(scope.root_nanbox_f64(readable)),
            None => None,
        };
        let writable_key = crate::runtime_state_key!(b"writable");
        let writable = match get_hidden_value(body.get_nanbox_f64(), writable_key) {
            Some(writable) => Some(scope.root_nanbox_f64(writable)),
            None => None,
        };
        if readable.is_some() || writable.is_some() {
            let writable = writable.filter(|sink| takes_writes(sink.get_nanbox_f64()));
            let sink = writable.as_ref().map(|sink| sink.get_nanbox_f64());
            let duplex = scope.root_nanbox_f64(duplex_from_sides(readable.is_some(), sink));
            if let Some(readable) = &readable {
                attach_duplex_readable_source(duplex.get_nanbox_f64(), readable.get_nanbox_f64());
            }
            if let Some(writable) = &writable {
                install_duplex_from_writable(duplex.get_nanbox_f64(), writable.get_nanbox_f64());
            }
            return duplex.get_nanbox_f64();
        }
        return node_stream_duplex_from_source_chunks(body.get_nanbox_f64());
    }

    node_stream_duplex_from_source_chunks(body)
}

/// #1539: `stream.compose(...streams)` chains a sequence of streams or
/// callable stages into one composite Duplex.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_compose(args: *const crate::array::ArrayHeader) -> f64 {
    js_node_stream_compose_args(args)
}

/// Variadic `stream.compose(...)` entry used by bound native-module property
/// reads and by direct named imports through codegen's packed varargs ABI.
pub extern "C" fn js_node_stream_compose_args(args: *const crate::array::ArrayHeader) -> f64 {
    build_node_stream_compose(pipeline_args(args))
}

/// Add the rooted `listener` to `stream`'s `event` listeners.
fn add_rooted_listener(
    stream: &crate::gc::RuntimeHandle<'_>,
    event: &'static [u8],
    listener: &crate::gc::RuntimeHandle<'_>,
) {
    let event = literal_string_value(event);
    add_stream_listener_for_event(stream.get_nanbox_f64(), event, listener.get_nanbox_f64());
}

pub(super) fn add_finished_once_listeners(
    stream: f64,
    callback: f64,
    watch_finish: bool,
    watch_close: bool,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let callback = scope.root_nanbox_f64(callback);
    let not_called = scope.root_nanbox_f64(f64::from_bits(TAG_FALSE));
    let listener = rooted_closure(
        &scope,
        crate::fn_info!(ns_finished_error_false_close, 0; with_declared(0)),
        &[&stream, &callback, &not_called],
    );
    if watch_finish {
        add_rooted_listener(&stream, b"finish", &listener);
    }
    if watch_close {
        add_rooted_listener(&stream, b"close", &listener);
    } else {
        add_finished_error_listener(&stream, &listener);
    }
}

/// `finished()`'s `'error'` listener: the error goes to its callback, once.
/// It stays after that, as node's does, so a later error is not unhandled.
/// Its capture is the completion listener, which holds the once flag.
extern "C" fn ns_finished_error(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let completion = crate::closure::closure_capture_ref(closure, 0) as *mut ClosureHeader;
    if js_closure_get_capture_f64(completion, 2).to_bits() != TAG_TRUE {
        crate::closure::js_closure_set_capture_f64(completion, 2, f64::from_bits(TAG_TRUE));
        let stream = js_closure_get_capture_f64(completion, 0);
        let callback = js_closure_get_capture_f64(completion, 1);
        call_listener_args(stream, callback, &[error]);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Hand the stream's error to the callback of `completion`, one of the
/// listeners above, unless it has run.
fn add_finished_error_listener(
    stream: &crate::gc::RuntimeHandle<'_>,
    completion: &crate::gc::RuntimeHandle<'_>,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let listener = rooted_closure(
        &scope,
        crate::fn_info!(ns_finished_error, 1; with_declared(1)),
        &[completion],
    );
    add_rooted_listener(stream, b"error", &listener);
}

pub(super) fn add_finished_signal_abort_listener(stream: f64, signal: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let signal = scope.root_nanbox_f64(signal);
    let callback = scope.root_nanbox_f64(callback);
    let not_called = scope.root_nanbox_f64(f64::from_bits(TAG_FALSE));
    let listener = rooted_closure(
        &scope,
        crate::fn_info!(ns_finished_signal_abort, 0; with_declared(0)),
        &[&stream, &callback, &not_called, &signal],
    );
    if signal_is_aborted(signal.get_nanbox_f64()) {
        crate::builtins::js_queue_microtask(raw_ptr_from_value(listener.get_nanbox_f64()) as i64);
        return;
    }
    let abort = literal_string_value(b"abort");
    let Some(signal_obj) = object_ptr_from_value(signal.get_nanbox_f64()) else {
        return;
    };
    crate::event_target_hook_slots::js_abort_signal_add_listener(
        signal_obj,
        abort,
        listener.get_nanbox_f64(),
    );
}

pub(super) fn add_finished_cleanup_completion_listener(stream: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let callback = scope.root_nanbox_f64(callback);
    let not_called = scope.root_nanbox_f64(f64::from_bits(TAG_FALSE));
    let listener = rooted_closure(
        &scope,
        crate::fn_info!(ns_finished_default_completion, 0; with_declared(0)),
        &[&stream, &callback, &not_called],
    );
    add_rooted_listener(&stream, b"end", &listener);
    add_rooted_listener(&stream, b"finish", &listener);
    add_finished_error_listener(&stream, &listener);
    add_rooted_listener(&stream, b"close", &listener);
    let has = |slot| has_truthy_hidden(stream.get_nanbox_f64(), slot);
    // An empty stream whose end nobody read is not closed in node.
    if js_node_stream_has_readable_side(stream.get_nanbox_f64())
        && readable_side_flag(stream.get_nanbox_f64(), Slot::Closed)
        && (!has(Slot::EndEmitted) || has(Slot::Disturbed))
    {
        let job = rooted_closure(
            &scope,
            crate::fn_info!(ns_finished_closed_before, 0),
            &[&listener],
        );
        crate::builtins::js_queue_next_tick(raw_ptr_from_value(job.get_nanbox_f64()) as i64);
    }
}

/// `stream.finished(stream, [options], cb)` callback form. This slice covers
/// focused option paths:
///
/// - `{ error: false }`: do not install an error listener, but `close` still
///   observes the stream's stored error and calls the callback.
/// - `{ readable: false }`: ignore the readable side and call back when the
///   writable side emits `finish`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_finished(args: *const crate::array::ArrayHeader) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = rooted_args_copy(&scope, args);
    let len = rooted_array_len(&args);
    if len < 2 {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let stream = scope.root_nanbox_f64(rooted_array_at(&args, 0));
    let options = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    let callback = scope.root_nanbox_f64(rooted_array_at(&args, 1));
    if len >= 3 && is_pipeline_options_arg(rooted_array_at(&args, 1)) {
        options.set_nanbox_f64(rooted_array_at(&args, 1));
        callback.set_nanbox_f64(rooted_array_at(&args, 2));
    }
    if !is_callable_value(callback.get_nanbox_f64()) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    follow_replaced_state(stream.get_nanbox_f64());
    let error_key = crate::runtime_state_key!(b"error");
    let watch_close = get_hidden_value(options.get_nanbox_f64(), error_key)
        .is_some_and(|v| v.to_bits() == TAG_FALSE);
    let readable_key = crate::runtime_state_key!(b"readable");
    let watch_finish = get_hidden_value(options.get_nanbox_f64(), readable_key)
        .is_some_and(|v| v.to_bits() == TAG_FALSE);
    if watch_close || watch_finish {
        add_finished_once_listeners(
            stream.get_nanbox_f64(),
            callback.get_nanbox_f64(),
            watch_finish,
            watch_close,
        );
    } else {
        // The default callback form observes normal stream completion too.
        // A shared once-guard makes the first terminal event sufficient for
        // this lightweight stream model and prevents the duplex sequence
        // (`finish`, `end`, `close`) from invoking the callback repeatedly.
        add_finished_cleanup_completion_listener(
            stream.get_nanbox_f64(),
            callback.get_nanbox_f64(),
        );
    }
    if let Some(signal) = options_signal(options.get_nanbox_f64()) {
        add_finished_signal_abort_listener(
            stream.get_nanbox_f64(),
            signal,
            callback.get_nanbox_f64(),
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `stream.pipeline(...streams, cb)` wires classic streams end-to-end and
/// invokes the callback once on success or on the first observed error.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_pipeline(args: *const crate::array::ArrayHeader) -> f64 {
    // `Readable.from`, the listener allocations, the `'pipe'`/`'resume'`
    // listeners and each stage's `_read` can all collect, so the stage list is
    // a rooted GC array and every stage is read from it just before use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = rooted_args_copy(&scope, args);
    let mut len = rooted_array_len(&args);
    if len == 0 {
        throw_pipeline_missing_streams();
    }

    let callback = scope.root_nanbox_f64(rooted_array_at(&args, len - 1));
    if !is_callable_value(callback.get_nanbox_f64()) {
        throw_pipeline_callback_required(callback.get_nanbox_f64());
    }
    len -= 1;

    let options = PipelineOptions {
        end_final: true,
        signal: None,
    };
    if len > 0 && is_pipeline_options_arg(rooted_array_at(&args, len - 1)) {
        throw_pipeline_invalid_body(rooted_array_at(&args, len - 1));
    }

    let stages = if len == 1 && is_array_like_value(rooted_array_at(&args, 0)) {
        let list = scope.root_nanbox_f64(rooted_array_at(&args, 0));
        rooted_array_copy(&scope, &list, u32::MAX)
    } else {
        rooted_array_copy(&scope, &args, len)
    };
    let len = rooted_array_len(&stages);
    if len < 2 {
        throw_pipeline_missing_streams();
    }
    for i in 0..len {
        // A LazyTransform (crypto Cipheriv / Decipheriv) carries no stream
        // flags until first use; the stage checks and the wiring read them.
        ensure_lazy_stream(rooted_array_at(&stages, i));
        follow_replaced_state(rooted_array_at(&stages, i));
        // node's `Duplex.from` refuses a later stage that is none of a
        // stream, function, iterable, promise or `{ readable, writable }`:
        // wiring it would leave the pipeline waiting forever.
        if i > 0 && is_invalid_pipeline_stage(rooted_array_at(&stages, i)) {
            throw_pipeline_invalid_body(rooted_array_at(&stages, i));
        }
    }

    let collected = pipeline_needs_collected_path(&stages);
    if refuse_closed_destinations(&stages, &callback, collected) {
        return rooted_array_at(&stages, len - 1);
    }
    if collected {
        return run_collected_pipeline(&stages, &callback, options);
    }

    let source = normalize_pipeline_source(rooted_array_at(&stages, 0), 0);
    rooted_array_set(&stages, 0, source);
    let failed = scope.root_nanbox_f64(add_pipeline_callback_listeners(
        &stages,
        &callback,
        options,
        |_| false,
    ));

    let mut starts = true;
    for i in 0..len - 1 {
        let is_final_pair = i + 1 == len - 1;
        starts &= wire_pipeline_pair(
            rooted_array_at(&stages, i),
            rooted_array_at(&stages, i + 1),
            options.end_final || !is_final_pair,
            &failed,
        );
    }
    if starts {
        for i in 0..len - 1 {
            start_pipeline_readable(rooted_array_at(&stages, i));
        }
    }

    rooted_array_at(&stages, len - 1)
}

pub(crate) extern "C" fn duplex_pair_write_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
    _encoding: f64,
    cb: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // The peer's `'data'` listeners can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let peer = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let cb = scope.root_nanbox_f64(cb);
    if get_hidden_value(peer.get_nanbox_f64(), hidden_readable_flag_key()).is_some()
        && !stream_destroyed(peer.get_nanbox_f64())
    {
        if readable_is_flowing(peer.get_nanbox_f64()) {
            emit_readable_data(peer.get_nanbox_f64(), chunk);
        } else {
            buffer_pending_readable_chunk(peer.get_nanbox_f64(), chunk);
        }
    }
    call_listener_args(peer.get_nanbox_f64(), cb.get_nanbox_f64(), &[]);
    f64::from_bits(TAG_UNDEFINED)
}

pub(crate) extern "C" fn duplex_pair_final_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    cb: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let peer = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let cb = scope.root_nanbox_f64(cb);
    schedule_readable_end(peer.get_nanbox_f64());
    call_listener_args(peer.get_nanbox_f64(), cb.get_nanbox_f64(), &[]);
    f64::from_bits(TAG_UNDEFINED)
}

fn install_duplex_pair_endpoint(endpoint: f64, peer: f64) {
    if raw_ptr_from_value(endpoint) < 0x10000 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let endpoint = scope.root_nanbox_f64(endpoint);
    let peer = scope.root_nanbox_f64(peer);
    let write = rooted_closure(
        &scope,
        crate::fn_info!(duplex_pair_write_callback, 3; with_declared(3)),
        &[&peer],
    );
    set_hidden_closure(&endpoint, hidden_write_key(), &write);

    let final_cb = rooted_closure(
        &scope,
        crate::fn_info!(duplex_pair_final_callback, 1; with_declared(1)),
        &[&peer],
    );
    set_hidden_closure(&endpoint, hidden_writable_final_key(), &final_cb);

    set_hidden_value(
        endpoint.get_nanbox_f64(),
        Slot::DuplexPairPeer,
        peer.get_nanbox_f64(),
    );
    set_hidden_value(
        endpoint.get_nanbox_f64(),
        Slot::WritableCustomSink,
        f64::from_bits(TAG_TRUE),
    );
}

/// #1539: `stream.duplexPair([options])` returns a two-element array
/// `[Duplex, Duplex]` where writes to one show up as reads on the
/// other and vice versa.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_duplex_pair(_opts: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let a = scope.root_nanbox_f64(js_node_stream_duplex_new(f64::from_bits(TAG_UNDEFINED)));
    let b = scope.root_nanbox_f64(js_node_stream_duplex_new(f64::from_bits(TAG_UNDEFINED)));
    install_duplex_pair_endpoint(a.get_nanbox_f64(), b.get_nanbox_f64());
    install_duplex_pair_endpoint(b.get_nanbox_f64(), a.get_nanbox_f64());
    let pair = rooted_empty_array(&scope);
    rooted_array_push(&pair, a.get_nanbox_f64());
    rooted_array_push(&pair, b.get_nanbox_f64());
    pair.get_nanbox_f64()
}
