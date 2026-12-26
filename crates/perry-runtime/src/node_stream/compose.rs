//! node's `compose()` (`lib/internal/streams/compose.js`, 26.12.1), and the
//! function form of `Duplex.from` (`fromAsyncGen` in `duplexify.js`) that it
//! puts at both ends.
//!
//! The stages run as one [`live_pipeline`](super::live_pipeline). The composed
//! Duplex writes to the first of them and reads the last, so a function stage
//! is called once, for all that ever goes through it.
use super::eos::{self, EosOptions};
use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::runtime_state_key::NamedStateKey;

// The state of one composed Duplex, a GC array that its closures share.
const DUPLEX: u32 = 0;
const HEAD: u32 = 1;
const TAIL: u32 = 2;
/// The callback of a write that the head holds back.
const ON_DRAIN: u32 = 3;
const ON_FINISH: u32 = 4;
/// `undefined`, then the callback of `destroy` that waits for the stages, or
/// `null` once those are over.
const ON_CLOSE: u32 = 5;
const HAS_SIDE: u32 = 6;

// The state of one function stage, a GC array too.
const STAGE_DUPLEX: u32 = 0;
/// What the function iterates.
const INPUT: u32 = 1;
/// The callback of the write whose chunk the function did not take yet.
const TAKEN: u32 = 2;
/// The program ended the writable side.
const INPUT_ENDED: u32 = 3;

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn boolean(on: bool) -> f64 {
    f64::from_bits(if on { TAG_TRUE } else { TAG_FALSE })
}

fn is_true(array: &RuntimeHandle<'_>, index: u32) -> bool {
    rooted_array_at(array, index).to_bits() == TAG_TRUE
}

/// The array a closure of this module has as capture `index`.
fn captured<'s>(
    scope: &'s RuntimeHandleScope,
    closure: *const ClosureHeader,
    index: u32,
) -> RuntimeHandle<'s> {
    scope.root_nanbox_f64(js_closure_get_capture_f64(closure, index))
}

fn new_state<'s>(scope: &'s RuntimeHandleScope, last: u32) -> RuntimeHandle<'s> {
    let state = rooted_empty_array(scope);
    for _ in 0..=last {
        rooted_array_push(&state, undefined());
    }
    state
}

/// Take the callback in `slot` and call it.
fn call_waiting(state: &RuntimeHandle<'_>, slot: u32, args: &[f64]) {
    let callback = rooted_array_at(state, slot);
    if is_callable_value(callback) {
        rooted_array_set(state, slot, undefined());
        call_listener_args(undefined(), callback, args);
    }
}

fn next_tick(callback: f64, args: &[f64]) {
    // SAFETY: `args` outlives the call, which copies it.
    unsafe {
        crate::builtins::js_queue_next_tick_args(
            raw_ptr_from_value(callback) as i64,
            args.as_ptr(),
            args.len() as i32,
        )
    };
}

fn listen(stream: &RuntimeHandle<'_>, event: &'static [u8], listener: &RuntimeHandle<'_>) {
    let listener = listener.get_nanbox_f64();
    destination_listener(stream.get_nanbox_f64(), event, listener, false);
}

fn new_options<'s>(
    scope: &'s RuntimeHandleScope,
    fields: &[(NamedStateKey, &RuntimeHandle<'_>)],
) -> RuntimeHandle<'s> {
    let options = crate::object::js_object_alloc_plain(fields.len() as u32);
    let options = scope.root_nanbox_f64(box_pointer(options.cast()));
    for (key, value) in fields {
        key.write_value(options.get_nanbox_f64(), value.get_nanbox_f64());
    }
    options
}

