//! node's `pipelineImpl` (`lib/internal/streams/pipeline.js`, 26.12.1) for a
//! pipeline with a stage that is no `node:stream` object: a function, an
//! iterator, or a native stream such as a socket or an HTTP response; and for
//! one with options. The others take the shorter way of
//! `js_node_stream_pipeline`.
//!
//! [`eos`](super::eos) says when each stream is done, and the callback runs
//! when the last one is. A function stage before the end gives an iterable,
//! which becomes a Readable in its place; it reads the stage before it itself.
use super::eos::{self, EosOptions};
use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::runtime_state_key::NamedStateKey;

// The state of one pipeline, a GC array that its listeners share.
const CALLBACK: u32 = 0;
const ERROR: u32 = 1;
const VALUE: u32 = 2;
/// How many ends the callback still waits for: node's `finishCount`.
const WAITING: u32 = 3;
const STAGES: u32 = 4;
/// For each stage: is there nothing to destroy any more?
const DONE: u32 = 5;
const SIGNAL: u32 = 6;
const ON_ABORT: u32 = 7;
/// Functions that let go of a last stage that can still be read.
const CLEANUPS: u32 = 8;
const OVER: u32 = 9;

// One pair of stages, a GC array too.
const SOURCE: u32 = 0;
const SINK: u32 = 1;
/// The sink has all of the source, or is gone.
const STOPPED: u32 = 2;
/// The source is a stage of the program: the sink hears `'pipe'`.
const ANNOUNCED: u32 = 3;
/// The source is paused until the sink's `'drain'`.
const PAUSED: u32 = 4;

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn boolean(on: bool) -> f64 {
    f64::from_bits(if on { TAG_TRUE } else { TAG_FALSE })
}

fn is_true(array: &RuntimeHandle<'_>, index: u32) -> bool {
    rooted_array_at(array, index).to_bits() == TAG_TRUE
}

/// Every stage is one that this module runs. Web streams, promises, blobs and
/// `{ readable, writable }` pairs are not.
pub(super) fn takes_stages(stages: &RuntimeHandle<'_>) -> bool {
    let runs = |i| {
        let stage = rooted_array_at(stages, i);
        is_callable_value(stage) || eos::is_node_stream(stage)
    };
    (runs(0) || is_iterable(rooted_array_at(stages, 0))) && (1..rooted_array_len(stages)).all(runs)
}

/// Some stage is a stream, and none of `node:stream`.
pub(super) fn has_native_stage(stages: &RuntimeHandle<'_>) -> bool {
    (0..rooted_array_len(stages)).any(|i| {
        let stage = rooted_array_at(stages, i);
        !is_classic_stream_instance_value(stage)
            && !is_fs_write_stream(stage)
            && eos::is_node_stream(stage)
    })
}

/// What `Readable.from` takes, but for a web stream.
pub(super) fn is_iterable(value: f64) -> bool {
    if is_array_like_value(value) || JSValue::from_bits(value.to_bits()).is_any_string() {
        return true;
    }
    if object_ptr_from_value(value).is_none() {
        return false;
    }
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    !eos::has_method(&value, crate::runtime_state_key!(b"getReader"))
        && (eos::has_method(&value, crate::runtime_state_key!(b"next"))
            || ["asyncIterator", "iterator"].iter().any(|name| {
                let symbol = crate::symbol::well_known_symbol(name);
                let symbol = f64::from_bits(JSValue::pointer(symbol as *const u8).bits());
                // SAFETY: both are live values, read from their roots.
                is_callable_value(unsafe {
                    crate::symbol::js_object_get_symbol_property(value.get_nanbox_f64(), symbol)
                })
            }))
}

/// node's `next.closed || next.destroyed`.
fn is_gone(stage: &RuntimeHandle<'_>) -> bool {
    let value = stage.get_nanbox_f64();
    if is_classic_stream_instance_value(value) || is_fs_write_stream(value) {
        return pipeline_destination_closed(stage.get_nanbox_f64());
    }
    eos::flag_of(stage, crate::runtime_state_key!(b"closed")) == Some(true)
        || eos::flag_of(stage, crate::runtime_state_key!(b"destroyed")) == Some(true)
}

