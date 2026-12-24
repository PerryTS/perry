//! node:stream — async-consume + iterator-helper machinery (map/filter/reduce/compose/...) (split out of node_stream.rs for the 2000-line
//! file-size gate, #1987). Shares the parent module's constants, hidden-key
//! accessors and state primitives via `use super::*`.
use super::*;
use crate::closure::{
    js_closure_alloc, js_closure_get_capture_f64, js_closure_get_capture_ptr,
    js_closure_set_capture_f64, js_closure_set_capture_ptr, ClosureHeader,
};
use crate::object::js_object_set_field_by_name;
use crate::value::JSValue;

pub(super) extern "C" fn ns_undefined0(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

// ─────────────────────────────────────────────────────────────────
// #1558: Readable async iterator helpers (Node 17+).
//
// `map` / `filter` / `flatMap` / `take` / `drop` are lazy in Node —
// they return a new Readable — while `toArray` / `reduce` / `forEach`
// / `find` / `some` / `every` consume the stream and return a
// Promise. Perry's stub Readable already retains its source chunks in
// the hidden `__perryReadableChunks` array (see `Readable.from`), so
// these operate on that snapshot eagerly: the transforming helpers
// build a fresh chunk array wrapped in a new Readable (so chains like
// `r.map(f).filter(g).toArray()` keep working), and the consuming
// helpers compute the value and hand back an already-resolved Promise
// so `await` unwraps the expected result. A Readable with no retained
// chunks (a bare `new Readable()`) is treated as an empty source.
// ─────────────────────────────────────────────────────────────────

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

/// The readable's retained chunk list as an `ArrayHeader*`, or null
/// when it has no array-backed chunk storage.
#[inline]
pub(super) fn readable_chunks_array(this: f64) -> *const crate::array::ArrayHeader {
    match readable_hidden_chunks(this) {
        Some(chunks) if is_array_like_value(chunks) => {
            raw_ptr_from_value(chunks) as *const crate::array::ArrayHeader
        }
        _ => std::ptr::null(),
    }
}

/// Wrap `value` in an already-fulfilled Promise, NaN-boxed.
#[inline]
pub(super) fn resolved_promise(value: f64) -> f64 {
    let promise = crate::promise::js_promise_resolved(value);
    box_pointer(promise as *const u8)
}

/// Build a fresh Readable whose retained chunks are `chunks`.
#[inline]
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

/// Carry a lazy helper's source error and governing signal onto its
/// freshly-built result stream so a downstream consuming helper can
/// observe an abort or error that happens later in the chain.
pub(super) fn propagate_stream_state(this: f64, opts: f64, result: f64) {
    // Storing a hidden field can allocate.
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let opts = scope.root_nanbox_f64(opts);
    let result = scope.root_nanbox_f64(result);
    if let Some(err) = readable_hidden_error(this.get_nanbox_f64()) {
        set_hidden_value(result.get_nanbox_f64(), hidden_error_key(), err);
    }
    if let Some(sig) = effective_signal(this.get_nanbox_f64(), opts.get_nanbox_f64()) {
        set_hidden_value(result.get_nanbox_f64(), hidden_signal_key(), sig);
    }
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

/// Resolve a callback result that may be a Promise (an async mapper /
/// predicate) by driving Perry's await pump until it settles, then
/// reading the fulfilled value or preserving the rejection reason.
pub(super) fn settle_result(value: f64) -> Result<f64, f64> {
    if crate::promise::js_value_is_promise(value) == 0 {
        return Ok(value);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    for _ in 0..10_000 {
        let current = value_handle.get_nanbox_f64();
        if crate::promise::js_value_is_promise(current) == 0 {
            return Ok(current);
        }
        let p = crate::value::js_nanbox_get_pointer(current) as *mut crate::promise::Promise;
        if p.is_null() {
            return Ok(current);
        }
        unsafe {
            match (*p).state {
                crate::promise::PromiseState::Fulfilled => return Ok((*p).value),
                crate::promise::PromiseState::Rejected => {
                    // We consumed the rejection by reading `reason` directly
                    // (no `.then`/`.catch` was attached), so clear it from the
                    // unhandled-rejection set — Node treats a helper-observed
                    // callback rejection as handled (#1545).
                    crate::promise::mark_rejection_handled(p);
                    return Err((*p).reason);
                }
                crate::promise::PromiseState::Pending => {}
            }
        }

        crate::event_pump::perry_poll();
        let _ = crate::timer::js_timer_tick();
        let _ = crate::timer::js_callback_timer_tick();
        let _ = crate::timer::js_interval_timer_tick();
        if crate::event_pump::perry_has_work() == 0 {
            break;
        }
        crate::event_pump::js_wait_for_event();
    }

    let current = value_handle.get_nanbox_f64();
    let p = crate::value::js_nanbox_get_pointer(current) as *mut crate::promise::Promise;
    if p.is_null() {
        return Ok(current);
    }
    unsafe {
        match (*p).state {
            crate::promise::PromiseState::Fulfilled => Ok((*p).value),
            crate::promise::PromiseState::Rejected => {
                crate::promise::mark_rejection_handled(p);
                Err((*p).reason)
            }
            crate::promise::PromiseState::Pending => Ok(current),
        }
    }
}

/// Invoke a single-argument stream callback and settle an async result.
#[inline]
pub(super) fn call_settled_result(cb: *const ClosureHeader, arg: f64) -> Result<f64, f64> {
    settle_result(crate::closure::js_closure_call1(
        cb,
        crate::closure::plain_call_receiver(),
        arg,
    ))
}

/// Coerce a `take(n)` / `drop(n)` count argument to a clamped element
/// count (negative / NaN → 0, matching Node's normalization).
#[inline]
pub(super) fn count_arg(value: f64) -> u32 {
    let n = JSValue::from_bits(value.to_bits()).to_number();
    if n.is_nan() || n <= 0.0 {
        0
    } else if n >= u32::MAX as f64 {
        u32::MAX
    } else {
        n as u32
    }
}

/// Append every element of the array `arr` to the rooted array `out`. Each
/// push can grow `out`, so `arr` is held in a handle too.
fn extend_with_array(out: &crate::gc::RuntimeHandle<'_>, arr: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_nanbox_f64(arr);
    for i in 0..rooted_array_len(&arr) {
        rooted_array_push(out, rooted_array_at(&arr, i));
    }
}

/// The eager core of `map`/`filter`/`flatMap`/`take`/`drop`: run `_read`,
/// hand `visit` each retained chunk with its index, the chunk count and the
/// rooted output array, then wrap the output in a new Readable that carries
/// `this`'s error and signal. `visit` returns whether to continue, or the
/// error that stops the walk (stored on the result). `_read`, the user
/// callbacks `visit` runs and every push can collect, so `this`, the chunk
/// list and the output are held in handles and read after each of them.
fn eager_chunk_helper(
    this: f64,
    opts: f64,
    stop_on_error: bool,
    mut visit: impl FnMut(u32, u32, f64, &crate::gc::RuntimeHandle<'_>) -> Result<bool, f64>,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let opts = scope.root_nanbox_f64(opts);
    prepare_readable_for_iteration(this.get_nanbox_f64());
    let out = rooted_empty_array(&scope);
    let mut callback_error = None;
    let arr = readable_chunks_array(this.get_nanbox_f64());
    if !arr.is_null() && !(stop_on_error && readable_hidden_error(this.get_nanbox_f64()).is_some())
    {
        let chunks = scope.root_nanbox_f64(box_pointer(arr as *const u8));
        let len = rooted_array_len(&chunks);
        for i in 0..len {
            match visit(i, len, rooted_array_at(&chunks, i), &out) {
                Ok(true) => {}
                Ok(false) => break,
                Err(err) => {
                    callback_error = Some(scope.root_nanbox_f64(err));
                    break;
                }
            }
        }
    }
    let result = scope.root_nanbox_f64(js_node_stream_readable_from(out.get_nanbox_f64()));
    propagate_stream_state(
        this.get_nanbox_f64(),
        opts.get_nanbox_f64(),
        result.get_nanbox_f64(),
    );
    if let Some(err) = callback_error {
        set_hidden_value(
            result.get_nanbox_f64(),
            hidden_error_key(),
            err.get_nanbox_f64(),
        );
    }
    result.get_nanbox_f64()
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
    let stream = js_closure_get_capture_f64(state(), 1);
    let err = abort_error();
    destroy_stream(stream, err);
    let err = abort_error();
    let result = promise_from_capture(state(), 0);
    if !result.is_null() {
        crate::promise::js_promise_reject(result, err);
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) extern "C" fn ns_iter_map(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    mapper: f64,
    opts: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let mapper = scope.root_nanbox_f64(mapper);
    let run = !callback_closure(mapper.get_nanbox_f64()).is_null();
    eager_chunk_helper(this_value(closure, this), opts, true, |_, _, el, out| {
        if !run {
            return Ok(false);
        }
        let mapped = call_settled_result(callback_closure(mapper.get_nanbox_f64()), el)?;
        rooted_array_push(out, mapped);
        Ok(true)
    })
}

pub(super) extern "C" fn ns_iter_filter(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    predicate: f64,
    opts: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let predicate = scope.root_nanbox_f64(predicate);
    let run = !callback_closure(predicate.get_nanbox_f64()).is_null();
    eager_chunk_helper(this_value(closure, this), opts, true, |_, _, el, out| {
        if !run {
            return Ok(false);
        }
        // The element is pushed after the predicate runs.
        let step = crate::gc::RuntimeHandleScope::new();
        let el = step.root_nanbox_f64(el);
        let keep = call_settled_result(
            callback_closure(predicate.get_nanbox_f64()),
            el.get_nanbox_f64(),
        )?;
        if crate::value::js_is_truthy(keep) != 0 {
            rooted_array_push(out, el.get_nanbox_f64());
        }
        Ok(true)
    })
}

// ─────────────────────────────────────────────────────────────────
// Truly-async consuming helpers (forEach / reduce / find / some /
// every). Like `toArray`, these drive the stream's
// `[Symbol.asyncIterator]().next()` via a then-chain — suspending on a
// pending promise and awaiting each (possibly-async) callback through
// `.then`, instead of block-draining the event loop with
// `settle_result`/`prepare_readable_for_iteration`. Block-draining ran
// unrelated macrotasks (timers/setImmediate — the React #327 re-entrancy
// hazard) and returned wrong results for live sources whose data hadn't
// buffered yet. A synchronous source (`Readable.from([...])`) still works:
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
fn consume_read_iter_result(iter_result: f64) -> (bool, f64) {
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

pub(super) extern "C" fn ns_iter_flat_map(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    mapper: f64,
    opts: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let mapper = scope.root_nanbox_f64(mapper);
    let run = !callback_closure(mapper.get_nanbox_f64()).is_null();
    eager_chunk_helper(this_value(closure, this), opts, true, |_, _, el, out| {
        if !run {
            return Ok(false);
        }
        let step = crate::gc::RuntimeHandleScope::new();
        let mapped = call_settled_result(callback_closure(mapper.get_nanbox_f64()), el)?;
        let mapped = step.root_nanbox_f64(mapped);
        // flatMap flattens one level: an array result is spread, a
        // Readable result contributes its retained chunks, an
        // async-iterable (e.g. an `async function*` mapper return —
        // issue #1572) is driven through its `[Symbol.asyncIterator]()`
        // and its yields flattened in order, anything else is
        // appended as a single chunk.
        if is_array_like_value(mapped.get_nanbox_f64()) {
            extend_with_array(out, mapped.get_nanbox_f64());
        } else if let Some(inner) = readable_hidden_chunks(mapped.get_nanbox_f64()) {
            if is_array_like_value(inner) {
                extend_with_array(out, inner);
            } else {
                rooted_array_push(out, mapped.get_nanbox_f64());
            }
        } else if let Some(flat) = flatten_async_iterable_value(mapped.get_nanbox_f64()) {
            extend_with_array(out, box_pointer(flat as *const u8));
        } else {
            rooted_array_push(out, mapped.get_nanbox_f64());
        }
        Ok(true)
    })
}

/// Issue #1572 — drive an async-iterable value (an `async function*` mapper
/// return, or any object exposing `[Symbol.asyncIterator]` /
/// `[Symbol.iterator]` / a bare `.next()` method) through its iterator
/// protocol and collect the yielded values into a flat array.
///
/// The order of probes matches what `Array.fromAsync` / `for await of`
/// already does in `array/iterator.rs`:
///   1. `[Symbol.asyncIterator]()` — the async-generator path. Each
///      `.next()` returns a `Promise<{value, done}>`; the per-step
///      promise is settled synchronously by pumping microtasks.
///   2. The value is itself an iterator (bare `.next()` method) —
///      sync-drive it. Covers caller-provided iterator objects.
///   3. Sync iterables — `[Symbol.iterator]()`. Caught earlier by
///      `is_array_like_value`/`readable_hidden_chunks` for the array
///      and Readable cases; remaining sync iterables (Map/Set/Buffer
///      iterators, custom `[Symbol.iterator]` objects) land here.
///
/// `None` signals "not iterable" so the caller can fall back to the
/// "append as a single chunk" path.
pub(super) fn flatten_async_iterable_with_source(
    value: f64,
) -> Option<(*mut crate::array::ArrayHeader, Option<f64>)> {
    use crate::array::{
        async_iterator_to_array_for_flat_map, call_symbol_async_iterator, has_iterator_next,
    };
    use crate::symbol::js_get_iterator;
    if let Some(async_iter) = call_symbol_async_iterator(value) {
        return Some((
            async_iterator_to_array_for_flat_map(async_iter),
            Some(async_iter),
        ));
    }
    if has_iterator_next(value) {
        // Async generator step values may be already-settled promises that
        // `async_iterator_to_array_for_flat_map` unwraps; drive the same
        // helper for a bare-iterator receiver too — `js_async_iterator_to_array`
        // is a strict superset of `js_iterator_to_array` (it transparently
        // returns non-promise step results unchanged).
        return Some((async_iterator_to_array_for_flat_map(value), Some(value)));
    }
    let sync_iter = js_get_iterator(value);
    if sync_iter.to_bits() != value.to_bits() {
        return Some((
            async_iterator_to_array_for_flat_map(sync_iter),
            Some(sync_iter),
        ));
    }
    None
}

pub(super) fn flatten_async_iterable_value(value: f64) -> Option<*mut crate::array::ArrayHeader> {
    flatten_async_iterable_with_source(value).map(|(chunks, _)| chunks)
}

const TAKE_SOURCE_STREAM_KEY: &[u8] = b"__perryTakeSourceStream";
const TAKE_RESULT_STREAM_KEY: &[u8] = b"__perryTakeResultStream";
const TAKE_SOURCE_REMAINING_KEY: &[u8] = b"__perryTakeSourceRemaining";
const TAKE_SOURCE_DONE_KEY: &[u8] = b"__perryTakeSourceDone";

fn take_source_done_result() -> f64 {
    unsafe { crate::iter_result::make_iter_result(JSValue::undefined(), true) }
}

fn finish_take_source(iterator: f64, reason: Option<f64>, close_source: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let reason = match reason {
        Some(reason) => Some(scope.root_nanbox_f64(reason)),
        None => None,
    };
    let iterator_value = iterator.get_nanbox_f64();
    if has_truthy_hidden(
        iterator_value,
        crate::runtime_state_key!(TAKE_SOURCE_DONE_KEY),
    ) {
        return;
    }
    set_hidden_value(
        iterator_value,
        crate::runtime_state_key!(TAKE_SOURCE_DONE_KEY),
        f64::from_bits(TAG_TRUE),
    );
    let Some(source) = get_hidden_value(
        iterator_value,
        crate::runtime_state_key!(TAKE_SOURCE_STREAM_KEY),
    ) else {
        return;
    };
    let source = scope.root_nanbox_f64(source);
    if close_source {
        async_iterator::call_source_iterator_return(source.get_nanbox_f64());
    }
    let terminal = reason
        .as_ref()
        .map(|reason| reason.get_nanbox_f64())
        .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED));
    destroy_stream(source.get_nanbox_f64(), terminal);
    if let Some(result) = get_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(TAKE_RESULT_STREAM_KEY),
    ) {
        let result = scope.root_nanbox_f64(result);
        let terminal = reason
            .as_ref()
            .map(|reason| reason.get_nanbox_f64())
            .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED));
        destroy_stream(result.get_nanbox_f64(), terminal);
    }
}

fn take_source_fulfilled(iterator: f64, result: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let result = scope.root_nanbox_f64(result);
    match pipeline_iterator_result(result.get_nanbox_f64()) {
        Some((false, _)) => {
            let remaining = get_hidden_value(
                iterator.get_nanbox_f64(),
                crate::runtime_state_key!(TAKE_SOURCE_REMAINING_KEY),
            )
            .unwrap_or(0.0);
            set_hidden_value(
                iterator.get_nanbox_f64(),
                crate::runtime_state_key!(TAKE_SOURCE_REMAINING_KEY),
                (remaining - 1.0).max(0.0),
            );
        }
        _ => finish_take_source(iterator.get_nanbox_f64(), None, false),
    }
    result.get_nanbox_f64()
}

pub(super) extern "C" fn ns_take_source_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    result: f64,
) -> f64 {
    take_source_fulfilled(js_closure_get_capture_f64(closure, 0), result)
}