fn is_web_stream(value: &RuntimeHandle<'_>) -> bool {
    let has = |value: &RuntimeHandle<'_>| {
        eos::has_method(value, crate::runtime_state_key!(b"getReader"))
            || eos::has_method(value, crate::runtime_state_key!(b"getWriter"))
    };
    let raw = value.get_nanbox_f64();
    if object_ptr_from_value(raw).is_none() && !eos::is_handle(raw) {
        return false;
    }
    let scope = RuntimeHandleScope::new();
    let readable = crate::runtime_state_key!(b"readable").read_value(value.get_nanbox_f64());
    has(value) || has(&scope.root_nanbox_f64(readable))
}

fn throw_bad_side(index: u32, stage: f64, reason: &str) -> ! {
    let received = crate::fs::validate::describe_received(stage);
    let message = format!("The argument 'streams[{index}]' {reason}. Received {received}");
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE")
}

pub(super) fn throw_invalid_return(expected: &str, name: &str, value: f64) -> ! {
    let received = crate::fs::validate::describe_received(value);
    let message = format!(
        "Expected {expected} to be returned from the \"{name}\" function but got {received}."
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_RETURN_VALUE")
}

/// `compose(...given)`.
pub(super) fn compose(given: &RuntimeHandle<'_>) -> f64 {
    let len = rooted_array_len(given);
    if len == 0 {
        throw_pipeline_missing_streams();
    }
    if len == 1 {
        return js_node_stream_duplex_from_options(rooted_array_at(given, 0), undefined());
    }
    let scope = RuntimeHandleScope::new();
    let stages = rooted_array_copy(&scope, given, len);
    let stages = &stages;
    for i in 0..len {
        ensure_lazy_stream(rooted_array_at(stages, i));
        let stage = scope.root_nanbox_f64(rooted_array_at(stages, i));
        let value = stage.get_nanbox_f64();
        let is_end = i == 0 || i == len - 1;
        if is_callable_value(value) && !is_end || eos::is_node_stream(value) {
            continue;
        }
        let converted = if is_web_stream(&stage) {
            js_node_stream_from_web(value)
        } else if is_callable_value(value) || i > 0 || !live_pipeline::is_iterable(value) {
            if i > 0 && is_invalid_pipeline_stage(value) {
                throw_pipeline_invalid_body(value);
            }
            js_node_stream_duplex_from_options(value, undefined())
        } else {
            continue;
        };
        rooted_array_set(stages, i, converted);
    }
    for i in 0..len {
        let stage = scope.root_nanbox_f64(rooted_array_at(stages, i));
        if !eos::is_node_stream(stage.get_nanbox_f64()) {
            continue;
        }
        if i < len - 1 && eos::is_readable(&stage) != Some(true) {
            throw_bad_side(i, rooted_array_at(given, i), "must be readable");
        }
        if i > 0 && eos::is_writable(&stage) != Some(true) {
            throw_bad_side(i, rooted_array_at(given, i), "must be writable");
        }
    }

    allocation_point();
    let state = new_state(&scope, HAS_SIDE);
    let head = scope.root_nanbox_f64(rooted_array_at(stages, 0));
    rooted_array_set(&state, HEAD, head.get_nanbox_f64());
    let over = rooted_closure(
        &scope,
        crate::fn_info!(stages_over, 1; with_declared(1)),
        &[&state],
    );
    let tail = match live_pipeline::run(stages, &over, true, None) {
        Ok(tail) => scope.root_nanbox_f64(tail),
        Err(error) => crate::exception::throw_open(error),
    };
    rooted_array_set(&state, TAIL, tail.get_nanbox_f64());

    let writes =
        eos::is_node_stream(head.get_nanbox_f64()) && eos::is_writable(&head) == Some(true);
    let reads = eos::is_readable(&tail) == Some(true);
    rooted_array_set(&state, HAS_SIDE, boolean(writes || reads));
    let mode = |stream: &RuntimeHandle<'_>, key| boolean(eos::flag_of(stream, key) == Some(true));
    let write_objects = crate::runtime_state_key!(b"writableObjectMode");
    let read_objects = crate::runtime_state_key!(b"readableObjectMode");
    let duplex = js_node_stream_duplex_new(
        new_options(
            &scope,
            &[
                (
                    write_objects,
                    &scope.root_nanbox_f64(mode(&head, write_objects)),
                ),
                (
                    read_objects,
                    &scope.root_nanbox_f64(mode(&tail, read_objects)),
                ),
                (
                    crate::runtime_state_key!(b"writable"),
                    &scope.root_nanbox_f64(boolean(writes)),
                ),
                (
                    crate::runtime_state_key!(b"readable"),
                    &scope.root_nanbox_f64(boolean(reads)),
                ),
                (
                    crate::runtime_state_key!(b"write"),
                    &rooted_closure(&scope, crate::fn_info!(composed_write, 3), &[&state]),
                ),
                (
                    crate::runtime_state_key!(b"final"),
                    &rooted_closure(&scope, crate::fn_info!(composed_final, 1), &[&state]),
                ),
                (
                    crate::runtime_state_key!(b"read"),
                    &rooted_closure(&scope, crate::fn_info!(composed_read, 0), &[&state]),
                ),
                (
                    crate::runtime_state_key!(b"destroy"),
                    &rooted_closure(&scope, crate::fn_info!(composed_destroy, 2), &[&state]),
                ),
            ],
        )
        .get_nanbox_f64(),
    );
    let duplex = scope.root_nanbox_f64(duplex);
    rooted_array_set(&state, DUPLEX, duplex.get_nanbox_f64());

    if writes {
        let drained = rooted_closure(&scope, crate::fn_info!(head_drained, 0), &[&state]);
        listen(&head, b"drain", &drained);
        let info = crate::fn_info!(tail_done, 1; with_declared(1));
        let done = rooted_closure(&scope, info, &[&state]);
        eos::eos(&tail, &EosOptions::ALL, None, &done);
    }
    if reads {
        let data = rooted_closure(
            &scope,
            crate::fn_info!(tail_data, 1; with_declared(1)),
            &[&state],
        );
        listen(&tail, b"data", &data);
        let end = rooted_closure(&scope, crate::fn_info!(tail_ended, 0), &[&state]);
        listen(&tail, b"end", &end);
    }
    duplex.get_nanbox_f64()
}

/// The callback of the pipeline of the stages.
extern "C" fn stages_over(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let on_close = rooted_array_at(&state, ON_CLOSE);
    rooted_array_set(&state, ON_CLOSE, f64::from_bits(TAG_NULL));
    let duplex = rooted_array_at(&state, DUPLEX);
    if is_callable_value(on_close) {
        call_listener_args(undefined(), on_close, &[error]);
    } else if object_ptr_from_value(duplex).is_some()
        && (crate::value::js_is_truthy(error) != 0 || !is_true(&state, HAS_SIDE))
    {
        destroy_stream(duplex, error);
    }
    undefined()
}

extern "C" fn composed_write(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
    encoding: f64,
    callback: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let callback = scope.root_nanbox_f64(callback);
    let write = crate::runtime_state_key!(b"write");
    let more = call_method(rooted_array_at(&state, HEAD), write, &[chunk, encoding]);
    if more.is_some_and(|more| crate::value::js_is_truthy(more) != 0) {
        call_listener_args(undefined(), callback.get_nanbox_f64(), &[]);
    } else {
        rooted_array_set(&state, ON_DRAIN, callback.get_nanbox_f64());
    }
    undefined()
}

extern "C" fn composed_final(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let callback = scope.root_nanbox_f64(callback);
    let end = crate::runtime_state_key!(b"end");
    call_method(rooted_array_at(&state, HEAD), end, &[]);
    rooted_array_set(&state, ON_FINISH, callback.get_nanbox_f64());
    undefined()
}

extern "C" fn composed_read(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let resume = crate::runtime_state_key!(b"resume");
    call_method(rooted_array_at(&state, TAIL), resume, &[]);
    undefined()
}

extern "C" fn composed_destroy(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
    callback: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let error = scope.root_nanbox_f64(error);
    let callback = scope.root_nanbox_f64(callback);
    let is_over = |state| rooted_array_at(state, ON_CLOSE).to_bits() == TAG_NULL;
    if crate::value::js_is_truthy(error.get_nanbox_f64()) == 0 && !is_over(&state) {
        error.set_nanbox_f64(abort_error());
        // The composed stream answers for its stages.
        async_iterator::hold_error_listener(rooted_array_at(&state, TAIL));
    }
    rooted_array_set(&state, ON_DRAIN, undefined());
    rooted_array_set(&state, ON_FINISH, undefined());
    live_pipeline::destroy_stage(rooted_array_at(&state, TAIL), error.get_nanbox_f64());
    if is_over(&state) {
        let args = [error.get_nanbox_f64()];
        call_listener_args(undefined(), callback.get_nanbox_f64(), &args);
    } else {
        rooted_array_set(&state, ON_CLOSE, callback.get_nanbox_f64());
    }
    undefined()
}

extern "C" fn head_drained(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    call_waiting(&captured(&scope, closure, 0), ON_DRAIN, &[]);
    undefined()
}

/// A failed tail also fails the stream, whose 'finish' then sees it destroyed.
extern "C" fn tail_done(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let error = scope.root_nanbox_f64(error);
    let waiting = is_callable_value(rooted_array_at(&state, ON_FINISH));
    call_waiting(&state, ON_FINISH, &[]);
    if waiting && crate::value::js_is_truthy(error.get_nanbox_f64()) != 0 {
        destroy_stream(rooted_array_at(&state, DUPLEX), error.get_nanbox_f64());
    }
    undefined()
}

extern "C" fn tail_data(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let more = push_chunk(rooted_array_at(&state, DUPLEX), chunk);
    if crate::value::js_is_truthy(more) == 0 {
        let pause = crate::runtime_state_key!(b"pause");
        call_method(rooted_array_at(&state, TAIL), pause, &[]);
    }
    undefined()
}

extern "C" fn tail_ended(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let tail = scope.root_nanbox_f64(rooted_array_at(&state, TAIL));
    let end = rooted_closure(&scope, crate::fn_info!(composed_end, 0), &[&state]);
    // The `'finish'` of a Transform can follow its `'end'` here. The stages
    // must be over before the composed stream closes, or that is an abort.
    let value = tail.get_nanbox_f64();
    if is_transform_stream(value)
        && writable_side_ended(value)
        && writable_length(value) == 0.0
        && !has_truthy_hidden(value, hidden_finish_emitted_key())
    {
        listen(&tail, b"finish", &end);
    } else {
        call_listener_args(undefined(), end.get_nanbox_f64(), &[]);
    }
    undefined()
}

extern "C" fn composed_end(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    push_chunk(rooted_array_at(&state, DUPLEX), f64::from_bits(TAG_NULL));
    undefined()
}

/// `Duplex.from(function)`: the function gets what is written, and gives what
/// is read.
pub(super) fn duplex_from_function(function: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let state = new_state(&scope, INPUT_ENDED);
    let on = scope.root_nanbox_f64(boolean(true));
    let off = scope.root_nanbox_f64(boolean(false));
    let one = scope.root_nanbox_f64(1.0);
    let object_mode = crate::runtime_state_key!(b"objectMode");
    // One chunk at a time: the next is written when this one is taken.
    let read = rooted_closure(&scope, crate::fn_info!(input_taken, 0), &[&state]);
    let input = js_node_stream_readable_new(
        new_options(
            &scope,
            &[
                (object_mode, &on),
                (crate::runtime_state_key!(b"highWaterMark"), &one),
                (crate::runtime_state_key!(b"read"), &read),
            ],
        )
        .get_nanbox_f64(),
    );
    let input = scope.root_nanbox_f64(input);
    rooted_array_set(&state, INPUT, input.get_nanbox_f64());

    let controller =
        box_pointer(crate::event_target_hook_slots::js_abort_controller_new() as *const u8);
    let controller = scope.root_nanbox_f64(controller);
    let signal = crate::runtime_state_key!(b"signal");
    let signal_value = scope.root_nanbox_f64(signal.read_value(controller.get_nanbox_f64()));
    let options = new_options(&scope, &[(signal, &signal_value)]);
    let iterator = async_iterator::held_readable_iterator(input.get_nanbox_f64());
    let args = [iterator.unwrap_or(undefined()), options.get_nanbox_f64()];
    // SAFETY: the callee is a function, and `args` outlives the call.
    let result = scope.root_nanbox_f64(unsafe {
        crate::closure::js_native_call_value(
            function.get_nanbox_f64(),
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        )
    });

    let value = result.get_nanbox_f64();
    if is_classic_stream_instance_value(value)
        && js_node_stream_has_readable_side(value)
        && js_node_stream_has_writable_side(value)
    {
        // A constructor, and no stage.
        return value;
    }
    let write = rooted_closure(&scope, crate::fn_info!(function_write, 3), &[&state]);
    let mut fields = vec![
        (object_mode, &on),
        (crate::runtime_state_key!(b"write"), &write),
    ];
    let final_key = crate::runtime_state_key!(b"final");
    let reads = live_pipeline::is_iterable(value);
    let duplex = if reads {
        let finish = rooted_closure(&scope, crate::fn_info!(function_final, 1), &[&state]);
        fields.push((final_key, &finish));
        fields.push((crate::runtime_state_key!(b"highWaterMark"), &one));
        js_node_stream_duplex_new(new_options(&scope, &fields).get_nanbox_f64())
    } else {
        result.set_nanbox_f64(crate::promise::adapt_foreign_promise_value(value));
        if crate::promise::js_value_is_promise(result.get_nanbox_f64()) == 0 {
            let expected = "Iterable, AsyncIterable or AsyncFunction";
            throw_invalid_return(expected, "body", result.get_nanbox_f64());
        }
        let fulfilled = rooted_closure(
            &scope,
            crate::fn_info!(function_fulfilled, 1; with_declared(1)),
            &[&state],
        );
        let rejected = rooted_closure(
            &scope,
            crate::fn_info!(function_rejected, 1; with_declared(1)),
            &[&state],
        );
        let settled = then(&result, &fulfilled, &rejected);
        let settled = scope.root_nanbox_f64(settled);
        let info = crate::fn_info!(async_function_final, 1);
        let finish = rooted_closure(&scope, info, &[&state, &settled]);
        fields.push((final_key, &finish));
        fields.push((crate::runtime_state_key!(b"readable"), &off));
        js_node_stream_duplex_new(new_options(&scope, &fields).get_nanbox_f64())
    };
    let duplex = scope.root_nanbox_f64(duplex);
    rooted_array_set(&state, STAGE_DUPLEX, duplex.get_nanbox_f64());
    constructors::read_function_stage(
        duplex.get_nanbox_f64(),
        input.get_nanbox_f64(),
        reads.then(|| result.get_nanbox_f64()),
    );
    let inner = get_hidden_value(duplex.get_nanbox_f64(), STREAM_DESTROY_KEY);
    let inner = scope.root_nanbox_f64(inner.unwrap_or(undefined()));
    let info = crate::fn_info!(function_destroy, 2);
    let destroy = rooted_closure(&scope, info, &[&controller, &inner]);
    set_hidden_value(
        duplex.get_nanbox_f64(),
        STREAM_DESTROY_KEY,
        destroy.get_nanbox_f64(),
    );
    duplex.get_nanbox_f64()
}

/// `promise.then(fulfilled, rejected)`.
fn then(
    promise: &RuntimeHandle<'_>,
    fulfilled: &RuntimeHandle<'_>,
    rejected: &RuntimeHandle<'_>,
) -> f64 {
    let closure = |value: &RuntimeHandle<'_>| {
        raw_ptr_from_value(value.get_nanbox_f64()) as *mut ClosureHeader
    };
    let promise = raw_ptr_from_value(promise.get_nanbox_f64()) as *mut crate::promise::Promise;
    let next = crate::promise::js_promise_then(promise, closure(fulfilled), closure(rejected));
    box_pointer(next as *const u8)
}