/// Run the pipeline and answer its last stage. Without `end`, that stage stays
/// open. A call that fails before anything waits for a stage is an `Err`, which
/// the callback gets too.
pub(super) fn run(
    stages: &RuntimeHandle<'_>,
    callback: &RuntimeHandle<'_>,
    end: bool,
    signal: Option<f64>,
) -> Result<f64, f64> {
    let scope = RuntimeHandleScope::new();
    let signal = scope.root_nanbox_f64(signal.unwrap_or(undefined()));
    let last = rooted_array_len(stages) - 1;
    let returned = scope.root_nanbox_f64(rooted_array_at(stages, last));
    for i in 0..last {
        let next = scope.root_nanbox_f64(rooted_array_at(stages, i + 1));
        if eos::is_node_stream(rooted_array_at(stages, i))
            && eos::is_node_stream(next.get_nanbox_f64())
            && is_gone(&next)
        {
            throw_pipeline_unable_to_pipe();
        }
    }

    let done = rooted_empty_array(&scope);
    let cleanups = rooted_empty_array(&scope);
    let state = rooted_empty_array(&scope);
    for _ in 0..=last {
        rooted_array_push(&done, boolean(true));
    }
    for _ in CALLBACK..=OVER {
        rooted_array_push(&state, undefined());
    }
    rooted_array_set(&state, CALLBACK, callback.get_nanbox_f64());
    rooted_array_set(&state, WAITING, 0.0);
    rooted_array_set(&state, STAGES, stages.get_nanbox_f64());
    rooted_array_set(&state, DONE, done.get_nanbox_f64());
    rooted_array_set(&state, CLEANUPS, cleanups.get_nanbox_f64());

    if object_ptr_from_value(signal.get_nanbox_f64()).is_some() {
        let abort = rooted_closure(&scope, crate::fn_info!(aborted, 0), &[&state]);
        rooted_array_set(&state, SIGNAL, signal.get_nanbox_f64());
        rooted_array_set(&state, ON_ABORT, abort.get_nanbox_f64());
        if signal_is_aborted(signal.get_nanbox_f64()) {
            // Ahead of the first chunk, as node: a stage can start in a
            // microtask or in a tick, and which of them runs first depends on
            // the caller.
            crate::builtins::js_queue_microtask(raw_ptr_from_value(abort.get_nanbox_f64()) as i64);
            queue(&abort);
        } else {
            eos::listen_to_abort(&signal, &abort);
        }
    }

    // The stage before is a stream of the program.
    let mut announced = false;
    for i in 0..=last {
        let stage = scope.root_nanbox_f64(rooted_array_at(stages, i));
        let is_function = is_callable_value(stage.get_nanbox_f64());
        let is_stream = !is_function && eos::is_node_stream(stage.get_nanbox_f64());
        if is_function {
            let source = if i == 0 {
                undefined()
            } else {
                rooted_array_at(stages, i - 1)
            };
            let result = call_live_function_stage(stage.get_nanbox_f64(), source);
            if i == last {
                add_waiting(&state, 1);
                match result {
                    Ok(value) => wait_for_function(&state, value),
                    Err(error) => finish(&state, Some(error)),
                }
                break;
            }
            match result {
                Ok(iterable) => stage.set_nanbox_f64(iterable),
                Err(error) => return Err(fail_now(&state, error)),
            }
        }
        if !is_stream {
            let readable = catch_pipeline_throw(|| {
                let source = stage.get_nanbox_f64();
                if is_function && !is_iterable(source) && !eos::is_node_stream(source) {
                    refuse_result(i, source);
                }
                js_node_stream_readable_from(source)
            });
            match readable {
                Ok(stream) => stage.set_nanbox_f64(stream),
                Err(error) => return Err(fail_now(&state, error)),
            }
            rooted_array_set(stages, i, stage.get_nanbox_f64());
        }
        // shortcut: node ends `process.stdout` too, which stays open here
        // until its `end()` works.
        let is_stdio = crate::os_hook_slots::is_process_output_stream(stage.get_nanbox_f64());
        let ends = i < last || end && !is_stdio;
        let stays_readable = i == last && eos::is_readable(&stage) == Some(true);
        watch_stage(&state, &stage, i, ends, stays_readable);
        if is_stream && i > 0 {
            let source = scope.root_nanbox_f64(rooted_array_at(stages, i - 1));
            join(&state, &source, &stage, ends, announced, stays_readable);
        }
        announced = is_stream;
    }
    Ok(returned.get_nanbox_f64())
}

/// A function that is not the last stage gave nothing to read.
fn refuse_result(index: u32, result: f64) -> ! {
    if index == 0 {
        compose::throw_invalid_return("Iterable, AsyncIterable or Stream", "source", result);
    }
    let name = format!("transform[{}]", index - 1);
    compose::throw_invalid_return("AsyncIterable", &name, result)
}

