//! node's `eos()` (`lib/internal/streams/end-of-stream.js`, 26.12.1): the one
//! place that decides when a stream is done. `finished()` in its two forms,
//! `pipeline()` and `addAbortSignal()` ask it.
//!
//! A stream of `node:stream` answers from its state record. Any other one (a
//! socket, an HTTP message, an HTTP/2 stream, a child's pipe, an fs stream or
//! an emitter of the program) answers through its public properties, and its
//! listeners go through its own `on`.
use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::runtime_state_key::NamedStateKey;

/// What node's `options` ask for; `None` is a side the stream decides.
pub(crate) struct EosOptions {
    pub(crate) readable: Option<bool>,
    pub(crate) writable: Option<bool>,
    /// `error: false` leaves `'error'` to the program.
    pub(crate) error: bool,
    /// node's `kEosNodeSynchronousCallback`: a stream that is done already
    /// calls back before `eos()` returns.
    pub(crate) sync: bool,
    /// The promise form's `cleanup: true`: no listener stays after the callback.
    pub(crate) cleanup: bool,
}

impl EosOptions {
    pub(crate) const ALL: Self = Self {
        readable: None,
        writable: None,
        error: true,
        sync: false,
        cleanup: false,
    };

    pub(super) const fn sides(readable: bool, writable: bool) -> Self {
        Self {
            readable: Some(readable),
            writable: Some(writable),
            ..Self::ALL
        }
    }

    /// The options object of a program; `promise` is the form that settles one.
    /// Reading it can run getters.
    pub(crate) fn of(options: f64, promise: bool) -> Self {
        let scope = RuntimeHandleScope::new();
        let options = scope.root_nanbox_f64(options);
        let error = option(&options, crate::runtime_state_key!(b"error")).map(f64::to_bits);
        let cleanup = promise
            && side_option(&options, crate::runtime_state_key!(b"cleanup")).unwrap_or(false);
        Self {
            readable: side_option(&options, crate::runtime_state_key!(b"readable")),
            writable: side_option(&options, crate::runtime_state_key!(b"writable")),
            error: error != Some(TAG_FALSE),
            sync: promise,
            cleanup,
        }
    }
}

fn option(options: &RuntimeHandle<'_>, key: NamedStateKey) -> Option<f64> {
    object_ptr_from_value(options.get_nanbox_f64())?;
    Some(key.read_value(options.get_nanbox_f64()))
}

/// `options.side ?? default`.
fn side_option(options: &RuntimeHandle<'_>, key: NamedStateKey) -> Option<bool> {
    option(options, key)
        .filter(|value| !matches!(value.to_bits(), TAG_UNDEFINED | TAG_NULL))
        .map(|value| crate::value::js_is_truthy(value) != 0)
}

/// node's `isNodeStream`. A web stream has neither method pair.
pub(crate) fn is_node_stream(value: f64) -> bool {
    if is_classic_stream_instance_value(value) {
        return true;
    }
    if !JSValue::from_bits(value.to_bits()).is_pointer() && !is_handle(value) {
        return false;
    }
    if is_callable_value(value) || is_array_like_value(value) {
        return false;
    }
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    has_method(&value, crate::runtime_state_key!(b"on"))
        && (has_method(&value, crate::runtime_state_key!(b"write"))
            || has_method(&value, crate::runtime_state_key!(b"pipe")))
}

/// A native object that lives behind a number and not in the heap.
pub(super) fn is_handle(value: f64) -> bool {
    value.to_bits() & crate::value::TAG_MASK == crate::value::HANDLE_TAG
}

pub(super) fn has_method(stream: &RuntimeHandle<'_>, key: NamedStateKey) -> bool {
    is_callable_value(key.read_value(stream.get_nanbox_f64()))
}

/// A boolean property, or `None` for one of any other type.
pub(super) fn flag_of(stream: &RuntimeHandle<'_>, key: NamedStateKey) -> Option<bool> {
    match key.read_value(stream.get_nanbox_f64()).to_bits() {
        TAG_TRUE => Some(true),
        TAG_FALSE => Some(false),
        _ => None,
    }
}

