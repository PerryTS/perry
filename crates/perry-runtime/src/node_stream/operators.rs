//! `map`, `filter`, `flatMap`, `take` and `drop` of a Readable, as the async
//! generators of node's `internal/streams/operators`: nothing is read before
//! the result is, and a chunk that comes later is waited for.
//!
//! An operator is the iterator that `Readable.from` drives. Its state is in the
//! captures of its `next` closure; every reaction captures that closure.

use super::*;
use crate::closure::JsThis;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::iter_result::iterator_result;
use crate::promise::Promise;

#[derive(Clone, Copy)]
#[repr(u32)]
enum Slot {
    Kind,
    Stream,
    /// The async iterator of `Stream`, from the first `next()` on.
    Source,
    /// `next()` of `Source` has not settled.
    Reading,
    /// `Source` ended, failed or was closed.
    SourceOver,
    /// The program's function and the options object it gets.
    Function,
    CallOptions,
    /// The `signal` option, or `undefined`.
    Signal,
    /// node's `number` of `take` and `drop`, `concurrency` and `highWaterMark`.
    Left,
    Concurrency,
    HighWater,
    /// node's `cnt`: calls of `Function` that have not settled.
    Running,
    /// The promises of the mapped chunks, oldest first.
    Queue,
    /// node's `done`: no further chunk is mapped.
    Sealed,
    /// The pump stopped at `Concurrency` or `HighWater`.
    Paused,
    /// The oldest promise was given out, and leaves the queue at the next pull.
    Yielded,
    /// The iterable of `flatMap` that is being given out.
    Inner,
    /// The promise of the `next()` that runs, and of the last one asked for.
    Result,
    Tail,
    /// `Result` waits for a promise to be queued.
    Hungry,
    Over,
}
const SLOTS: u32 = Slot::Over as u32 + 1;

const MAP: f64 = 0.0;
const FILTER: f64 = 1.0;
const FLAT_MAP: f64 = 2.0;
const TAKE: f64 = 3.0;
const DROP: f64 = 4.0;

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

struct Operator<'s>(RuntimeHandle<'s>);

impl<'s> Operator<'s> {
    /// The operator a reaction or a method captured.
    fn captured(scope: &'s RuntimeHandleScope, closure: *const ClosureHeader) -> Self {
        Self(scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0)))
    }
    fn cell(&self) -> *mut ClosureHeader {
        raw_ptr_from_value(self.0.get_nanbox_f64()) as *mut ClosureHeader
    }
    fn get(&self, slot: Slot) -> f64 {
        js_closure_get_capture_f64(self.cell(), slot as u32)
    }
    fn set(&self, slot: Slot, value: f64) {
        js_closure_set_capture_f64(self.cell(), slot as u32, value);
    }
    fn is(&self, slot: Slot) -> bool {
        self.get(slot).to_bits() == TAG_TRUE
    }
    fn mark(&self, slot: Slot, on: bool) {
        self.set(slot, f64::from_bits(if on { TAG_TRUE } else { TAG_FALSE }));
    }
    fn aborted(&self) -> bool {
        let signal = self.get(Slot::Signal);
        signal.to_bits() != TAG_UNDEFINED && signal_is_aborted(signal)
    }
    fn queued(&self) -> u32 {
        crate::array::js_array_length(raw_ptr_from_value(self.get(Slot::Queue)) as *const _)
    }
}

fn promise_ptr(value: f64) -> *mut Promise {
    crate::value::js_nanbox_get_pointer(value) as *mut Promise
}

fn is_pending(value: f64) -> bool {
    value.to_bits() != TAG_UNDEFINED && crate::promise::js_promise_state(promise_ptr(value)) == 0
}

/// `promise.then(fulfilled, rejected)`, both capturing the operator.
fn react(
    op: &Operator<'_>,
    promise: f64,
    fulfilled: *const crate::closure::JsFunctionInfo,
    rejected: *const crate::closure::JsFunctionInfo,
) {
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(promise);
    let fulfilled = rooted_closure(&scope, fulfilled, &[&op.0]);
    let rejected = rooted_closure(&scope, rejected, &[&op.0]);
    crate::promise::js_promise_attach_handlers(
        promise_ptr(promise.get_nanbox_f64()),
        raw_ptr_from_value(fulfilled.get_nanbox_f64()) as *const ClosureHeader,
        raw_ptr_from_value(rejected.get_nanbox_f64()) as *const ClosureHeader,
    );
}