/// Run the rooted closure `job` on the next tick.
fn queue(job: &RuntimeHandle<'_>) {
    crate::builtins::js_queue_next_tick(raw_ptr_from_value(job.get_nanbox_f64()) as i64);
}

/// A call failed before anything waits for a stage: node throws there.
fn fail_now(state: &RuntimeHandle<'_>, error: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    rooted_array_set(state, WAITING, 1.0);
    finish(state, Some(error.get_nanbox_f64()));
    error.get_nanbox_f64()
}

fn add_waiting(state: &RuntimeHandle<'_>, ends: u32) {
    let waiting = rooted_array_at(state, WAITING) + f64::from(ends);
    rooted_array_set(state, WAITING, waiting);
}

fn finish(state: &RuntimeHandle<'_>, error: Option<f64>) {
    let waiting = rooted_array_at(state, WAITING) - 1.0;
    rooted_array_set(state, WAITING, waiting);
    finish_impl(state, error, waiting == 0.0);
}

/// `error.key` is the string `expected`.
fn error_says(error: &RuntimeHandle<'_>, key: NamedStateKey, expected: &'static [u8]) -> bool {
    object_ptr_from_value(error.get_nanbox_f64()).is_some()
        && string_value_eq(key.read_value(error.get_nanbox_f64()), expected)
}

fn is_premature_close(error: &RuntimeHandle<'_>) -> bool {
    let code = crate::runtime_state_key!(b"code");
    error_says(error, code, b"ERR_STREAM_PREMATURE_CLOSE")
}

fn is_abort(error: &RuntimeHandle<'_>) -> bool {
    error_says(error, crate::runtime_state_key!(b"name"), b"AbortError")
}

/// The first error counts, unless it only says that a stage was closed.
fn finish_impl(state: &RuntimeHandle<'_>, error: Option<f64>, is_final: bool) {
    let scope = RuntimeHandleScope::new();
    let new = scope.root_nanbox_f64(error.unwrap_or(undefined()));
    let error = scope.root_nanbox_f64(rooted_array_at(state, ERROR));
    if is_true(state, OVER) {
        return;
    }
    let failed =
        |error: &RuntimeHandle<'_>| crate::value::js_is_truthy(error.get_nanbox_f64()) != 0;
    if failed(&new) && (!failed(&error) || is_premature_close(&error) || is_abort(&error)) {
        rooted_array_set(state, ERROR, new.get_nanbox_f64());
        error.set_nanbox_f64(new.get_nanbox_f64());
    }
    if !failed(&error) && !is_final {
        return;
    }
    if is_final {
        rooted_array_set(state, OVER, boolean(true));
    }

    let stages = scope.root_nanbox_f64(rooted_array_at(state, STAGES));
    let done = scope.root_nanbox_f64(rooted_array_at(state, DONE));
    for i in 0..rooted_array_len(&done) {
        if !is_true(&done, i) {
            rooted_array_set(&done, i, boolean(true));
            let reason = if failed(&error) {
                error.get_nanbox_f64()
            } else {
                writable_destroyed_error("pipe")
            };
            destroy_stage(rooted_array_at(&stages, i), reason);
        }
    }
    let signal = scope.root_nanbox_f64(rooted_array_at(state, SIGNAL));
    let on_abort = scope.root_nanbox_f64(rooted_array_at(state, ON_ABORT));
    eos::leave_signal(&signal, &on_abort);

    if is_final {
        if !failed(&error) {
            let cleanups = scope.root_nanbox_f64(rooted_array_at(state, CLEANUPS));
            for i in 0..rooted_array_len(&cleanups) {
                call_listener_args(undefined(), rooted_array_at(&cleanups, i), &[]);
            }
        }
        let call = rooted_closure(&scope, crate::fn_info!(call_back, 0), &[state, &error]);
        queue(&call);
    }
}

extern "C" fn call_back(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let error = js_closure_get_capture_f64(closure, 1);
    let args = [error, rooted_array_at(&state, VALUE)];
    call_listener_args(undefined(), rooted_array_at(&state, CALLBACK), &args);
    undefined()
}