/// The function took the chunk, or asks for the first one.
extern "C" fn input_taken(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let taken = rooted_array_at(&state, TAKEN);
    if is_callable_value(taken) {
        rooted_array_set(&state, TAKEN, undefined());
        next_tick(taken, &[]);
    }
    undefined()
}

extern "C" fn function_write(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
    _encoding: f64,
    callback: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    rooted_array_set(&state, TAKEN, callback);
    push_chunk(rooted_array_at(&state, INPUT), chunk);
    undefined()
}

/// End the input, and call `taken` when the function saw that.
fn end_input(state: &RuntimeHandle<'_>, taken: &RuntimeHandle<'_>) {
    let scope = RuntimeHandleScope::new();
    let input = scope.root_nanbox_f64(rooted_array_at(state, INPUT));
    listen(&input, b"end", taken);
    push_chunk(input.get_nanbox_f64(), f64::from_bits(TAG_NULL));
}

extern "C" fn function_final(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    end_input(&captured(&scope, closure, 0), &callback);
    undefined()
}

/// The writable side is done when the function is.
extern "C" fn async_function_final(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    let settled = captured(&scope, closure, 1);
    let callback = scope.root_nanbox_f64(callback);
    rooted_array_set(&state, INPUT_ENDED, boolean(true));
    let wait = rooted_closure(
        &scope,
        crate::fn_info!(wait_for_settled, 0),
        &[&settled, &callback],
    );
    end_input(&state, &wait);
    undefined()
}