/// What a call gave, as a promise: a throw is a rejection.
fn as_promise(outcome: Result<f64, f64>) -> f64 {
    match outcome {
        Ok(value) => {
            let value = crate::promise::adapt_foreign_promise_value(value);
            if crate::promise::js_value_is_promise(value) != 0 {
                value
            } else {
                resolved_promise(value)
            }
        }
        Err(reason) => rejected_promise(reason),
    }
}

/// `iterator.next()`, whose result goes to `fulfilled` or `rejected`.
fn call_next(
    op: &Operator<'_>,
    iterator: f64,
    fulfilled: *const crate::closure::JsFunctionInfo,
    rejected: *const crate::closure::JsFunctionInfo,
) {
    let next = as_promise(catch_pipeline_throw(|| unsafe {
        crate::runtime_state_key!(b"next").call_value(iterator, std::ptr::null(), 0)
    }));
    react(op, next, fulfilled, rejected);
}

/// `iterator.return()`; the iterator is given up, so what it answers is dropped.
fn call_return(iterator: f64) {
    if object_ptr_from_value(iterator).is_none() {
        return;
    }
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let answer = as_promise(catch_pipeline_throw(|| {
        let method = crate::runtime_state_key!(b"return").read_value(iterator.get_nanbox_f64());
        if !is_callable_value(method) {
            return UNDEFINED;
        }
        let this = JsThis::from_f64(iterator.get_nanbox_f64());
        unsafe { crate::closure::native_call_value_this(method, this, std::ptr::null(), 0) }
    }));
    crate::promise::mark_rejection_handled(promise_ptr(answer));
}

/// The source is read no more. A read that has not settled closes it when it
/// does, as node's `for await` leaves its loop only then.
fn close_source(op: &Operator<'_>) {
    if op.is(Slot::SourceOver) || op.is(Slot::Reading) {
        return;
    }
    op.mark(Slot::SourceOver, true);
    call_return(op.get(Slot::Source));
}

/// `flatMap` leaves the iterable it gives out.
fn close_inner(op: &Operator<'_>) {
    let scope = RuntimeHandleScope::new();
    let inner = scope.root_nanbox_f64(op.get(Slot::Inner));
    op.set(Slot::Inner, UNDEFINED);
    call_return(inner.get_nanbox_f64());
}

/// An iterator result as `(done, value)`; its getters can throw.
fn read_result(result: f64) -> Result<(bool, f64), f64> {
    let mut done = false;
    let value = catch_pipeline_throw(|| {
        let (ended, value) = consume_read_iter_result(result);
        done = ended;
        value
    })?;
    Ok((done, value))
}

/// The generator returns or throws: nothing comes after this result.
fn finish(op: &Operator<'_>, outcome: Result<(), f64>) {
    let scope = RuntimeHandleScope::new();
    let error = outcome.err().map(|reason| scope.root_nanbox_f64(reason));
    op.mark(Slot::Over, true);
    op.mark(Slot::Sealed, true);
    close_inner(op);
    close_source(op);
    match error {
        None => give(op, UNDEFINED, true),
        Some(reason) => {
            let result = promise_ptr(op.get(Slot::Result));
            crate::promise::js_promise_reject(result, reason.get_nanbox_f64());
        }
    }
}

/// Settle the `next()` that runs with `{ value, done }`. A stream has no `null`
/// chunk, so that one fails it.
fn give(op: &Operator<'_>, value: f64, done: bool) {
    if value.to_bits() == TAG_NULL {
        if let Err(reason) = catch_pipeline_throw(|| throw_writable_null_chunk()) {
            finish(op, Err(reason));
        }
        return;
    }
    let result = iterator_result(value, done);
    crate::promise::js_promise_resolve(promise_ptr(op.get(Slot::Result)), result);
}