fn is_classic(stream: &RuntimeHandle<'_>) -> bool {
    is_classic_stream_instance_value(stream.get_nanbox_f64())
}

/// node's `isReadableNodeStream`. A message that only sends counts as one too:
/// it inherits `pipe`, so without options only its `'close'` is its end.
fn has_readable(stream: &RuntimeHandle<'_>) -> bool {
    if is_classic(stream) {
        return js_node_stream_has_readable_side(stream.get_nanbox_f64());
    }
    reads(stream) || has_method(stream, crate::runtime_state_key!(b"setHeader"))
}

/// The readable side is one that can end, node's strict `isReadableNodeStream`.
fn reads(stream: &RuntimeHandle<'_>) -> bool {
    if is_classic(stream) {
        return js_node_stream_has_readable_side(stream.get_nanbox_f64());
    }
    flag_of(stream, crate::runtime_state_key!(b"readableEnded")).is_some()
}

fn has_writable(stream: &RuntimeHandle<'_>) -> bool {
    if is_classic(stream) {
        return js_node_stream_has_writable_side(stream.get_nanbox_f64());
    }
    has_method(stream, crate::runtime_state_key!(b"write"))
}

/// The error the stream failed with, that of the writable side first.
fn errored(stream: &RuntimeHandle<'_>) -> Option<f64> {
    let value = stream.get_nanbox_f64();
    let error = if is_classic(stream) {
        // An `'error'` that the program emits itself fails no stream.
        if !stream_errored(value) && !readable_errored(value) {
            return None;
        }
        stage_error(value)?
    } else if has_method(stream, crate::runtime_state_key!(b"setHeader")) {
        // A message that is sent has no such state: its `'error'` tells.
        return None;
    } else {
        crate::runtime_state_key!(b"errored").read_value(stream.get_nanbox_f64())
    };
    // `true` says that it failed, and no more.
    (error.to_bits() != TAG_TRUE && crate::value::js_is_truthy(error) != 0).then_some(error)
}

/// `'end'` was emitted, or nothing is left to come before it.
pub(super) fn readable_finished(stream: &RuntimeHandle<'_>) -> bool {
    let value = stream.get_nanbox_f64();
    if is_classic(stream) {
        return js_node_stream_has_readable_side(value)
            && errored_value(value).is_none()
            && (has_truthy_hidden(value, hidden_end_emitted_key())
                || stream_hidden_ended(value) && pending_readable_chunk_count(value) == 0);
    }
    flag_of(stream, crate::runtime_state_key!(b"readableEnded")) == Some(true)
        || http2_readable_finished(stream) == Some(true)
}

/// What an HTTP/2 stream or request answers here apart from `readableEnded`.
fn http2_readable_finished(stream: &RuntimeHandle<'_>) -> Option<bool> {
    let value = stream.get_nanbox_f64();
    let handle = match is_handle(value) {
        true => value,
        false => crate::object::node_http2::native_handle(value)?,
    };
    let scope = RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    flag_of(&handle, crate::runtime_state_key!(b"@@readableFinished"))
}

/// `'finish'` was emitted, or everything is written.
fn writable_finished(stream: &RuntimeHandle<'_>) -> bool {
    let value = stream.get_nanbox_f64();
    if is_classic(stream) {
        return js_node_stream_has_writable_side(value)
            && (has_truthy_hidden(value, hidden_finish_emitted_key())
                || writable_errored_value(value).is_none()
                    && writable_side_ended(value)
                    && writable_length(value) == 0.0);
    }
    flag_of(stream, crate::runtime_state_key!(b"writableFinished")) == Some(true)
}

/// A write, or the `'finish'` of a side that ended, is still under way.
fn finish_pending(stream: &RuntimeHandle<'_>) -> bool {
    let value = stream.get_nanbox_f64();
    is_classic(stream)
        && !has_truthy_hidden(value, hidden_finish_emitted_key())
        && (writable_side_ended(value) || writable_length(value) > 0.0 || writable_writing(value))
}