/// node's `destroyer(stream, err)`.
pub(super) fn destroy_stage(stage: f64, error: f64) {
    if is_fs_write_stream(stage) {
        destroy_stream(stage, error);
        return;
    }
    let scope = RuntimeHandleScope::new();
    let stage = scope.root_nanbox_f64(stage);
    let error = scope.root_nanbox_f64(error);
    release_request_socket(&stage);
    if abort_request(&stage) {
        return;
    }
    // The answer to a client request: `destroy(error)` would give the error to
    // the request too, where nothing of the pipeline listens.
    let request = crate::runtime_state_key!(b"req").read_value(stage.get_nanbox_f64());
    let request = scope.root_nanbox_f64(request);
    if abort_request(&request) {
        return;
    }
    call_method(
        stage.get_nanbox_f64(),
        crate::runtime_state_key!(b"destroy"),
        &[error.get_nanbox_f64()],
    );
}

/// `value.abort()`, if `value` is a client request.
fn abort_request(value: &RuntimeHandle<'_>) -> bool {
    let is_object = JSValue::from_bits(value.get_nanbox_u64()).is_pointer()
        || eos::is_handle(value.get_nanbox_f64());
    let abort = crate::runtime_state_key!(b"abort");
    is_object
        && eos::has_method(value, crate::runtime_state_key!(b"setHeader"))
        && call_method(value.get_nanbox_f64(), abort, &[]).is_some()
}

extern "C" fn aborted(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let error = abort_error_of(rooted_array_at(&state, SIGNAL));
    finish_impl(&state, Some(error), false);
    undefined()
}

/// For stages that `run` does not take, such as web streams: an abort calls
/// `callback`, which settles a promise and so may run again. Answers `true`
/// when the signal is aborted already, and nothing may start.
pub(super) fn call_back_on_abort(callback: &RuntimeHandle<'_>, signal: f64) -> bool {
    let scope = RuntimeHandleScope::new();
    let signal = scope.root_nanbox_f64(signal);
    let abort = rooted_closure(
        &scope,
        crate::fn_info!(aborted_elsewhere, 0),
        &[callback, &signal],
    );
    let is_aborted = signal_is_aborted(signal.get_nanbox_f64());
    if is_aborted {
        queue(&abort);
    } else {
        eos::listen_to_abort(&signal, &abort);
    }
    is_aborted
}

extern "C" fn aborted_elsewhere(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let error = abort_error_of(js_closure_get_capture_f64(closure, 1));
    call_listener_args(undefined(), callback.get_nanbox_f64(), &[error]);
    undefined()
}

fn add_cleanup(state: &RuntimeHandle<'_>, cleanup: f64) {
    let scope = RuntimeHandleScope::new();
    let cleanup = scope.root_nanbox_f64(cleanup);
    let cleanups = scope.root_nanbox_f64(rooted_array_at(state, CLEANUPS));
    rooted_array_push(&cleanups, cleanup.get_nanbox_f64());
    rooted_array_set(state, CLEANUPS, cleanups.get_nanbox_f64());
}

/// Hear when the stage is done, which leaves nothing to destroy, and when it
/// fails, even after its data is through.
fn watch_stage(
    state: &RuntimeHandle<'_>,
    stage: &RuntimeHandle<'_>,
    index: u32,
    ends: bool,
    stays_readable: bool,
) {
    let scope = RuntimeHandleScope::new();
    if ends {
        let last = rooted_array_len(&scope.root_nanbox_f64(rooted_array_at(state, STAGES))) - 1;
        let done = scope.root_nanbox_f64(rooted_array_at(state, DONE));
        rooted_array_set(&done, index, boolean(false));
        let index_value = scope.root_nanbox_f64(f64::from(index));
        let on_done = rooted_closure(
            &scope,
            crate::fn_info!(stage_done, 1; with_declared(1)),
            &[&done, &index_value],
        );
        // `'close'` gives it no error.
        let on_close = rooted_closure(
            &scope,
            crate::fn_info!(stage_closed, 0),
            &[&done, &index_value],
        );
        listen(stage, b"close", &on_close);
        let sides = EosOptions::sides(index < last, index > 0);
        let cleanup = eos::eos(stage, &sides, None, &on_done);
        if stays_readable {
            add_cleanup(state, cleanup);
        }
    }
    let on_error = rooted_closure(
        &scope,
        crate::fn_info!(stage_failed, 1; with_declared(1)),
        &[state],
    );
    listen(stage, b"error", &on_error);
    if stays_readable {
        let leave = rooted_closure(&scope, crate::fn_info!(leave_error, 0), &[stage, &on_error]);
        add_cleanup(state, leave.get_nanbox_f64());
    }
}