/// Go on with the `next()` that runs, from where the last one stopped.
fn advance(op: &Operator<'_>) {
    let kind = op.get(Slot::Kind);
    if kind == TAKE || kind == DROP {
        if kind == TAKE && op.is(Slot::Yielded) && op.get(Slot::Left) <= 0.0 {
            finish(op, Ok(()));
            return;
        }
        read_source(op);
        return;
    }
    let inner = op.get(Slot::Inner);
    if inner.to_bits() != TAG_UNDEFINED {
        call_next(
            op,
            inner,
            crate::fn_info!(on_inner, 1),
            crate::fn_info!(on_inner_failed, 1),
        );
        return;
    }
    if op.is(Slot::Yielded) {
        op.mark(Slot::Yielded, false);
        crate::array::js_array_shift_f64(raw_ptr_from_value(op.get(Slot::Queue)) as *mut _);
        resume_pump(op);
    } else if op.get(Slot::Source).to_bits() == TAG_UNDEFINED {
        read_source(op);
    }
    if op.queued() == 0 {
        op.mark(Slot::Hungry, true);
    } else {
        await_oldest(op);
    }
}

fn await_oldest(op: &Operator<'_>) {
    let queue = raw_ptr_from_value(op.get(Slot::Queue)) as *const crate::array::ArrayHeader;
    react(
        op,
        crate::array::js_array_get_f64(queue, 0),
        crate::fn_info!(on_mapped, 1),
        crate::fn_info!(on_failed, 1),
    );
}

fn read_source(op: &Operator<'_>) {
    if op.get(Slot::Source).to_bits() == TAG_UNDEFINED {
        let kind = op.get(Slot::Kind);
        // `map` asks the signal at its first chunk, `take` and `drop` at once.
        if (kind == TAKE || kind == DROP) && op.aborted() {
            op.mark(Slot::SourceOver, true);
            finish(op, Err(abort_error()));
            return;
        }
        let source = crate::array::js_get_async_iterator(op.get(Slot::Stream));
        op.set(Slot::Source, source);
    }
    op.mark(Slot::Reading, true);
    call_next(
        op,
        op.get(Slot::Source),
        crate::fn_info!(on_chunk, 1),
        crate::fn_info!(on_source_failed, 1),
    );
}

extern "C" fn on_chunk(closure: *const ClosureHeader, _: JsThis, result: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator::captured(&scope, closure);
    let (ended, chunk) = match read_result(result) {
        Ok(read) => read,
        Err(reason) => return source_failed(&op, reason),
    };
    op.mark(Slot::Reading, false);
    let chunk = scope.root_nanbox_f64(chunk);
    if ended {
        op.mark(Slot::SourceOver, true);
    }
    if op.is(Slot::Sealed) {
        close_source(&op);
        return UNDEFINED;
    }
    let kind = op.get(Slot::Kind);
    if kind != TAKE && kind != DROP {
        pump_chunk(&op, ended, &chunk);
        return UNDEFINED;
    }
    let left = op.get(Slot::Left);
    op.set(Slot::Left, left - 1.0);
    if ended {
        finish(&op, Ok(()));
    } else if op.aborted() {
        finish(&op, Err(abort_error()));
    } else if (left > 0.0) == (kind == TAKE) {
        op.mark(Slot::Yielded, true);
        give(&op, chunk.get_nanbox_f64(), false);
    } else if kind == TAKE {
        finish(&op, Ok(()));
    } else {
        advance(&op);
    }
    UNDEFINED
}

extern "C" fn on_source_failed(closure: *const ClosureHeader, _: JsThis, reason: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    source_failed(&Operator::captured(&scope, closure), reason)
}

fn source_failed(op: &Operator<'_>, reason: f64) -> f64 {
    op.mark(Slot::Reading, false);
    op.mark(Slot::SourceOver, true);
    if op.is(Slot::Sealed) {
        return UNDEFINED;
    }
    let kind = op.get(Slot::Kind);
    if kind == TAKE || kind == DROP {
        finish(op, Err(reason));
    } else {
        op.mark(Slot::Sealed, true);
        queue(op, rejected_promise(reason));
    }
    UNDEFINED
}

