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

/// Give the Duplex of a function stage its destroy hook, which reaches `input`,
/// and what the function gives as its source.
pub(in crate::node_stream) fn read_function_stage(duplex: f64, input: f64, output: Option<f64>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let duplex = scope.root_nanbox_f64(duplex);
    let output = output.map(|output| scope.root_nanbox_f64(output));
    set_hidden_value(
        duplex.get_nanbox_f64(),
        crate::runtime_state_key!(DUPLEX_SINK_KEY),
        input,
    );
    match output {
        Some(output) => read_from(duplex.get_nanbox_f64(), output.get_nanbox_f64()),
        None => set_from_destroy(duplex.get_nanbox_f64()),
    }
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
    if is_callable_value(body) {
        return compose::duplex_from_function(body);
    }
    if is_classic_stream_instance_value(body)
        && js_node_stream_has_readable_side(body)
        && js_node_stream_has_writable_side(body)
    {
        return body;
    }
    if crate::object::js_instanceof(body, crate::node_submodules::blob::CLASS_ID_BLOB).to_bits()
        == TAG_TRUE
    {
        // Its bytes are the one chunk.
        let bytes = unsafe {
            crate::runtime_state_key!(b"arrayBuffer").call_value(body, std::ptr::null(), 0)
        };
        return node_stream_duplex_from_source_chunks(bytes);
    }
    if is_classic_stream_instance_value(body) && !js_node_stream_has_readable_side(body) {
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
    let scope = crate::gc::RuntimeHandleScope::new();
    compose::compose(&rooted_args_copy(&scope, args))
}

/// `stream.finished(stream, [options], callback)`. Answers the function that
/// takes the listeners off again.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_finished(args: *const crate::array::ArrayHeader) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = rooted_args_copy(&scope, args);
    let arg = |i| {
        if i < rooted_array_len(&args) {
            rooted_array_at(&args, i)
        } else {
            f64::from_bits(TAG_UNDEFINED)
        }
    };
    let stream = scope.root_nanbox_f64(arg(0));
    let has_options = !is_callable_value(arg(1));
    let options = scope.root_nanbox_f64(if has_options {
        arg(1)
    } else {
        f64::from_bits(TAG_UNDEFINED)
    });
    let callback = scope.root_nanbox_f64(arg(if has_options { 2 } else { 1 }));
    // A LazyTransform (crypto) carries no stream flags until first use.
    ensure_lazy_stream(stream.get_nanbox_f64());
    let given = JSValue::from_bits(stream.get_nanbox_u64());
    if is_callable_value(callback.get_nanbox_f64()) && !given.is_reference() {
        crate::validators::throw_invalid_arg_type(
            "stream",
            "an instance of ReadableStream, WritableStream, or Stream",
            stream.get_nanbox_f64(),
        );
    }
    // shortcut: a web stream is not watched, until it has an `eos()` of its own.
    if !is_callable_value(callback.get_nanbox_f64())
        || !eos::is_node_stream(stream.get_nanbox_f64())
    {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let sides = eos::EosOptions::of(options.get_nanbox_f64(), false);
    let signal = options_signal(options.get_nanbox_f64());
    eos::eos(&stream, &sides, signal, &callback)
}

/// `stream.pipeline(...streams, cb)` wires classic streams end-to-end and
/// invokes the callback once on success or on the first observed error.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_pipeline(args: *const crate::array::ArrayHeader) -> f64 {
    pipeline_with_options(args, None)
}