pub(super) extern "C" fn ns_take_source_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    finish_take_source(
        js_closure_get_capture_f64(closure, 0),
        Some(reason.get_nanbox_f64()),
        true,
    );
    rejected_promise(reason.get_nanbox_f64())
}

pub(super) extern "C" fn ns_take_limit_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    result: f64,
) -> f64 {
    let iterator = js_closure_get_capture_f64(closure, 0);
    let close_source = matches!(pipeline_iterator_result(result), Some((false, _)));
    finish_take_source(iterator, None, close_source);
    take_source_done_result()
}

pub(super) extern "C" fn ns_take_limit_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _reason: f64,
) -> f64 {
    finish_take_source(js_closure_get_capture_f64(closure, 0), None, true);
    take_source_done_result()
}

pub(super) extern "C" fn ns_take_source_next(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(this_value(closure, this));
    if has_truthy_hidden(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(TAKE_SOURCE_DONE_KEY),
    ) {
        return take_source_done_result();
    }
    let remaining = get_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(TAKE_SOURCE_REMAINING_KEY),
    )
    .unwrap_or(0.0);
    let Some(source) = get_hidden_value(
        iterator.get_nanbox_f64(),
        crate::runtime_state_key!(TAKE_SOURCE_STREAM_KEY),
    ) else {
        finish_take_source(iterator.get_nanbox_f64(), None, false);
        return take_source_done_result();
    };
    let source = scope.root_nanbox_f64(source);
    let Some(source_iterator) =
        get_hidden_value(source.get_nanbox_f64(), READABLE_SOURCE_ITERATOR_KEY)
    else {
        finish_take_source(iterator.get_nanbox_f64(), None, false);
        return take_source_done_result();
    };
    let source_iterator = scope.root_nanbox_f64(source_iterator);
    let next = match catch_pipeline_throw(|| unsafe {
        crate::runtime_state_key!(b"next").call_value(
            source_iterator.get_nanbox_f64(),
            std::ptr::null(),
            0,
        )
    }) {
        Ok(next) => next,
        Err(reason) => {
            let reason = scope.root_nanbox_f64(reason);
            if remaining <= 0.0 {
                finish_take_source(iterator.get_nanbox_f64(), None, true);
                return take_source_done_result();
            }
            finish_take_source(
                iterator.get_nanbox_f64(),
                Some(reason.get_nanbox_f64()),
                true,
            );
            return rejected_promise(reason.get_nanbox_f64());
        }
    };
    let next = scope.root_nanbox_f64(next);
    if remaining <= 0.0 {
        if crate::promise::js_value_is_promise(next.get_nanbox_f64()) == 0 {
            let close_source = matches!(
                pipeline_iterator_result(next.get_nanbox_f64()),
                Some((false, _))
            );
            finish_take_source(iterator.get_nanbox_f64(), None, close_source);
            return take_source_done_result();
        }
        let fulfilled = js_closure_alloc(crate::fn_info!(ns_take_limit_fulfilled, 1), 1);
        let fulfilled = scope.root_raw_mut_ptr(fulfilled);
        let rejected = js_closure_alloc(crate::fn_info!(ns_take_limit_rejected, 1), 1);
        let rejected = scope.root_raw_mut_ptr(rejected);
        js_closure_set_capture_f64(fulfilled.get_raw_mut_ptr(), 0, iterator.get_nanbox_f64());
        js_closure_set_capture_f64(rejected.get_raw_mut_ptr(), 0, iterator.get_nanbox_f64());
        let promise = crate::value::js_nanbox_get_pointer(next.get_nanbox_f64())
            as *mut crate::promise::Promise;
        return box_pointer(crate::promise::js_promise_then(
            promise,
            fulfilled.get_raw_mut_ptr(),
            rejected.get_raw_mut_ptr(),
        ) as *const u8);
    }
    if crate::promise::js_value_is_promise(next.get_nanbox_f64()) == 0 {
        return take_source_fulfilled(iterator.get_nanbox_f64(), next.get_nanbox_f64());
    }
    let fulfilled = js_closure_alloc(crate::fn_info!(ns_take_source_fulfilled, 1), 1);
    let fulfilled = scope.root_raw_mut_ptr(fulfilled);
    let rejected = js_closure_alloc(crate::fn_info!(ns_take_source_rejected, 1), 1);
    let rejected = scope.root_raw_mut_ptr(rejected);
    js_closure_set_capture_f64(fulfilled.get_raw_mut_ptr(), 0, iterator.get_nanbox_f64());
    js_closure_set_capture_f64(rejected.get_raw_mut_ptr(), 0, iterator.get_nanbox_f64());
    let promise =
        crate::value::js_nanbox_get_pointer(next.get_nanbox_f64()) as *mut crate::promise::Promise;
    box_pointer(crate::promise::js_promise_then(
        promise,
        fulfilled.get_raw_mut_ptr(),
        rejected.get_raw_mut_ptr(),
    ) as *const u8)
}