fn listen(stream: &RuntimeHandle<'_>, event: &'static [u8], listener: &RuntimeHandle<'_>) {
    destination_listener(
        stream.get_nanbox_f64(),
        event,
        listener.get_nanbox_f64(),
        false,
    );
}

extern "C" fn stage_done(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    if crate::value::js_is_truthy(error) == 0 {
        stage_closed(closure, crate::closure::JsThis::UNDEFINED);
    }
    undefined()
}

extern "C" fn stage_closed(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let done = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let index = js_closure_get_capture_f64(closure, 1) as u32;
    rooted_array_set(&done, index, boolean(true));
    undefined()
}

extern "C" fn stage_failed(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let error = scope.root_nanbox_f64(error);
    if !is_abort(&error) && !is_premature_close(&error) {
        finish_impl(&state, Some(error.get_nanbox_f64()), false);
    }
    undefined()
}

extern "C" fn leave_error(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let stage = js_closure_get_capture_f64(closure, 0);
    let listener = js_closure_get_capture_f64(closure, 1);
    destination_listener(stage, b"error", listener, true);
    undefined()
}

/// The result of the last stage, a function, is what the callback gets. It
/// reads data that only the event loop brings, so nothing waits for it here.
fn wait_for_function(state: &RuntimeHandle<'_>, result: f64) {
    let scope = RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(crate::promise::adapt_foreign_promise_value(result));
    let drained = crate::array::has_iterator_next(result.get_nanbox_f64());
    if drained {
        result.set_nanbox_f64(crate::promise::js_array_from_async(
            result.get_nanbox_f64(),
            undefined(),
            undefined(),
        ));
    }
    if crate::promise::js_value_is_promise(result.get_nanbox_f64()) == 0 {
        rooted_array_set(state, VALUE, result.get_nanbox_f64());
        finish(state, None);
        return;
    }
    // The chunks of a drained generator are no value of the pipeline.
    let drained = scope.root_nanbox_f64(boolean(drained));
    let captures = [state, &drained];
    let fulfilled = rooted_closure(
        &scope,
        crate::fn_info!(function_fulfilled, 1; with_declared(1)),
        &captures,
    );
    let rejected = rooted_closure(
        &scope,
        crate::fn_info!(function_rejected, 1; with_declared(1)),
        &captures,
    );
    let pointer =
        |value: &RuntimeHandle<'_>| crate::value::js_nanbox_get_pointer(value.get_nanbox_f64());
    crate::promise::js_promise_attach_handlers(
        pointer(&result) as *mut crate::promise::Promise,
        pointer(&fulfilled) as *mut ClosureHeader,
        pointer(&rejected) as *mut ClosureHeader,
    );
}

extern "C" fn function_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    if js_closure_get_capture_f64(closure, 1).to_bits() != TAG_TRUE {
        rooted_array_set(&state, VALUE, value);
    }
    finish(&state, None);
    undefined()
}

extern "C" fn function_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    finish(&state, Some(reason));
    undefined()
}