/// Put a node stream in the place of each web stream, so that the chunks go
/// through one by one, with the backpressure of the web stream. `false` when
/// there is none.
fn adapt_web_stages(stages: &crate::gc::RuntimeHandle<'_>) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stage = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    let side = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    let options = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    let last = rooted_array_len(stages) - 1;
    let reader = crate::runtime_state_key!(b"getReader");
    let writer = crate::runtime_state_key!(b"getWriter");
    let mut found = false;
    for i in 0..=last {
        stage.set_nanbox_f64(rooted_array_at(stages, i));
        if is_callable_value(stage.get_nanbox_f64())
            || is_array_like_value(stage.get_nanbox_f64())
            || eos::is_node_stream(stage.get_nanbox_f64())
        {
            continue;
        }
        let side_has = |name: crate::runtime_state_key::NamedStateKey, method| {
            side.set_nanbox_f64(name.read_value(stage.get_nanbox_f64()));
            eos::has_method(&side, method)
        };
        let pair = side_has(crate::runtime_state_key!(b"readable"), reader)
            && side_has(crate::runtime_state_key!(b"writable"), writer);
        // Object mode, with room for one chunk in front of the web stream's own.
        options.set_nanbox_f64(readable_from_options(f64::from_bits(TAG_UNDEFINED)));
        let adapted = if pair && i == last {
            // The program reads the other side itself.
            js_node_stream_writable_from_web(side.get_nanbox_f64(), options.get_nanbox_f64())
        } else if pair {
            js_node_stream_duplex_from_web(stage.get_nanbox_f64(), options.get_nanbox_f64())
        } else if i == 0 && eos::has_method(&stage, reader) {
            js_node_stream_readable_from_web(stage.get_nanbox_f64(), options.get_nanbox_f64())
        } else if i > 0 && eos::has_method(&stage, writer) {
            js_node_stream_writable_from_web(stage.get_nanbox_f64(), options.get_nanbox_f64())
        } else {
            continue;
        };
        rooted_array_set(stages, i, adapted);
        found = true;
    }
    found
}

/// `options` are those of the promise form: `{ signal, end }`.
pub(crate) fn pipeline_with_options(
    args: *const crate::array::ArrayHeader,
    options: Option<f64>,
) -> f64 {
    // `Readable.from`, the listener allocations, the `'pipe'`/`'resume'`
    // listeners and each stage's `_read` can all collect, so the stage list is
    // a rooted GC array and every stage is read from it just before use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let has_options = options.is_some();
    let options = scope.root_nanbox_f64(options.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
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

    if len > 0
        && is_pipeline_options_arg(rooted_array_at(&args, len - 1))
        && is_invalid_pipeline_stage(rooted_array_at(&args, len - 1))
    {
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

    let last = scope.root_nanbox_f64(rooted_array_at(&stages, len - 1));
    let web = adapt_web_stages(&stages);
    let collected = pipeline_needs_collected_path(&stages);
    let end = !has_options || pipe_options_end(options.get_nanbox_f64());
    let native = live_pipeline::has_native_stage(&stages);
    if (has_options || collected || native || web) && live_pipeline::takes_stages(&stages) {
        let signal = options_signal(options.get_nanbox_f64());
        let result = live_pipeline::run(&stages, &callback, end, signal);
        return if web {
            last.get_nanbox_f64()
        } else {
            result.unwrap_or_else(|_| rooted_array_at(&stages, len - 1))
        };
    }
    if let Some(signal) = options_signal(options.get_nanbox_f64()) {
        if live_pipeline::call_back_on_abort(&callback, signal) {
            return rooted_array_at(&stages, len - 1);
        }
    }
    if refuse_closed_destinations(&stages, &callback, collected) {
        return rooted_array_at(&stages, len - 1);
    }
    if collected {
        return run_collected_pipeline(&stages, &callback, end);
    }

    let source = normalize_pipeline_source(rooted_array_at(&stages, 0), 0);
    rooted_array_set(&stages, 0, source);
    let failed = scope.root_nanbox_f64(add_pipeline_callback_listeners(&stages, &callback));

    let mut starts = true;
    for i in 0..len - 1 {
        starts &= wire_pipeline_pair(
            rooted_array_at(&stages, i),
            rooted_array_at(&stages, i + 1),
            end || i + 1 < len - 1,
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