pub(super) extern "C" fn ns_take_source_return(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    finish_take_source(this_value(closure, this), None, true);
    take_source_done_result()
}

fn take_source_iterator(source: f64, result: f64, count: u32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let result = scope.root_nanbox_f64(result);
    let methods = [
        (
            "next",
            crate::fn_info!(ns_take_source_next, 0; with_declared(0)),
        ),
        (
            "return",
            crate::fn_info!(ns_take_source_return, 0; with_declared(0)),
        ),
    ];
    let iterator = box_pointer(build_object(&methods, 0x7FFF_FF70) as *const u8);
    set_hidden_value(
        iterator,
        crate::runtime_state_key!(TAKE_SOURCE_STREAM_KEY),
        source.get_nanbox_f64(),
    );
    set_hidden_value(
        iterator,
        crate::runtime_state_key!(TAKE_RESULT_STREAM_KEY),
        result.get_nanbox_f64(),
    );
    set_hidden_value(
        iterator,
        crate::runtime_state_key!(TAKE_SOURCE_REMAINING_KEY),
        count as f64,
    );
    iterator
}

pub(super) extern "C" fn ns_iter_take(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    count: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this_value(closure, this));
    if !readable_chunks_nonempty(this.get_nanbox_f64()) {
        if get_hidden_value(this.get_nanbox_f64(), READABLE_SOURCE_ITERATOR_KEY).is_some() {
            let result = readable_from_chunks(crate::array::js_array_alloc(0));
            let result = scope.root_nanbox_f64(result);
            propagate_stream_state(
                this.get_nanbox_f64(),
                f64::from_bits(TAG_UNDEFINED),
                result.get_nanbox_f64(),
            );
            let iterator = take_source_iterator(
                this.get_nanbox_f64(),
                result.get_nanbox_f64(),
                count_arg(count),
            );
            set_hidden_value(
                result.get_nanbox_f64(),
                READABLE_SOURCE_ITERATOR_KEY,
                iterator,
            );
            return result.get_nanbox_f64();
        }
    }
    let take = count_arg(count);
    eager_chunk_helper(
        this.get_nanbox_f64(),
        f64::from_bits(TAG_UNDEFINED),
        false,
        |i, _, el, out| {
            if i >= take {
                return Ok(false);
            }
            rooted_array_push(out, el);
            Ok(true)
        },
    )
}