/// One turn of node's `pump()`: call the function with the chunk, and go on to
/// the next one while neither limit is reached.
fn pump_chunk(op: &Operator<'_>, ended: bool, chunk: &RuntimeHandle<'_>) {
    if ended {
        op.mark(Slot::Sealed, true);
        queue(op, resolved_promise(iterator_result(UNDEFINED, true)));
        return;
    }
    if op.aborted() {
        op.mark(Slot::Sealed, true);
        close_source(op);
        queue(op, rejected_promise(abort_error()));
        return;
    }
    let scope = RuntimeHandleScope::new();
    let mapped = as_promise(catch_pipeline_throw(|| {
        crate::closure::js_closure_call2(
            callback_closure(op.get(Slot::Function)),
            crate::closure::plain_call_receiver(),
            chunk.get_nanbox_f64(),
            op.get(Slot::CallOptions),
        )
    }));
    let mapped = scope.root_nanbox_f64(mapped);
    op.set(Slot::Running, op.get(Slot::Running) + 1.0);
    let settled = rooted_closure(&scope, crate::fn_info!(call_settled, 1), &[&op.0, chunk]);
    let failed = rooted_closure(&scope, crate::fn_info!(call_failed, 1), &[&op.0]);
    let entry = crate::promise::js_promise_then(
        promise_ptr(mapped.get_nanbox_f64()),
        raw_ptr_from_value(settled.get_nanbox_f64()) as *const ClosureHeader,
        raw_ptr_from_value(failed.get_nanbox_f64()) as *const ClosureHeader,
    );
    queue(op, box_pointer(entry as *const u8));
    if op.is(Slot::Sealed) {
        // The function ended the result, which left this read to close.
        close_source(op);
    } else if at_limit(op) {
        op.mark(Slot::Paused, true);
    } else {
        read_source(op);
    }
}

fn at_limit(op: &Operator<'_>) -> bool {
    f64::from(op.queued()) >= op.get(Slot::HighWater)
        || op.get(Slot::Running) >= op.get(Slot::Concurrency)
}

fn resume_pump(op: &Operator<'_>) {
    if op.is(Slot::Paused) && !op.is(Slot::Sealed) && !at_limit(op) {
        op.mark(Slot::Paused, false);
        read_source(op);
    }
}

/// Queue a promise, and hand it to the `next()` that waits for one.
fn queue(op: &Operator<'_>, entry: f64) {
    let scope = RuntimeHandleScope::new();
    let entry = scope.root_nanbox_f64(entry);
    // It can reject long before its turn, which is no unhandled rejection.
    let info = crate::fn_info!(ignore, 1);
    react(op, entry.get_nanbox_f64(), info, info);
    let queue = raw_ptr_from_value(op.get(Slot::Queue)) as *mut crate::array::ArrayHeader;
    let queue = crate::array::js_array_push_f64(queue, entry.get_nanbox_f64());
    op.set(Slot::Queue, box_pointer(queue as *const u8));
    if op.is(Slot::Hungry) {
        op.mark(Slot::Hungry, false);
        await_oldest(op);
    }
}

extern "C" fn ignore(_: *const ClosureHeader, _: JsThis, _value: f64) -> f64 {
    UNDEFINED
}

/// The function's result settled. The queue gets `{ value, done: false }`, or
/// `undefined` for a chunk that `filter` drops.
extern "C" fn call_settled(closure: *const ClosureHeader, _: JsThis, value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let chunk = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    let op = Operator::captured(&scope, closure);
    op.set(Slot::Running, op.get(Slot::Running) - 1.0);
    resume_pump(&op);
    if op.get(Slot::Kind) != FILTER {
        iterator_result(value.get_nanbox_f64(), false)
    } else if crate::value::js_is_truthy(value.get_nanbox_f64()) != 0 {
        iterator_result(chunk.get_nanbox_f64(), false)
    } else {
        UNDEFINED
    }
}

