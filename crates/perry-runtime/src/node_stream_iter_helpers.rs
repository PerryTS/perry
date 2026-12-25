//! node:stream — async-consume + iterator-helper machinery (map/filter/reduce/compose/...) (split out of node_stream.rs for the 2000-line
//! file-size gate, #1987). Shares the parent module's constants, hidden-key
//! accessors and state primitives via `use super::*`.
use super::*;
use crate::closure::{
    js_closure_alloc, js_closure_get_capture_f64, js_closure_get_capture_ptr,
    js_closure_set_capture_f64, js_closure_set_capture_ptr, ClosureHeader,
};
use crate::value::JSValue;

pub(super) extern "C" fn ns_undefined0(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

/// Extract the callback's closure pointer, or null when the argument
/// isn't a heap pointer (e.g. a missing/undefined callback).
#[inline]
pub(super) fn callback_closure(value: f64) -> *const ClosureHeader {
    let raw = raw_ptr_from_value(value);
    if raw < 0x10000 {
        std::ptr::null()
    } else {
        raw as *const ClosureHeader
    }
}

/// Wrap `value` in an already-fulfilled Promise, NaN-boxed.
#[inline]
pub(super) fn resolved_promise(value: f64) -> f64 {
    let promise = crate::promise::js_promise_resolved(value);
    box_pointer(promise as *const u8)
}

/// Build a fresh Readable whose retained chunks are `chunks`.
#[cfg(test)]
pub(super) fn readable_from_chunks(chunks: *const crate::array::ArrayHeader) -> f64 {
    js_node_stream_readable_from(box_pointer(chunks as *const u8))
}

/// NaN-box a freshly-allocated string.
#[inline]
pub(super) fn string_value(bytes: &[u8]) -> f64 {
    let ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

/// NaN-box a literal (an event name, say) without allocating; see `hidden_key`.
#[inline]
pub(super) fn literal_string_value(bytes: &'static [u8]) -> f64 {
    f64::from_bits(JSValue::string_ptr(hidden_key(bytes)).bits())
}

/// node's `AbortError` (code `ABORT_ERR`), an Error.
pub(super) fn abort_error() -> f64 {
    crate::event_target::abort::js_abort_error_value()
}

/// The `AbortError` of an aborted `signal`: its reason is the cause.
pub(super) fn abort_error_of(signal: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let signal = scope.root_nanbox_f64(signal);
    let error = scope.root_nanbox_f64(abort_error());
    if let Some(signal) =
        crate::event_target_hook_slots::abort_signal_ptr_from_value(signal.get_nanbox_f64())
    {
        let cause = crate::event_target_hook_slots::js_abort_signal_reason(signal);
        let error = raw_ptr_from_value(error.get_nanbox_f64()) as *mut crate::error::ErrorHeader;
        // SAFETY: `error` is the live Error made above; the store allocates nothing.
        unsafe { crate::error::error_set_cause(error, cause) };
    }
    error.get_nanbox_f64()
}

/// A rejected Promise carrying `reason`, NaN-boxed.
#[inline]
pub(super) fn rejected_promise(reason: f64) -> f64 {
    box_pointer(crate::promise::js_promise_rejected(reason) as *const u8)
}

pub(super) fn reduce_missing_initial_error() -> f64 {
    let message = b"Reduce of an empty stream requires an initial value";
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "ERR_MISSING_ARGS");
    let err = crate::error::js_typeerror_new(msg);
    box_pointer(err as *const u8)
}

#[inline]
pub(super) fn hidden_signal_key() -> Slot {
    READABLE_SIGNAL_KEY
}

/// The `AbortSignal` carried in `opts.signal`, if any.
pub(super) fn options_signal(opts: f64) -> Option<f64> {
    get_hidden_value(opts, crate::runtime_state_key!(b"signal"))
}

/// The `AbortSignal` a lazy helper propagated onto this stream.
pub(super) fn readable_stored_signal(this: f64) -> Option<f64> {
    get_hidden_value(this, hidden_signal_key())
}

/// The signal governing an operation on `this` with call `opts` — the
/// call's own `{ signal }` wins, otherwise one inherited from an
/// upstream lazy helper.
pub(super) fn effective_signal(this: f64, opts: f64) -> Option<f64> {
    options_signal(opts).or_else(|| readable_stored_signal(this))
}

/// True when `signal` is an `AbortSignal` whose `aborted` flag is set.
pub(super) fn signal_is_aborted(signal: f64) -> bool {
    match get_hidden_value(signal, crate::runtime_state_key!(b"aborted")) {
        Some(v) => crate::value::js_is_truthy(v) != 0,
        None => false,
    }
}

/// Recover a NaN-boxed Promise pointer from a closure capture slot.
#[inline]
pub(super) fn promise_from_capture(
    closure: *const ClosureHeader,
    idx: u32,
) -> *mut crate::promise::Promise {
    let bits = js_closure_get_capture_ptr(closure, idx) as u64;
    crate::value::js_nanbox_get_pointer(f64::from_bits(bits)) as *mut crate::promise::Promise
}

pub(super) extern "C" fn ns_stream_abort_listener(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // Building the error allocates.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let error = abort_error_of(js_closure_get_capture_f64(closure, 1));
    destroy_stream(stream.get_nanbox_f64(), error);
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn drain_iter_helper_microtasks() {
    for _ in 0..10_000 {
        if crate::promise::js_promise_run_microtasks() == 0 {
            break;
        }
    }
}

/// Run `_read` and the microtasks it queued. Both run user code, so callers
/// hold `stream` in a handle across this and reread it.
pub(super) fn prepare_readable_for_iteration(stream: f64) {
    invoke_read_once(stream);
    drain_iter_helper_microtasks();
}

pub(super) extern "C" fn ns_iter_to_array(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    opts: f64,
) -> f64 {
    let this = this_value(closure, this);
    // An already-errored stream rejects immediately (matches the error-first
    // check `settle_consuming` used).
    if let Some(err) = readable_hidden_error(this) {
        return rejected_promise(err);
    }
    // An already-aborted signal rejects before consuming anything.
    if let Some(sig) = effective_signal(this, opts) {
        if signal_is_aborted(sig) {
            return rejected_promise(abort_error());
        }
    }
    // Consume the stream TRULY ASYNCHRONOUSLY through its `[Symbol.asyncIterator]`
    // (the same pending-promise iterator `for await` uses): `js_array_from_async`
    // drives `.next()` via a then-chain that accumulates each chunk and resolves
    // when the stream ends. This replaces the previous snapshot + block-drain
    // path, which spun the event loop synchronously — re-entering unrelated
    // macrotasks (the React #327 hazard) and returning an empty array for a
    // live (socket/`setImmediate`-fed) source whose data had not buffered yet.
    // Starting the consumer creates promises (init hooks) and runs the
    // iterator's first steps: hold `this` and `opts` across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let opts = scope.root_nanbox_f64(opts);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let result = crate::promise::js_array_from_async(this.get_nanbox_f64(), undefined, undefined);
    let result = scope.root_nanbox_f64(result);
    // Abort after consumption starts: a signal that fires later rejects the
    // result and cancels the stream (terminating the internal `from_async`
    // iterator), instead of leaving the promise pending forever.
    register_to_array_abort(
        this.get_nanbox_f64(),
        opts.get_nanbox_f64(),
        result.get_nanbox_f64(),
    );
    result.get_nanbox_f64()
}

/// Wire a late-abort listener for `toArray`: on abort, reject `result` and
/// destroy the stream so the internal `js_array_from_async` consumer stops.
fn register_to_array_abort(stream: f64, opts: f64, result: f64) {
    let Some(sig) = effective_signal(stream, opts) else {
        return;
    };
    if object_ptr_from_value(sig).is_none() {
        return;
    }
    // The listener allocation can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let result = scope.root_nanbox_f64(result);
    let sig = scope.root_nanbox_f64(sig);
    let abort_cl = js_closure_alloc(crate::fn_info!(ns_to_array_abort, 0; with_declared(0)), 2);
    js_closure_set_capture_ptr(abort_cl, 0, result.get_nanbox_f64().to_bits() as i64);
    js_closure_set_capture_f64(abort_cl, 1, stream.get_nanbox_f64());
    let abort_cl = scope.root_nanbox_f64(box_pointer(abort_cl as *const u8));
    let Some(sig_obj) = object_ptr_from_value(sig.get_nanbox_f64()) else {
        return;
    };
    crate::event_target_hook_slots::js_abort_signal_add_listener(
        sig_obj,
        literal_string_value(b"abort"),
        abort_cl.get_nanbox_f64(),
    );
}

/// Abort-listener body for `toArray`: cancel the live stream (terminating the
/// internal `from_async` iterator that drives it) and reject the result with an
/// AbortError. A no-op if the result already settled.
pub(super) extern "C" fn ns_to_array_abort(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // Destroying the stream runs its listeners, which can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_nanbox_f64(box_pointer(closure as *const u8));
    let state = || raw_ptr_from_value(closure.get_nanbox_f64()) as *const ClosureHeader;
    let err = abort_error();
    destroy_stream(js_closure_get_capture_f64(state(), 1), err);
    let err = abort_error();
    let result = promise_from_capture(state(), 0);
    if !result.is_null() {
        crate::promise::js_promise_reject(result, err);
    }
    f64::from_bits(TAG_UNDEFINED)
}

// ─────────────────────────────────────────────────────────────────
// Truly-async consuming helpers (forEach / reduce / find / some /
// every). Like `toArray`, these drive the stream's
// `[Symbol.asyncIterator]().next()` via a then-chain — suspending on a
// pending promise and awaiting each (possibly-async) callback through
// `.then`. Draining the event loop instead would run unrelated macrotasks
// (the React #327 re-entrancy hazard) and miss the data that a live source
// has not buffered yet. A synchronous source (`Readable.from([...])`) still works:
// its iterator yields the buffered chunks through resolved promises.
// ─────────────────────────────────────────────────────────────────

const CONSUME_OP_FOR_EACH: f64 = 0.0;
const CONSUME_OP_REDUCE: f64 = 1.0;
const CONSUME_OP_FIND: f64 = 2.0;
const CONSUME_OP_SOME: f64 = 3.0;
const CONSUME_OP_EVERY: f64 = 4.0;

// Capture-slot layout for the `consume_on_next` state closure.
const SC_RESULT: u32 = 0; // result promise (ptr)
const SC_ITER: u32 = 1; // async iterator (f64)
const SC_CB: u32 = 2; // user callback (f64)
const SC_OP: u32 = 3; // operation code (f64)
const SC_ACC: u32 = 4; // accumulator / found / boolean result (f64)
const SC_REJECT: u32 = 5; // reject closure (ptr)
const SC_ON_CB: u32 = 6; // on-callback-result closure (ptr)
const SC_CUR: u32 = 7; // current element (f64) — find returns it
const SC_HAS_ACC: u32 = 8; // reduce: an accumulator exists yet (f64 bool)

#[inline]
fn bool_bits(b: bool) -> f64 {
    f64::from_bits(if b { TAG_TRUE } else { TAG_FALSE })
}

#[inline]
fn consume_op_default(op: f64) -> f64 {
    if op == CONSUME_OP_SOME {
        f64::from_bits(TAG_FALSE)
    } else if op == CONSUME_OP_EVERY {
        f64::from_bits(TAG_TRUE)
    } else {
        f64::from_bits(TAG_UNDEFINED) // forEach / find / reduce
    }
}

/// Read `{ value, done }` off an iterator-result object. A non-object
/// (malformed / undefined) result is treated as `done`.
pub(super) fn consume_read_iter_result(iter_result: f64) -> (bool, f64) {
    let Some(obj) = object_ptr_from_value(iter_result) else {
        return (true, f64::from_bits(TAG_UNDEFINED));
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_raw_mut_ptr(obj);
    let done =
        receiver.with_mut_ptr(|obj| unsafe { crate::runtime_state_key!(b"done").read_object(obj) });
    let done = scope.root_nanbox_f64(done);
    let value = receiver
        .with_mut_ptr(|obj| unsafe { crate::runtime_state_key!(b"value").read_object(obj) });
    (
        crate::value::js_is_truthy(done.get_nanbox_f64()) != 0,
        value,
    )
}

/// Pull the next element: `iterator.next()` → `.then(on_next, reject)`.
/// Always routed through a promise so each step runs on a microtask (no
/// synchronous recursion, no block-drain).
fn consume_drive_next(iter: f64, on_next: *const ClosureHeader, reject: *const ClosureHeader) {
    // `next()` is user code and wrapping its result creates a promise; both
    // can collect, so the two reactions are held in handles.
    let scope = crate::gc::RuntimeHandleScope::new();
    let on_next = scope.root_nanbox_f64(box_pointer(on_next as *const u8));
    let reject = scope.root_nanbox_f64(box_pointer(reject as *const u8));
    let next_result =
        unsafe { crate::runtime_state_key!(b"next").call_value(iter, std::ptr::null(), 0) };
    let promise = if crate::promise::js_value_is_promise(next_result) != 0 {
        crate::value::js_nanbox_get_pointer(next_result) as *mut crate::promise::Promise
    } else {
        crate::promise::js_promise_resolved(next_result)
    };
    crate::promise::js_promise_then(
        promise,
        raw_ptr_from_value(on_next.get_nanbox_f64()) as *const ClosureHeader,
        raw_ptr_from_value(reject.get_nanbox_f64()) as *const ClosureHeader,
    );
}

/// Close the async iterator driving a consuming helper, releasing the
/// persistent stream `data`/`end`/`error` listeners and any buffered queue. A
/// no-op once the iterator is done. Every early settle path
/// (`consume_resolve` / `consume_reject_state`) routes through this so a
/// short-circuit, callback throw, rejection, or abort never leaks a live
/// stream's listeners after the helper promise settles.
fn consume_close_iter(state: *const ClosureHeader) {
    if state.is_null() {
        return;
    }
    let iter = js_closure_get_capture_f64(state, SC_ITER);
    if object_ptr_from_value(iter).is_none() {
        return;
    }
    let _ = unsafe { crate::runtime_state_key!(b"return").call_value(iter, std::ptr::null(), 0) };
}

/// Close the iterator, then settle the helper's result with `value`.
/// Closing runs the iterator's `return()` (user code), so `state` and `value`
/// are held in handles across it.
fn consume_settle(state: *const ClosureHeader, value: f64, fulfil: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(box_pointer(state as *const u8));
    let value = scope.root_nanbox_f64(value);
    consume_close_iter(raw_ptr_from_value(state.get_nanbox_f64()) as *const ClosureHeader);
    let state = raw_ptr_from_value(state.get_nanbox_f64()) as *const ClosureHeader;
    let result =
        crate::closure::closure_capture_ref(state, SC_RESULT) as *mut crate::promise::Promise;
    if result.is_null() {
        return;
    }
    if fulfil {
        crate::promise::js_promise_resolve(result, value.get_nanbox_f64());
    } else {
        crate::promise::js_promise_reject(result, value.get_nanbox_f64());
    }
}

fn consume_resolve(state: *const ClosureHeader, value: f64) {
    consume_settle(state, value, true);
}

fn consume_reject_state(state: *const ClosureHeader, reason: f64) {
    consume_settle(state, reason, false);
}

fn consume_finalize(state: *const ClosureHeader) {
    let op = js_closure_get_capture_f64(state, SC_OP);
    if op == CONSUME_OP_REDUCE
        && crate::value::js_is_truthy(js_closure_get_capture_f64(state, SC_HAS_ACC)) == 0
    {
        // reduce over an empty stream with no initial value rejects. Building
        // the error allocates.
        let scope = crate::gc::RuntimeHandleScope::new();
        let state = scope.root_nanbox_f64(box_pointer(state as *const u8));
        let err = reduce_missing_initial_error();
        consume_reject_state(
            raw_ptr_from_value(state.get_nanbox_f64()) as *const ClosureHeader,
            err,
        );
        return;
    }
    consume_resolve(state, js_closure_get_capture_f64(state, SC_ACC));
}

/// `.then` fulfilment for `iterator.next()`: read the iter-result, then
/// either finalize (done) or invoke the user callback and await its result.
extern "C" fn consume_on_next(
    state: *const ClosureHeader,
    _this: crate::closure::JsThis,
    iter_result: f64,
) -> f64 {
    if state.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // The user callback below can collect; `state` is reread after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let state_h = scope.root_nanbox_f64(box_pointer(state as *const u8));
    let (done, value) = consume_read_iter_result(iter_result);
    if done {
        consume_finalize(state);
        return f64::from_bits(TAG_UNDEFINED);
    }
    js_closure_set_capture_f64(state as *mut ClosureHeader, SC_CUR, value);

    let iter = js_closure_get_capture_f64(state, SC_ITER);
    let reject = crate::closure::closure_capture_ref(state, SC_REJECT) as *const ClosureHeader;
    let cb = callback_closure(js_closure_get_capture_f64(state, SC_CB));
    if cb.is_null() {
        // No callback: still consume to the end (matches the old skip-loop,
        // which yielded the op default / accumulated nothing).
        consume_drive_next(iter, state, reject);
        return f64::from_bits(TAG_UNDEFINED);
    }

    let op = js_closure_get_capture_f64(state, SC_OP);
    let cb_result = if op == CONSUME_OP_REDUCE {
        if crate::value::js_is_truthy(js_closure_get_capture_f64(state, SC_HAS_ACC)) == 0 {
            // First element seeds the accumulator (no callback call).
            js_closure_set_capture_f64(state as *mut ClosureHeader, SC_ACC, value);
            js_closure_set_capture_f64(state as *mut ClosureHeader, SC_HAS_ACC, bool_bits(true));
            consume_drive_next(iter, state, reject);
            return f64::from_bits(TAG_UNDEFINED);
        }
        let acc = js_closure_get_capture_f64(state, SC_ACC);
        catch_pipeline_throw(|| {
            crate::closure::js_closure_call2(cb, crate::closure::plain_call_receiver(), acc, value)
        })
    } else {
        catch_pipeline_throw(|| {
            crate::closure::js_closure_call1(cb, crate::closure::plain_call_receiver(), value)
        })
    };

    let state = raw_ptr_from_value(state_h.get_nanbox_f64()) as *const ClosureHeader;
    match cb_result {
        Ok(result) => {
            // Await the (possibly-promise) callback result, then continue.
            // Wrapping the result creates a promise, which can collect.
            let p = crate::promise::js_promise_resolved(result);
            let state = raw_ptr_from_value(state_h.get_nanbox_f64()) as *const ClosureHeader;
            let on_cb =
                crate::closure::closure_capture_ref(state, SC_ON_CB) as *const ClosureHeader;
            let reject =
                crate::closure::closure_capture_ref(state, SC_REJECT) as *const ClosureHeader;
            crate::promise::js_promise_then(p, on_cb, reject);
        }
        Err(err) => {
            // Callback threw: close the iterator before rejecting so the live
            // stream's listeners are released.
            consume_reject_state(state, err);
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `.then` fulfilment for the awaited callback result: update the
/// accumulator / short-circuit, then pull the next element.
extern "C" fn consume_on_cb(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    cb_result: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let state = crate::closure::closure_capture_ref(closure, 0) as *const ClosureHeader;
    if state.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let op = js_closure_get_capture_f64(state, SC_OP);
    let truthy = crate::value::js_is_truthy(cb_result) != 0;
    let short_circuit = if op == CONSUME_OP_REDUCE {
        js_closure_set_capture_f64(state as *mut ClosureHeader, SC_ACC, cb_result);
        None
    } else if op == CONSUME_OP_FIND {
        truthy.then(|| js_closure_get_capture_f64(state, SC_CUR))
    } else if op == CONSUME_OP_SOME {
        truthy.then(|| f64::from_bits(TAG_TRUE))
    } else if op == CONSUME_OP_EVERY {
        (!truthy).then(|| f64::from_bits(TAG_FALSE))
    } else {
        None // forEach ignores the result
    };

    if let Some(value) = short_circuit {
        consume_resolve(state, value);
        return f64::from_bits(TAG_UNDEFINED);
    }

    let iter = js_closure_get_capture_f64(state, SC_ITER);
    let reject = crate::closure::closure_capture_ref(state, SC_REJECT) as *const ClosureHeader;
    consume_drive_next(iter, state, reject);
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn consume_reject(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // Capture slot 0 is the consume state (not the bare result promise) so the
    // iterator is closed before the rejection settles.
    let state = crate::closure::closure_capture_ref(closure, 0) as *const ClosureHeader;
    if state.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    consume_reject_state(state, reason);
    f64::from_bits(TAG_UNDEFINED)
}

/// Drive a consuming helper truly-asynchronously over the stream's async
/// iterator. `initial`/`has_initial` apply to `reduce`.
fn consume_stream(stream: f64, callback: f64, op: f64, initial: f64, opts: f64) -> f64 {
    // Already-errored stream / already-aborted signal reject up front.
    if let Some(err) = readable_hidden_error(stream) {
        return rejected_promise(err);
    }
    if let Some(sig) = effective_signal(stream, opts) {
        if signal_is_aborted(sig) {
            return rejected_promise(abort_error());
        }
    }

    let has_initial = op == CONSUME_OP_REDUCE && initial.to_bits() != TAG_UNDEFINED;
    let acc = if op == CONSUME_OP_REDUCE {
        initial
    } else {
        consume_op_default(op)
    };

    let Some(iter) = crate::array::call_symbol_async_iterator(stream) else {
        // Not async-iterable (shouldn't happen for a readable): empty result.
        if op == CONSUME_OP_REDUCE && !has_initial {
            return rejected_promise(reduce_missing_initial_error());
        }
        return resolved_promise(acc);
    };

    // Creating the result promise runs `promiseHooks` init hooks, and each
    // closure allocation can collect: hold every value in a handle.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let callback = scope.root_nanbox_f64(callback);
    let acc = scope.root_nanbox_f64(acc);
    let opts = scope.root_nanbox_f64(opts);
    let iter = scope.root_nanbox_f64(iter);
    let result = crate::promise::js_promise_new();
    let result = scope.root_nanbox_f64(box_pointer(result as *const u8));
    let closure = |info, captures| {
        scope.root_nanbox_f64(box_pointer(js_closure_alloc(info, captures) as *const u8))
    };
    let state = closure(crate::fn_info!(consume_on_next, 1; with_declared(1)), 9);
    let on_cb = closure(crate::fn_info!(consume_on_cb, 1; with_declared(1)), 1);
    let reject = closure(crate::fn_info!(consume_reject, 1; with_declared(1)), 1);
    let ptr = |h: &crate::gc::RuntimeHandle<'_>| raw_ptr_from_value(h.get_nanbox_f64());

    crate::closure::closure_set_capture_ref(
        ptr(&reject) as *mut ClosureHeader,
        0,
        ptr(&state) as i64,
    );
    crate::closure::closure_set_capture_ref(
        ptr(&on_cb) as *mut ClosureHeader,
        0,
        ptr(&state) as i64,
    );

    let st = ptr(&state) as *mut ClosureHeader;
    crate::closure::closure_set_capture_ref(st, SC_RESULT, ptr(&result) as i64);
    js_closure_set_capture_f64(st, SC_ITER, iter.get_nanbox_f64());
    js_closure_set_capture_f64(st, SC_CB, callback.get_nanbox_f64());
    js_closure_set_capture_f64(st, SC_OP, op);
    js_closure_set_capture_f64(st, SC_ACC, acc.get_nanbox_f64());
    crate::closure::closure_set_capture_ref(st, SC_REJECT, ptr(&reject) as i64);
    crate::closure::closure_set_capture_ref(st, SC_ON_CB, ptr(&on_cb) as i64);
    js_closure_set_capture_f64(st, SC_CUR, f64::from_bits(TAG_UNDEFINED));
    js_closure_set_capture_f64(st, SC_HAS_ACC, bool_bits(has_initial));

    // Abort after consumption starts: a per-call (or inherited) signal that
    // fires mid-stream rejects the result and closes the iterator, instead of
    // leaving the promise pending forever. An already-aborted signal was
    // rejected up front (above), so the listener only handles later aborts.
    register_consume_abort(
        stream.get_nanbox_f64(),
        opts.get_nanbox_f64(),
        ptr(&state) as *const ClosureHeader,
    );

    consume_drive_next(
        iter.get_nanbox_f64(),
        ptr(&state) as *const ClosureHeader,
        ptr(&reject) as *const ClosureHeader,
    );
    result.get_nanbox_f64()
}

/// Register an abort listener for a consuming helper: when the governing signal
/// fires, close the iterator (releasing the stream listeners) and reject the
/// result with an AbortError. No-op when there is no signal.
fn register_consume_abort(stream: f64, opts: f64, state: *const ClosureHeader) {
    let Some(sig) = effective_signal(stream, opts) else {
        return;
    };
    if object_ptr_from_value(sig).is_none() {
        return;
    }
    // The listener allocation can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(box_pointer(state as *const u8));
    let sig = scope.root_nanbox_f64(sig);
    let abort_cl = js_closure_alloc(crate::fn_info!(ns_consume_abort, 0; with_declared(0)), 1);
    crate::closure::closure_set_capture_ref(
        abort_cl,
        0,
        raw_ptr_from_value(state.get_nanbox_f64()) as i64,
    );
    let abort_cl = scope.root_nanbox_f64(box_pointer(abort_cl as *const u8));
    let Some(sig_obj) = object_ptr_from_value(sig.get_nanbox_f64()) else {
        return;
    };
    crate::event_target_hook_slots::js_abort_signal_add_listener(
        sig_obj,
        literal_string_value(b"abort"),
        abort_cl.get_nanbox_f64(),
    );
}

/// Abort-listener body for a consuming helper (`forEach`/`reduce`/`find`/
/// `some`/`every`): close the iterator and reject the result with an
/// AbortError. A no-op if the result already settled.
pub(super) extern "C" fn ns_consume_abort(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let state = crate::closure::closure_capture_ref(closure, 0) as *const ClosureHeader;
    if state.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // Building the error allocates.
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(box_pointer(state as *const u8));
    let err = abort_error();
    consume_reject_state(
        raw_ptr_from_value(state.get_nanbox_f64()) as *const ClosureHeader,
        err,
    );
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) extern "C" fn ns_iter_reduce(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    reducer: f64,
    initial: f64,
    opts: f64,
) -> f64 {
    consume_stream(
        this_value(closure, this),
        reducer,
        CONSUME_OP_REDUCE,
        initial,
        opts,
    )
}

pub(super) extern "C" fn ns_iter_for_each(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    action: f64,
    opts: f64,
) -> f64 {
    consume_stream(
        this_value(closure, this),
        action,
        CONSUME_OP_FOR_EACH,
        f64::from_bits(TAG_UNDEFINED),
        opts,
    )
}

pub(super) extern "C" fn ns_iter_find(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    predicate: f64,
    opts: f64,
) -> f64 {
    consume_stream(
        this_value(closure, this),
        predicate,
        CONSUME_OP_FIND,
        f64::from_bits(TAG_UNDEFINED),
        opts,
    )
}

pub(super) extern "C" fn ns_iter_some(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    predicate: f64,
    opts: f64,
) -> f64 {
    consume_stream(
        this_value(closure, this),
        predicate,
        CONSUME_OP_SOME,
        f64::from_bits(TAG_UNDEFINED),
        opts,
    )
}

pub(super) extern "C" fn ns_iter_every(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    predicate: f64,
    opts: f64,
) -> f64 {
    consume_stream(
        this_value(closure, this),
        predicate,
        CONSUME_OP_EVERY,
        f64::from_bits(TAG_UNDEFINED),
        opts,
    )
}