pub(super) extern "C" fn ns_iter_drop(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    count: f64,
) -> f64 {
    let skip = count_arg(count);
    eager_chunk_helper(
        this_value(closure, this),
        f64::from_bits(TAG_UNDEFINED),
        false,
        |i, _, el, out| {
            if i >= skip {
                rooted_array_push(out, el);
            }
            Ok(true)
        },
    )
}

#[cfg(test)]
mod take_tests {
    use super::*;

    static SOURCE_NEXT_INFO: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
        source_next as crate::codegen_abi::JsBody0<ClosureHeader>,
    );
    static SOURCE_RETURN_INFO: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
        source_return as crate::codegen_abi::JsBody0<ClosureHeader>,
    );

    extern "C" fn source_next(closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
        let source = this_value(closure, this);
        let value =
            get_hidden_value(source, crate::runtime_state_key!(b"count")).unwrap_or(0.0) + 1.0;
        set_hidden_value(source, crate::runtime_state_key!(b"count"), value);
        if value > 2.0 && has_truthy_hidden(source, crate::runtime_state_key!(b"failAfterLimit")) {
            if has_truthy_hidden(source, crate::runtime_state_key!(b"rejectAfterLimit")) {
                return rejected_promise(9.0);
            }
            crate::exception::test_throw(9.0);
        }
        let done = get_hidden_value(source, crate::runtime_state_key!(b"doneAfter"))
            .is_some_and(|done_after| value > done_after);
        let result = crate::object::js_object_alloc(0, 2);
        js_object_set_field_by_name(result, hidden_key(b"value"), value);
        js_object_set_field_by_name(
            result,
            hidden_key(b"done"),
            f64::from_bits(if done { TAG_TRUE } else { TAG_FALSE }),
        );
        box_pointer(result as *const u8)
    }

    extern "C" fn source_return(
        closure: *const ClosureHeader,
        this: crate::closure::JsThis,
    ) -> f64 {
        let source = this_value(closure, this);
        set_hidden_value(
            source,
            crate::runtime_state_key!(b"returned"),
            f64::from_bits(TAG_TRUE),
        );
        f64::from_bits(TAG_UNDEFINED)
    }

    fn pull(iterator: f64) -> (bool, f64) {
        let next =
            unsafe { crate::runtime_state_key!(b"next").call_value(iterator, std::ptr::null(), 0) };
        pipeline_iterator_result(settle_pipeline_value(next).unwrap()).unwrap()
    }

    #[test]
    fn take_closes_retained_source_after_limit() {
        let methods = [
            ("next", &SOURCE_NEXT_INFO as StubFn),
            ("return", &SOURCE_RETURN_INFO as StubFn),
        ];
        let source = box_pointer(build_object(&methods, 0x7FFF_FF72) as *const u8);
        let chunks = crate::array::js_array_alloc(0);
        let stream = js_node_stream_readable_from(box_pointer(chunks as *const u8));
        set_hidden_value(stream, READABLE_SOURCE_ITERATOR_KEY, source);
        let take = js_closure_alloc(crate::fn_info!(ns_iter_take, 1), 1);
        js_closure_set_capture_ptr(take, 0, stream.to_bits() as i64);

        let result = ns_iter_take(take, crate::closure::JsThis::UNDEFINED, 2.0);
        let iterator = get_hidden_value(result, READABLE_SOURCE_ITERATOR_KEY).unwrap();

        assert!(!has_truthy_hidden(
            source,
            crate::runtime_state_key!(b"returned")
        ));
        assert!(!stream_destroyed(stream));
        assert_eq!(pull(iterator), (false, 1.0));
        assert_eq!(pull(iterator), (false, 2.0));
        assert!(pull(iterator).0);
        assert!(has_truthy_hidden(
            source,
            crate::runtime_state_key!(b"returned")
        ));
        assert!(stream_destroyed(stream));
        assert!(stream_destroyed(result));
        assert_eq!(
            get_hidden_value(source, crate::runtime_state_key!(b"count")),
            Some(3.0)
        );
    }

    #[test]
    fn take_closes_source_that_finished_naturally() {
        let methods = [
            ("next", &SOURCE_NEXT_INFO as StubFn),
            ("return", &SOURCE_RETURN_INFO as StubFn),
        ];
        let source = box_pointer(build_object(&methods, 0x7FFF_FF73) as *const u8);
        set_hidden_value(source, crate::runtime_state_key!(b"doneAfter"), 1.0);
        let chunks = crate::array::js_array_alloc(0);
        let stream = js_node_stream_readable_from(box_pointer(chunks as *const u8));
        set_hidden_value(stream, READABLE_SOURCE_ITERATOR_KEY, source);
        let take = js_closure_alloc(crate::fn_info!(ns_iter_take, 1), 1);
        js_closure_set_capture_ptr(take, 0, stream.to_bits() as i64);

        let result = ns_iter_take(take, crate::closure::JsThis::UNDEFINED, 2.0);
        let iterator = get_hidden_value(result, READABLE_SOURCE_ITERATOR_KEY).unwrap();

        assert!(!stream_destroyed(stream));
        assert_eq!(pull(iterator), (false, 1.0));
        assert!(pull(iterator).0);
        assert!(has_truthy_hidden(
            source,
            crate::runtime_state_key!(b"returned")
        ));
        assert!(stream_destroyed(stream));
        assert!(stream_destroyed(result));
    }

    #[test]
    fn take_propagates_retained_source_state() {
        let source = box_pointer(build_object(
            &[
                ("next", &SOURCE_NEXT_INFO as StubFn),
                ("return", &SOURCE_RETURN_INFO as StubFn),
            ],
            0x7FFF_FF75,
        ) as *const u8);
        let stream =
            js_node_stream_readable_from(box_pointer(crate::array::js_array_alloc(0) as *const u8));
        set_hidden_value(stream, READABLE_SOURCE_ITERATOR_KEY, source);
        set_hidden_value(stream, hidden_error_key(), 7.0);
        set_hidden_value(stream, hidden_signal_key(), 8.0);
        let take = js_closure_alloc(crate::fn_info!(ns_iter_take, 1), 1);
        js_closure_set_capture_ptr(take, 0, stream.to_bits() as i64);

        let result = ns_iter_take(take, crate::closure::JsThis::UNDEFINED, 2.0);

        assert_eq!(readable_hidden_error(result), Some(7.0));
        assert_eq!(get_hidden_value(result, hidden_signal_key()), Some(8.0));
    }

    #[test]
    fn take_suppresses_sync_and_async_lookahead_errors() {
        for reject in [false, true] {
            let methods = [
                ("next", &SOURCE_NEXT_INFO as StubFn),
                ("return", &SOURCE_RETURN_INFO as StubFn),
            ];
            let source = box_pointer(build_object(&methods, 0x7FFF_FF74) as *const u8);
            set_hidden_value(
                source,
                crate::runtime_state_key!(b"failAfterLimit"),
                f64::from_bits(TAG_TRUE),
            );
            if reject {
                set_hidden_value(
                    source,
                    crate::runtime_state_key!(b"rejectAfterLimit"),
                    f64::from_bits(TAG_TRUE),
                );
            }
            let chunks = crate::array::js_array_alloc(0);
            let stream = js_node_stream_readable_from(box_pointer(chunks as *const u8));
            set_hidden_value(stream, READABLE_SOURCE_ITERATOR_KEY, source);
            let result = readable_from_chunks(crate::array::js_array_alloc(0));
            let iterator = take_source_iterator(stream, result, 2);

            assert_eq!(pull(iterator), (false, 1.0));
            assert_eq!(pull(iterator), (false, 2.0));
            assert!(pull(iterator).0);
            assert!(has_truthy_hidden(
                source,
                crate::runtime_state_key!(b"returned")
            ));
            assert!(stream_destroyed(stream));
            assert!(stream_destroyed(result));
        }
    }
}