fn is_destroyed(stream: &RuntimeHandle<'_>) -> bool {
    let value = stream.get_nanbox_f64();
    if is_classic(stream) {
        return writable_destroyed(value) || stream_destroyed(value);
    }
    flag_of(stream, crate::runtime_state_key!(b"destroyed")) == Some(true)
}

/// node's `isClosed`, which is that of the readable side of a Duplex.
fn is_closed(stream: &RuntimeHandle<'_>) -> bool {
    if is_classic(stream) {
        return readable_side_flag(stream.get_nanbox_f64(), Slot::Closed);
    }
    flag_of(stream, crate::runtime_state_key!(b"closed")) == Some(true)
}

/// node's `isReadable`; `None` for a stream that does not say.
pub(super) fn is_readable(stream: &RuntimeHandle<'_>) -> Option<bool> {
    let readable = flag_of(stream, crate::runtime_state_key!(b"readable"))?;
    let ended = if is_classic(stream) {
        has_truthy_hidden(stream.get_nanbox_f64(), hidden_end_emitted_key())
    } else {
        readable_finished(stream)
    };
    Some(readable && !is_destroyed(stream) && !ended)
}

/// node's `isWritable`; `None` for a stream that does not say.
pub(super) fn is_writable(stream: &RuntimeHandle<'_>) -> Option<bool> {
    let writable = flag_of(stream, crate::runtime_state_key!(b"writable"))?;
    let ended = flag_of(stream, crate::runtime_state_key!(b"writableEnded")) == Some(true);
    Some(writable && !is_destroyed(stream) && !ended)
}

/// `'close'` comes by itself behind the last `'end'` or `'finish'`. A native
/// stream does not promise that, except the answer to a client request.
fn will_emit_close(stream: &RuntimeHandle<'_>) -> bool {
    let value = stream.get_nanbox_f64();
    if is_classic(stream) {
        let closed = if js_node_stream_has_writable_side(value) {
            has_truthy_hidden(value, Slot::Closed)
        } else {
            readable_side_flag(value, Slot::Closed)
        };
        return !closed && stream_auto_destroy_enabled(value) && stream_emit_close_enabled(value);
    }
    !is_closed(stream)
        && flag_of(stream, crate::runtime_state_key!(b"complete")).is_some()
        && http2_readable_finished(stream).is_none()
}

// The state of one call, a GC array that its listeners share.
const STREAM: u32 = 0;
const CALLBACK: u32 = 1;
const FLAGS: u32 = 2;
const SIGNAL: u32 = 3;
const ON_ABORT: u32 = 4;
/// The listeners, in the order of [`EVENTS`].
const LISTENERS: u32 = 5;
const EVENTS: [&[u8]; 6] = [b"end", b"finish", b"error", b"close", b"aborted", b"abort"];

const READABLE: u32 = 1;
const WRITABLE: u32 = 2;
const READABLE_DONE: u32 = 4;
const WRITABLE_DONE: u32 = 8;
const WILL_EMIT_CLOSE: u32 = 16;
const SETTLED: u32 = 32;
const CLEANUP: u32 = 64;

fn flags_of(state: &RuntimeHandle<'_>) -> u32 {
    rooted_array_at(state, FLAGS) as u32
}