extern "C" fn wait_for_settled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let settled = captured(&scope, closure, 0);
    let callback = captured(&scope, closure, 1);
    let fulfilled = rooted_closure(&scope, crate::fn_info!(final_fulfilled, 0), &[&callback]);
    let rejected = rooted_closure(
        &scope,
        crate::fn_info!(final_rejected, 1; with_declared(1)),
        &[&callback],
    );
    then(&settled, &fulfilled, &rejected);
    undefined()
}

extern "C" fn final_fulfilled(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    next_tick(
        js_closure_get_capture_f64(closure, 0),
        &[f64::from_bits(TAG_NULL)],
    );
    undefined()
}

extern "C" fn final_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    next_tick(js_closure_get_capture_f64(closure, 0), &[error]);
    undefined()
}

extern "C" fn function_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    if !matches!(value.to_bits(), TAG_NULL | TAG_UNDEFINED) {
        throw_invalid_return("nully", "body", value);
    }
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    if !is_true(&state, INPUT_ENDED) {
        // It takes no more input: who writes it must know.
        let error = abort_error();
        destroy_stream(rooted_array_at(&state, STAGE_DUPLEX), error);
    }
    undefined()
}

extern "C" fn function_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = captured(&scope, closure, 0);
    destroy_stream(rooted_array_at(&state, STAGE_DUPLEX), error);
    undefined()
}

extern "C" fn function_destroy(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    error: f64,
    callback: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let controller = captured(&scope, closure, 0);
    let inner = captured(&scope, closure, 1);
    let error = scope.root_nanbox_f64(error);
    let callback = scope.root_nanbox_f64(callback);
    let reason = if error.get_nanbox_u64() == TAG_NULL {
        undefined()
    } else {
        error.get_nanbox_f64()
    };
    let abort = crate::runtime_state_key!(b"abort");
    call_method(controller.get_nanbox_f64(), abort, &[reason]);
    let args = [error.get_nanbox_f64(), callback.get_nanbox_f64()];
    call_listener_args(this.get_nanbox_f64(), inner.get_nanbox_f64(), &args);
    undefined()
}