extern "C" fn call_failed(closure: *const ClosureHeader, _: JsThis, reason: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator::captured(&scope, closure);
    op.set(Slot::Running, op.get(Slot::Running) - 1.0);
    op.mark(Slot::Sealed, true);
    rejected_promise(reason)
}

/// The oldest queued promise fulfilled.
extern "C" fn on_mapped(closure: *const ClosureHeader, _: JsThis, result: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator::captured(&scope, closure);
    if op.is(Slot::Over) {
        return UNDEFINED;
    }
    let dropped = result.to_bits() == TAG_UNDEFINED;
    let (ended, value) = if dropped {
        (false, UNDEFINED)
    } else {
        consume_read_iter_result(result)
    };
    let value = scope.root_nanbox_f64(value);
    if ended {
        finish(&op, Ok(()));
        return UNDEFINED;
    }
    if op.aborted() {
        finish(&op, Err(abort_error()));
        return UNDEFINED;
    }
    op.mark(Slot::Yielded, true);
    if dropped {
        advance(&op);
    } else if op.get(Slot::Kind) == FLAT_MAP {
        match catch_pipeline_throw(|| crate::array::js_get_async_iterator(value.get_nanbox_f64())) {
            Ok(inner) => {
                op.set(Slot::Inner, inner);
                advance(&op);
            }
            Err(reason) => finish(&op, Err(reason)),
        }
    } else {
        give(&op, value.get_nanbox_f64(), false);
    }
    UNDEFINED
}

extern "C" fn on_failed(closure: *const ClosureHeader, _: JsThis, reason: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator::captured(&scope, closure);
    if !op.is(Slot::Over) {
        finish(&op, Err(reason));
    }
    UNDEFINED
}

extern "C" fn on_inner(closure: *const ClosureHeader, _: JsThis, result: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator::captured(&scope, closure);
    if op.is(Slot::Over) {
        return UNDEFINED;
    }
    let (ended, value) = match read_result(result) {
        Ok(read) => read,
        Err(reason) => {
            op.set(Slot::Inner, UNDEFINED);
            finish(&op, Err(reason));
            return UNDEFINED;
        }
    };
    if ended {
        op.set(Slot::Inner, UNDEFINED);
        advance(&op);
    } else {
        give(&op, value, false);
    }
    UNDEFINED
}

extern "C" fn on_inner_failed(closure: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    Operator::captured(&scope, closure).set(Slot::Inner, UNDEFINED);
    on_failed(closure, this, reason)
}

/// `next()`. Its closure is the operator itself.
extern "C" fn next(closure: *const ClosureHeader, _: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator(scope.root_nanbox_f64(box_pointer(closure as *const u8)));
    let tail = op.get(Slot::Tail);
    // A generator runs one `next()` at a time.
    let last = if is_pending(tail) {
        let tail = scope.root_nanbox_f64(tail);
        let run = rooted_closure(&scope, crate::fn_info!(next_in_turn, 1), &[&op.0]);
        let run = || raw_ptr_from_value(run.get_nanbox_f64()) as *const ClosureHeader;
        let last =
            crate::promise::js_promise_then(promise_ptr(tail.get_nanbox_f64()), run(), run());
        scope.root_nanbox_f64(box_pointer(last as *const u8))
    } else {
        let result = start(&scope, &op);
        op.set(Slot::Tail, result.get_nanbox_f64());
        advance_or_end(&op);
        result
    };
    op.set(Slot::Tail, last.get_nanbox_f64());
    last.get_nanbox_f64()
}

fn start<'s>(scope: &'s RuntimeHandleScope, op: &Operator<'_>) -> RuntimeHandle<'s> {
    let result = crate::promise::js_promise_new();
    let result = scope.root_nanbox_f64(box_pointer(result as *const u8));
    op.set(Slot::Result, result.get_nanbox_f64());
    result
}

fn advance_or_end(op: &Operator<'_>) {
    if op.is(Slot::Over) {
        give(op, UNDEFINED, true);
    } else {
        advance(op);
    }
}