/// node's `pipe()`: write the source into the sink, and wait for both.
fn join(
    state: &RuntimeHandle<'_>,
    source: &RuntimeHandle<'_>,
    sink: &RuntimeHandle<'_>,
    ends: bool,
    announced: bool,
    stays_readable: bool,
) {
    let scope = RuntimeHandleScope::new();
    add_waiting(state, 2);
    let pair = rooted_empty_array(&scope);
    rooted_array_push(&pair, source.get_nanbox_f64());
    rooted_array_push(&pair, sink.get_nanbox_f64());
    rooted_array_push(&pair, boolean(false));
    rooted_array_push(&pair, boolean(announced));
    rooted_array_push(&pair, boolean(false));

    let closed = rooted_closure(&scope, crate::fn_info!(sink_closed, 0), &[state, &pair]);
    listen(sink, b"close", &closed);
    let drained = rooted_closure(&scope, crate::fn_info!(sink_drained, 0), &[&pair]);
    listen(sink, b"drain", &drained);
    let ends_sink = scope.root_nanbox_f64(boolean(ends));
    let ended = rooted_closure(
        &scope,
        crate::fn_info!(source_ended, 0),
        &[&pair, &ends_sink],
    );
    if eos::readable_finished(source) {
        queue(&ended);
    } else {
        listen(source, b"end", &ended);
    }
    if !ends {
        finish(state, None);
    }

    let settled = rooted_closure(
        &scope,
        crate::fn_info!(side_settled, 1; with_declared(1)),
        &[state],
    );
    eos::eos(source, &EosOptions::sides(true, false), None, &settled);
    let cleanup = eos::eos(sink, &EosOptions::sides(false, true), None, &settled);
    if stays_readable {
        add_cleanup(state, cleanup);
    }

    let ended_file = is_fs_write_stream(sink.get_nanbox_f64())
        && eos::flag_of(sink, crate::runtime_state_key!(b"writableEnded")) == Some(true);
    if ended_file || is_gone(sink) {
        // Behind an iterable (`run` refuses the other ones), or a file stream,
        // whose `write` does not fail once it ended. No event is left to say
        // that the chunks are lost.
        let error = if is_gone(sink) {
            lost_destination_error(sink.get_nanbox_f64(), true)
                .unwrap_or_else(pipeline_premature_close_error)
        } else {
            writable_write_after_end_error()
        };
        rooted_array_set(&pair, STOPPED, boolean(true));
        finish_impl(state, Some(error), false);
        return;
    }
    let data = rooted_closure(
        &scope,
        crate::fn_info!(source_data, 1; with_declared(1)),
        &[state, &pair],
    );
    listen(source, b"data", &data);
    if announced {
        emit_on_sink(&pair, b"pipe");
    }
    if eos::flag_of(sink, crate::runtime_state_key!(b"writableNeedDrain")) == Some(true) {
        pause_source(&pair);
    } else {
        if !announced {
            // An iterable is asked in the tick of `pipeline()`, as node: the
            // stream it reads may be flowing by the next one.
            read_ahead(source.get_nanbox_f64(), 0.0);
        }
        call_method(
            source.get_nanbox_f64(),
            crate::runtime_state_key!(b"resume"),
            &[],
        );
    }
}

fn pause_source(pair: &RuntimeHandle<'_>) {
    rooted_array_set(pair, PAUSED, boolean(true));
    call_method(
        rooted_array_at(pair, SOURCE),
        crate::runtime_state_key!(b"pause"),
        &[],
    );
}

/// `sink.emit(event, source)`.
fn emit_on_sink(pair: &RuntimeHandle<'_>, event: &'static [u8]) {
    let event = literal_string_value(event);
    call_method(
        rooted_array_at(pair, SINK),
        crate::runtime_state_key!(b"emit"),
        &[event, rooted_array_at(pair, SOURCE)],
    );
}

/// Write no more to the sink. Answers `false` when that was so already.
fn stop(pair: &RuntimeHandle<'_>) -> bool {
    if is_true(pair, STOPPED) {
        return false;
    }
    rooted_array_set(pair, STOPPED, boolean(true));
    if is_true(pair, ANNOUNCED) {
        emit_on_sink(pair, b"unpipe");
    }
    true
}

extern "C" fn side_settled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    finish(&state, Some(error));
    undefined()
}

extern "C" fn source_data(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let pair = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    if is_true(&pair, STOPPED) {
        return undefined();
    }
    let written = catch_pipeline_throw(|| {
        let write = crate::runtime_state_key!(b"write");
        call_method(rooted_array_at(&pair, SINK), write, &[chunk]).unwrap_or(undefined())
    });
    match written {
        Ok(more) if more.to_bits() == TAG_FALSE => pause_source(&pair),
        Ok(_) => {}
        Err(error) => finish_impl(&state, Some(error), false),
    }
    undefined()
}

extern "C" fn sink_drained(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let pair = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    if is_true(&pair, PAUSED) && !is_true(&pair, STOPPED) {
        rooted_array_set(&pair, PAUSED, boolean(false));
        let source = rooted_array_at(&pair, SOURCE);
        call_method(source, crate::runtime_state_key!(b"resume"), &[]);
    }
    undefined()
}

extern "C" fn source_ended(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let pair = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let ends = js_closure_get_capture_f64(closure, 1).to_bits() == TAG_TRUE;
    if stop(&pair) && ends {
        let sink = rooted_array_at(&pair, SINK);
        call_method(sink, crate::runtime_state_key!(b"end"), &[]);
    }
    undefined()
}

/// The sink closed. Before the end of the source, that fails the pipeline.
extern "C" fn sink_closed(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let pair = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    if stop(&pair) {
        finish_impl(&state, Some(pipeline_premature_close_error()), false);
    }
    undefined()
}