fn set_flags(state: &RuntimeHandle<'_>, flags: u32) {
    rooted_array_set(state, FLAGS, f64::from(flags));
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

/// The error of a stream that closed: its own, or that of a side that `flags`
/// asks for and that never ended.
fn close_error(stream: &RuntimeHandle<'_>, flags: u32) -> Option<f64> {
    let has = |flag| flags & flag != 0;
    errored(stream).or_else(|| {
        let cut =
            has(READABLE) && !has(READABLE_DONE) && reads(stream) && !readable_finished(stream)
                || has(WRITABLE) && !has(WRITABLE_DONE) && !writable_finished(stream);
        cut.then(pipeline_premature_close_error)
    })
}

/// `Some` when no event is to come: the outcome is known now.
fn outcome_now(stream: &RuntimeHandle<'_>, flags: u32) -> Option<Option<f64>> {
    let has = |flag| flags & flag != 0;
    if is_closed(stream) {
        return Some(close_error(stream, flags));
    }
    let error_emitted = is_classic(stream)
        && get_hidden_value(stream.get_nanbox_f64(), hidden_error_key()).is_some()
        && errored(stream).is_some();
    let done = if error_emitted {
        !has(WILL_EMIT_CLOSE)
    } else {
        !has(READABLE)
            && (!has(WILL_EMIT_CLOSE) || is_readable(stream) == Some(true))
            && (has(WRITABLE_DONE) || is_writable(stream) == Some(false))
            && !finish_pending(stream)
            || !has(WRITABLE)
                && (!has(WILL_EMIT_CLOSE) || is_writable(stream) == Some(true))
                && (has(READABLE_DONE) || is_readable(stream) == Some(false))
    };
    done.then(|| errored(stream))
}

/// Call `callback` of the stream once `stream` is done, with its error if it
/// failed. Answers node's cleanup function.
pub(crate) fn eos(
    stream: &RuntimeHandle<'_>,
    options: &EosOptions,
    signal: Option<f64>,
    callback: &RuntimeHandle<'_>,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let signal = scope.root_nanbox_f64(signal.unwrap_or(undefined()));
    follow_replaced_state(stream.get_nanbox_f64());

    let sides = [has_readable(stream), has_writable(stream)];
    let readable = options.readable.unwrap_or(sides[0]);
    let writable = options.writable.unwrap_or(sides[1]);
    let mut flags = 0;
    for (on, flag) in [
        (readable, READABLE),
        (writable, WRITABLE),
        (readable_finished(stream), READABLE_DONE),
        (writable_finished(stream), WRITABLE_DONE),
        (
            sides == [readable, writable] && will_emit_close(stream),
            WILL_EMIT_CLOSE,
        ),
        (options.cleanup, CLEANUP),
    ] {
        if on {
            flags |= flag;
        }
    }

    let state = rooted_empty_array(&scope);
    rooted_array_push(&state, stream.get_nanbox_f64());
    rooted_array_push(&state, callback.get_nanbox_f64());
    rooted_array_push(&state, f64::from(flags));
    for _ in SIGNAL..LISTENERS + EVENTS.len() as u32 {
        rooted_array_push(&state, undefined());
    }

    let mut now = outcome_now(stream, flags).map(|error| error.unwrap_or(undefined()));
    if now.is_some() {
        if options.error {
            let error = scope.root_nanbox_f64(now.unwrap_or(undefined()));
            let hold = rooted_closure(&scope, crate::fn_info!(eos_nothing, 0), &[]);
            listen(&state, stream, 2, &hold);
            now = Some(error.get_nanbox_f64());
        }
    } else if signal_is_aborted(signal.get_nanbox_f64()) {
        now = Some(abort_error_of(signal.get_nanbox_f64()));
    }
    if let Some(error) = now {
        let error = scope.root_nanbox_f64(error);
        let cleanup = rooted_closure(&scope, crate::fn_info!(eos_cleanup, 0), &[&state]);
        let settle = rooted_closure(&scope, crate::fn_info!(eos_settled, 0), &[&state, &error]);
        let job = raw_ptr_from_value(settle.get_nanbox_f64());
        if options.sync {
            eos_settled(
                job as *const ClosureHeader,
                crate::closure::JsThis::UNDEFINED,
            );
        } else {
            crate::builtins::js_queue_next_tick(job as i64);
        }
        return cleanup.get_nanbox_f64();
    }

    let close = rooted_closure(&scope, crate::fn_info!(eos_closed, 0), &[&state]);
    if flags & WILL_EMIT_CLOSE == 0
        && !is_classic(stream)
        && flag_of(stream, crate::runtime_state_key!(b"aborted")).is_some()
    {
        listen(&state, stream, 4, &close);
        // A client request, which can have an `'error'` after it.
        if has_method(stream, crate::runtime_state_key!(b"setHeader"))
            && has_method(stream, crate::runtime_state_key!(b"abort"))
        {
            listen(&state, stream, 5, &close);
        }
    }
    let end = rooted_closure(&scope, crate::fn_info!(eos_ended, 0), &[&state]);
    listen(&state, stream, 0, &end);
    let finish = rooted_closure(&scope, crate::fn_info!(eos_finished, 0), &[&state]);
    listen(&state, stream, 1, &finish);
    if options.error {
        let failed = rooted_closure(
            &scope,
            crate::fn_info!(eos_failed, 1; with_declared(1)),
            &[&state],
        );
        listen(&state, stream, 2, &failed);
    }
    listen(&state, stream, 3, &close);

    if object_ptr_from_value(signal.get_nanbox_f64()).is_some() {
        let abort = rooted_closure(&scope, crate::fn_info!(eos_aborted, 0), &[&state]);
        rooted_array_set(&state, SIGNAL, signal.get_nanbox_f64());
        rooted_array_set(&state, ON_ABORT, abort.get_nanbox_f64());
        if signal_is_aborted(signal.get_nanbox_f64()) {
            // A `'newListener'` handler of the program aborted it just now.
            crate::builtins::js_queue_microtask(raw_ptr_from_value(abort.get_nanbox_f64()) as i64);
        } else {
            listen_to_abort(&signal, &abort);
        }
    }
    rooted_closure(&scope, crate::fn_info!(eos_cleanup, 0), &[&state]).get_nanbox_f64()
}

/// Add `listener` for `EVENTS[index]` and keep it for the cleanup.
fn listen(
    state: &RuntimeHandle<'_>,
    stream: &RuntimeHandle<'_>,
    index: usize,
    listener: &RuntimeHandle<'_>,
) {
    rooted_array_set(state, LISTENERS + index as u32, listener.get_nanbox_f64());
    destination_listener(
        stream.get_nanbox_f64(),
        EVENTS[index],
        listener.get_nanbox_f64(),
        false,
    );
}

pub(super) fn listen_to_abort(signal: &RuntimeHandle<'_>, listener: &RuntimeHandle<'_>) {
    let abort = literal_string_value(b"abort");
    if let Some(signal) = object_ptr_from_value(signal.get_nanbox_f64()) {
        crate::event_target_hook_slots::js_abort_signal_add_listener(
            signal,
            abort,
            listener.get_nanbox_f64(),
        );
    }
}

/// Take `listener` from the signal, if there is one.
pub(super) fn leave_signal(signal: &RuntimeHandle<'_>, listener: &RuntimeHandle<'_>) {
    let abort = literal_string_value(b"abort");
    if let Some(signal) = object_ptr_from_value(signal.get_nanbox_f64()) {
        crate::event_target_hook_slots::js_abort_signal_remove_listener(
            signal,
            abort,
            listener.get_nanbox_f64(),
        );
    }
}

/// Call back, once.
fn settle(state: &RuntimeHandle<'_>, error: Option<f64>) {
    let flags = flags_of(state);
    if flags & SETTLED != 0 {
        return;
    }
    set_flags(state, flags | SETTLED);
    let scope = RuntimeHandleScope::new();
    let error = error.map(|error| scope.root_nanbox_f64(error));
    let signal = scope.root_nanbox_f64(rooted_array_at(state, SIGNAL));
    let on_abort = scope.root_nanbox_f64(rooted_array_at(state, ON_ABORT));
    leave_signal(&signal, &on_abort);
    if flags & CLEANUP != 0 {
        remove_listeners(state);
    }
    let stream = rooted_array_at(state, STREAM);
    let callback = rooted_array_at(state, CALLBACK);
    match error {
        Some(error) => call_listener_args(stream, callback, &[error.get_nanbox_f64()]),
        None => call_listener_args(stream, callback, &[]),
    };
}

/// One side is done: call back when the other one is too, unless `'close'`
/// comes behind it.
fn side_done(state: &RuntimeHandle<'_>, side: u32) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(rooted_array_at(state, STREAM));
    let (other, other_done, other_open) = if side == READABLE_DONE {
        let key = crate::runtime_state_key!(b"writable");
        (WRITABLE, WRITABLE_DONE, key)
    } else {
        let key = crate::runtime_state_key!(b"readable");
        (READABLE, READABLE_DONE, key)
    };
    // It can run a getter of the program, which can settle this call.
    let destroyed = is_destroyed(&stream);
    let mut flags = flags_of(state) | side;
    // A stream that is destroyed here is one the program drives itself.
    if destroyed {
        flags &= !WILL_EMIT_CLOSE;
    }
    set_flags(state, flags);
    if flags & WILL_EMIT_CLOSE != 0
        && (flags & other != 0 || flag_of(&stream, other_open) != Some(true))
    {
        return;
    }
    if flags & other == 0 || flags & other_done != 0 {
        settle(state, None);
    }
}

/// An emitter of the program may have no `'finish'`: it is written to its end
/// once it is not `writable` at its `'end'` or `'close'`.
fn finish_without_event(state: &RuntimeHandle<'_>) {
    let flags = flags_of(state);
    if flags & (WRITABLE | WRITABLE_DONE | SETTLED) != WRITABLE {
        return;
    }
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(rooted_array_at(state, STREAM));
    if is_classic(&stream)
        || flag_of(&stream, crate::runtime_state_key!(b"writableFinished")).is_some()
    {
        return;
    }
    let writable = crate::runtime_state_key!(b"writable").read_value(stream.get_nanbox_f64());
    if crate::value::js_is_truthy(writable) == 0 {
        side_done(state, WRITABLE_DONE);
    }
}

extern "C" fn eos_ended(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    finish_without_event(&state);
    side_done(&state, READABLE_DONE);
    undefined()
}

extern "C" fn eos_finished(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    side_done(&state, WRITABLE_DONE);
    undefined()
}

/// It stays on the stream after the callback ran, as node's does, so that a
/// later error is not an unhandled one.
extern "C" fn eos_failed(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    settle(&state, Some(error));
    undefined()
}

extern "C" fn eos_closed(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    finish_without_event(&state);
    let flags = flags_of(&state);
    if flags & SETTLED == 0 {
        let stream = scope.root_nanbox_f64(rooted_array_at(&state, STREAM));
        let error = close_error(&stream, flags);
        settle(&state, error);
    }
    undefined()
}

/// The outcome was known at the call.
extern "C" fn eos_settled(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let error = js_closure_get_capture_f64(closure, 1);
    settle(&state, (error.to_bits() != TAG_UNDEFINED).then_some(error));
    undefined()
}

extern "C" fn eos_aborted(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let flags = flags_of(&state);
    // An `'error'` out of a `'removeListener'` handler does not come first.
    set_flags(&state, flags | SETTLED);
    remove_listeners(&state);
    set_flags(&state, flags);
    let error = abort_error_of(rooted_array_at(&state, SIGNAL));
    settle(&state, Some(error));
    undefined()
}

extern "C" fn eos_nothing(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    undefined()
}

/// node's cleanup: the callback does not run any more, and the stream has none
/// of the listeners.
extern "C" fn eos_cleanup(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    set_flags(&state, flags_of(&state) | SETTLED);
    let signal = scope.root_nanbox_f64(rooted_array_at(&state, SIGNAL));
    let on_abort = scope.root_nanbox_f64(rooted_array_at(&state, ON_ABORT));
    leave_signal(&signal, &on_abort);
    remove_listeners(&state);
    undefined()
}

fn remove_listeners(state: &RuntimeHandle<'_>) {
    for (index, event) in EVENTS.into_iter().enumerate() {
        let listener = rooted_array_at(state, LISTENERS + index as u32);
        if is_callable_value(listener) {
            destination_listener(rooted_array_at(state, STREAM), event, listener, true);
        }
    }
}