extern "C" fn next_in_turn(closure: *const ClosureHeader, _: JsThis, _settled: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator::captured(&scope, closure);
    let result = start(&scope, &op);
    advance_or_end(&op);
    result.get_nanbox_f64()
}

/// `return()`, which `destroy()` of the result calls. As that of a generator it
/// waits for the `next()` that runs, which can still bring the end.
extern "C" fn close(closure: *const ClosureHeader, _: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator::captured(&scope, closure);
    let tail = op.get(Slot::Tail);
    if is_pending(tail) {
        let tail = scope.root_nanbox_f64(tail);
        let run = rooted_closure(&scope, crate::fn_info!(close_in_turn, 1), &[&op.0]);
        let run = || raw_ptr_from_value(run.get_nanbox_f64()) as *const ClosureHeader;
        let last =
            crate::promise::js_promise_then(promise_ptr(tail.get_nanbox_f64()), run(), run());
        return box_pointer(last as *const u8);
    }
    close_now(&op)
}

extern "C" fn close_in_turn(closure: *const ClosureHeader, _: JsThis, _settled: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    close_now(&Operator::captured(&scope, closure))
}

fn close_now(op: &Operator<'_>) -> f64 {
    if !op.is(Slot::Over) {
        op.mark(Slot::Over, true);
        op.mark(Slot::Sealed, true);
        close_inner(op);
        close_source(op);
    }
    resolved_promise(iterator_result(UNDEFINED, true))
}

/// node's `validateObject(options)` and `validateAbortSignal(options.signal)`.
/// Gives the signal, or `undefined`.
fn checked_signal(options: f64) -> f64 {
    if matches!(options.to_bits(), TAG_UNDEFINED | TAG_NULL) {
        return UNDEFINED;
    }
    crate::validators::validate_object(options, "options");
    let signal = crate::runtime_state_key!(b"signal").read_value(options);
    if matches!(signal.to_bits(), TAG_UNDEFINED | TAG_NULL) {
        return UNDEFINED;
    }
    if crate::event_target_hook_slots::js_abort_signal_resolve_ptr(signal).is_null() {
        let expected = "an instance of AbortSignal";
        crate::validators::throw_invalid_arg_type("options.signal", expected, signal);
    }
    signal
}

/// `Math.floor(options[key])`, checked as node does. `None` when it is absent.
fn checked_limit(
    options: &RuntimeHandle<'_>,
    key: crate::runtime_state_key::NamedStateKey,
    name: &str,
    min: f64,
) -> Option<f64> {
    if matches!(options.get_nanbox_u64(), TAG_UNDEFINED | TAG_NULL) {
        return None;
    }
    let value = key.read_value(options.get_nanbox_f64());
    if matches!(value.to_bits(), TAG_UNDEFINED | TAG_NULL) {
        return None;
    }
    let value = crate::builtins::js_number_coerce(value).floor();
    let max = 9_007_199_254_740_991.0;
    Some(crate::validators::validate_integer(value, name, min, max))
}

struct Limits {
    left: f64,
    concurrency: f64,
    high_water: f64,
}

/// `Readable.from(operator)`.
fn operator_stream(
    kind: f64,
    stream: &RuntimeHandle<'_>,
    function: &RuntimeHandle<'_>,
    signal: &RuntimeHandle<'_>,
    limits: Limits,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let op = Operator(scope.root_nanbox_f64(box_pointer(js_closure_alloc(
        crate::fn_info!(next, 0; with_declared(0)),
        SLOTS,
    ) as *const u8)));
    for slot in 0..SLOTS {
        js_closure_set_capture_f64(op.cell(), slot, UNDEFINED);
    }
    op.set(Slot::Kind, kind);
    op.set(Slot::Stream, stream.get_nanbox_f64());
    op.set(Slot::Function, function.get_nanbox_f64());
    op.set(Slot::Signal, signal.get_nanbox_f64());
    op.set(Slot::Left, limits.left);
    op.set(Slot::Concurrency, limits.concurrency);
    op.set(Slot::HighWater, limits.high_water);
    op.set(Slot::Running, 0.0);
    if kind != TAKE && kind != DROP {
        let queue = rooted_empty_array(&scope);
        op.set(Slot::Queue, queue.get_nanbox_f64());
        op.set(Slot::CallOptions, call_options(signal));
    }
    let close = rooted_closure(
        &scope,
        crate::fn_info!(close, 0; with_declared(0)),
        &[&op.0],
    );
    let iterator = box_pointer(crate::object::js_object_alloc(0, 2) as *const u8);
    let iterator = scope.root_nanbox_f64(iterator);
    for (key, method) in [
        (crate::runtime_state_key!(b"next"), &op.0),
        (crate::runtime_state_key!(b"return"), &close),
    ] {
        set_visible_own_value(iterator.get_nanbox_f64(), key, method.get_nanbox_f64());
    }
    js_node_stream_readable_from(iterator.get_nanbox_f64())
}

/// The `{ signal }` that the program's function gets as its second argument.
fn call_options(signal: &RuntimeHandle<'_>) -> f64 {
    let scope = RuntimeHandleScope::new();
    let signal = if signal.get_nanbox_u64() == TAG_UNDEFINED {
        use crate::event_target_hook_slots::{js_abort_controller_new, js_abort_controller_signal};
        box_pointer(js_abort_controller_signal(js_abort_controller_new()) as *const u8)
    } else {
        signal.get_nanbox_f64()
    };
    let signal = scope.root_nanbox_f64(signal);
    let options = box_pointer(crate::object::js_object_alloc(0, 1) as *const u8);
    let options = scope.root_nanbox_f64(options);
    let key = crate::runtime_state_key!(b"signal");
    set_visible_own_value(options.get_nanbox_f64(), key, signal.get_nanbox_f64());
    options.get_nanbox_f64()
}

fn mapping_operator(kind: f64, stream: f64, function: f64, options: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let [stream, function, options] =
        [stream, function, options].map(|value| scope.root_nanbox_f64(value));
    crate::validators::validate_function(function.get_nanbox_f64(), "fn");
    let signal = scope.root_nanbox_f64(checked_signal(options.get_nanbox_f64()));
    let concurrency = crate::runtime_state_key!(b"concurrency");
    let concurrency = checked_limit(&options, concurrency, "options.concurrency", 1.0);
    let concurrency = concurrency.unwrap_or(1.0);
    let high_water = crate::runtime_state_key!(b"highWaterMark");
    let high_water = checked_limit(&options, high_water, "options.highWaterMark", 0.0);
    let limits = Limits {
        left: 0.0,
        concurrency,
        high_water: high_water.unwrap_or(concurrency - 1.0) + concurrency,
    };
    operator_stream(kind, &stream, &function, &signal, limits)
}

fn counting_operator(kind: f64, stream: f64, count: f64, options: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let [stream, count, options] =
        [stream, count, options].map(|value| scope.root_nanbox_f64(value));
    let signal = scope.root_nanbox_f64(checked_signal(options.get_nanbox_f64()));
    let left = crate::builtins::js_number_coerce(count.get_nanbox_f64());
    if left < 0.0 {
        let received = crate::validators::format_range_received(left);
        crate::validators::throw_out_of_range("number", ">= 0", &received);
    }
    let limits = Limits {
        left: if left.is_nan() { 0.0 } else { left },
        concurrency: 1.0,
        high_water: 1.0,
    };
    let function = scope.root_nanbox_f64(UNDEFINED);
    operator_stream(kind, &stream, &function, &signal, limits)
}

macro_rules! operator {
    ($name:ident, $build:ident, $kind:ident) => {
        pub(in crate::node_stream) extern "C" fn $name(
            closure: *const ClosureHeader,
            this: JsThis,
            argument: f64,
            options: f64,
        ) -> f64 {
            $build($kind, this_value(closure, this), argument, options)
        }
    };
}
operator!(ns_iter_map, mapping_operator, MAP);
operator!(ns_iter_filter, mapping_operator, FILTER);
operator!(ns_iter_flat_map, mapping_operator, FLAT_MAP);
operator!(ns_iter_take, counting_operator, TAKE);
operator!(ns_iter_drop, counting_operator, DROP);
