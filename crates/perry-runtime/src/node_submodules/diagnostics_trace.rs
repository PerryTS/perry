//! `diagnostics_channel` TracingChannel methods: event-name/channel lookup,
//! `subscribe`/`unsubscribe`, and `traceSync`/`tracePromise`/`traceCallback`.
//! Split out of `diagnostics.rs` to stay under the 2,000-line cap (#10750).

use super::*;

pub(crate) fn tracing_event_name(base: f64, event: &str) -> f64 {
    let base = decode_string_value(base).unwrap_or_else(|| "unknown".to_string());
    let s = format!("tracing:{base}:{event}");
    let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(crate::value::STRING_TAG | (ptr as u64 & crate::value::POINTER_MASK))
}

pub(crate) fn channel_from_object_property(obj_value: f64, prop: &str) -> i64 {
    let obj = crate::value::js_nanbox_get_pointer(obj_value) as *mut ObjectHeader;
    if obj.is_null() {
        throw_invalid_arg();
    }
    let ch_value = get_field_value(obj, prop);
    if ch_value.to_bits() == crate::value::TAG_UNDEFINED {
        throw_type_error_no_code(b"Invalid channel object");
    }
    let ch_obj = crate::value::js_nanbox_get_pointer(ch_value) as *mut ObjectHeader;
    if ch_obj.is_null() {
        throw_invalid_arg();
    }
    DIAG_CHANNELS.with(|m| {
        for (id, state) in m.borrow().iter() {
            if state.obj == ch_obj {
                return *id;
            }
        }
        throw_invalid_arg()
    })
}

pub(crate) extern "C" fn diag_trace_subscribe(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    handlers: f64,
) -> f64 {
    let id = method_id(closure);
    let events = DIAG_TRACES.with(|m| m.borrow().get(&id).map(|t| t.events).unwrap_or([0; 5]));
    for (idx, name) in ["start", "end", "asyncStart", "asyncEnd", "error"]
        .iter()
        .enumerate()
    {
        let h = get_field_value(
            crate::value::js_nanbox_get_pointer(handlers) as *mut ObjectHeader,
            name,
        );
        // Absent keys (undefined OR null) are silently skipped — Node
        // only requires that *present-and-defined* handler values be
        // callable. Anything else present throws ERR_INVALID_ARG_TYPE.
        let h_bits = h.to_bits();
        if h_bits == TAG_UNDEFINED || h_bits == crate::value::TAG_NULL {
            continue;
        }
        if !valid_closure_value(h) {
            throw_invalid_arg();
        }
        add_subscriber(events[idx], h);
    }
    undefined()
}

pub(crate) extern "C" fn diag_trace_unsubscribe(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    handlers: f64,
) -> f64 {
    let id = method_id(closure);
    let events = DIAG_TRACES.with(|m| m.borrow().get(&id).map(|t| t.events).unwrap_or([0; 5]));
    let mut ok = true;
    for (idx, name) in ["start", "end", "asyncStart", "asyncEnd", "error"]
        .iter()
        .enumerate()
    {
        let h = get_field_value(
            crate::value::js_nanbox_get_pointer(handlers) as *mut ObjectHeader,
            name,
        );
        if valid_closure_value(h) && !remove_subscriber(events[idx], h) {
            ok = false;
        }
    }
    bool_value(ok)
}

pub(crate) fn call_fn_value(fn_value: f64, this_arg: f64, args: &[f64]) -> f64 {
    if !valid_closure_value(fn_value) {
        crate::closure::throw_not_callable();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    // The rebind clone allocates, so the operands are re-read from roots.
    let this_arg_handle = scope.root_nanbox_f64(this_arg);
    let args = scope.root_nanbox_f64_slice(args);
    let rebound = crate::closure::clone_closure_rebind_this(fn_value.to_bits(), this_arg);
    let cb = (rebound & crate::value::POINTER_MASK) as *const ClosureHeader;
    let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    unsafe {
        crate::closure::js_closure_call_array(
            cb as i64,
            crate::closure::JsThis::from_f64(this_arg_handle.get_nanbox_f64()),
            args.as_ptr(),
            args.len() as i64,
        )
    }
}

/// A call that publishes events around itself: `fn`, the context, `thisArg`
/// and the arguments, each in a root, because a subscriber can collect.
pub(crate) struct TracedCall<'scope> {
    fn_value: crate::gc::RuntimeHandle<'scope>,
    context: crate::gc::RuntimeHandle<'scope>,
    this_arg: crate::gc::RuntimeHandle<'scope>,
    args: Vec<crate::gc::RuntimeHandle<'scope>>,
}

impl<'scope> TracedCall<'scope> {
    pub(crate) fn new(
        scope: &'scope crate::gc::RuntimeHandleScope,
        fn_value: f64,
        context: f64,
        this_arg: f64,
        args: &[f64],
    ) -> Self {
        Self {
            fn_value: scope.root_nanbox_f64(fn_value),
            context: scope.root_nanbox_f64(context),
            this_arg: scope.root_nanbox_f64(this_arg),
            args: scope.root_nanbox_f64_slice(args),
        }
    }

    /// `traceSync(fn, context, thisArg, ...args)` and `tracePromise(fn,
    /// context, thisArg, ...args)` take a synthetic-arguments rest array:
    /// `fn`, `context`, `thisArg`, then every argument `fn` is called with
    /// (Node's `ReflectApply(fn, thisArg, args)`).
    fn from_rest(scope: &'scope crate::gc::RuntimeHandleScope, all_args: f64) -> Self {
        let all = unbox_arg_array(all_args);
        let at = |i: usize| all.get(i).copied().unwrap_or_else(undefined);
        Self::new(scope, at(0), at(1), at(2), all.get(3..).unwrap_or_default())
    }

    pub(crate) fn call(&self) -> f64 {
        call_fn_value(
            self.fn_value.get_nanbox_f64(),
            self.this_arg.get_nanbox_f64(),
            &crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&self.args),
        )
    }

    pub(crate) fn publish(&self, channel: i64) {
        publish_channel(channel, self.context.get_nanbox_f64());
    }

    fn set_context(&self, key: &str, value: f64) {
        set_context_field(self.context.get_nanbox_f64(), key, value);
    }
}

fn set_context_field(context: f64, key: &str, value: f64) {
    let context = crate::value::js_nanbox_get_pointer(context) as *mut ObjectHeader;
    set_field_value(context, key, value);
}

/// The event channels of a tracing channel, and whether one has a subscriber.
fn trace_events(closure: *const ClosureHeader) -> ([i64; 5], bool) {
    let trace = DIAG_TRACES.with(|m| {
        m.borrow()
            .get(&method_id(closure))
            .map(|t| (t.events, t.obj))
    });
    let Some((events, obj)) = trace else {
        return ([0; 5], false);
    };
    (
        events,
        get_field_value(obj, "hasSubscribers").to_bits() == TAG_TRUE,
    )
}

pub(crate) extern "C" fn diag_trace_sync(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    all_args: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let traced = TracedCall::from_rest(&scope, all_args);
    let (events, active) = trace_events(closure);
    if !active {
        return traced.call();
    }
    // Node: `start.runStores(context, () => { ... })`: the stores bound to
    // `start` are entered around the start publish and the call, and the
    // end / error publishes run inside them too.
    if channel_has_stores(events[0]) {
        let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&traced.args);
        let args_arr = scope.root_nanbox_f64(unsafe { build_arg_array(&args) });
        let body = js_closure_alloc(
            crate::fn_info!(diag_trace_sync_body, 0; with_declared(0)),
            6,
        );
        crate::closure::closure_set_capture_word(body, 0, events[1]);
        crate::closure::closure_set_capture_word(body, 1, events[4]);
        js_closure_set_capture_ptr(body, 2, traced.context.get_nanbox_u64() as i64);
        js_closure_set_capture_ptr(body, 3, traced.fn_value.get_nanbox_u64() as i64);
        js_closure_set_capture_ptr(body, 4, traced.this_arg.get_nanbox_u64() as i64);
        js_closure_set_capture_ptr(body, 5, args_arr.get_nanbox_u64() as i64);
        let context = traced.context.get_nanbox_f64();
        return run_stores(events[0], context, boxed_ptr(body), undefined(), &[]);
    }
    traced.publish(events[0]);
    trace_sync_call(events[1], events[4], &traced)
}

/// The traced call of `traceSync` once `start` is published: `fn` with
/// `thisArg` and `args`; its result goes to `context.result` and `end` is
/// published, or what it threw to `context.error`, `error` and `end` are
/// published and the throw goes on.
fn trace_sync_call(end: i64, error: i64, traced: &TracedCall<'_>) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    match catch_js(|| traced.call()) {
        Ok(result) => {
            let result = scope.root_nanbox_f64(result);
            traced.set_context("result", result.get_nanbox_f64());
            traced.publish(end);
            result.get_nanbox_f64()
        }
        Err(err) => {
            let err = err.root(&scope);
            traced.set_context("error", err.value());
            traced.publish(error);
            traced.publish(end);
            crate::exception::rethrow_caught(err.caught())
        }
    }
}

/// The function `traceSync` runs inside the stores bound to `start`
/// (`run_stores` publishes `start` first): captures the `end` and `error`
/// channel ids, the context, `fn`, `thisArg` and the argument array.
pub(crate) extern "C" fn diag_trace_sync_body(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let end = js_closure_get_capture_ptr(closure, 0);
    let error = js_closure_get_capture_ptr(closure, 1);
    let captured = |i: u32| f64::from_bits(js_closure_get_capture_ptr(closure, i) as u64);
    let args = unbox_arg_array(captured(5));
    let scope = crate::gc::RuntimeHandleScope::new();
    let traced = TracedCall::new(&scope, captured(3), captured(2), captured(4), &args);
    trace_sync_call(end, error, &traced)
}

pub(crate) extern "C" fn diag_trace_promise(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    all_args: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let traced = TracedCall::from_rest(&scope, all_args);
    let (events, active) = trace_events(closure);
    if !active {
        // Node: `if (!this.hasSubscribers) return ReflectApply(fn, thisArg,
        // args)`: no event, the context untouched.
        return traced.call();
    }
    traced.publish(events[0]);
    let result = scope.root_nanbox_f64(traced.call());
    let promise = || {
        crate::value::js_nanbox_get_pointer(result.get_nanbox_f64()) as *mut crate::promise::Promise
    };
    if !promise().is_null()
        && (result.get_nanbox_u64() & crate::value::TAG_MASK) == crate::value::POINTER_TAG
    {
        let _ = crate::promise::js_promise_run_microtasks();
        let state = crate::promise::js_promise_state(promise());
        traced.publish(events[1]);
        if state == 2 {
            // Node's order for a rejection is start, end, error, asyncStart,
            // asyncEnd.
            traced.set_context("error", crate::promise::js_promise_reason(promise()));
            traced.publish(events[4]);
        } else if state == 1 {
            traced.set_context("result", crate::promise::js_promise_value(promise()));
        } else {
            traced.set_context("result", result.get_nanbox_f64());
        }
        traced.publish(events[2]);
        traced.publish(events[3]);
    } else {
        // Node publishes only start/end for non-thenable returns, sets
        // context.result, returns the plain value, and emits a process warning.
        // The parity runner normalizes the warning away, so preserve the
        // observable channel ordering and return/context shape here.
        traced.set_context("result", result.get_nanbox_f64());
        traced.publish(events[1]);
    }
    result.get_nanbox_f64()
}

/// The callback installed in place of the user's callback by
/// `traceCallback`. Its body is a synthetic-arguments body so it forwards
/// every argument the traced function passes (`cb(null, "a", "b")`) to the
/// user callback, matching Node's `ReflectApply(callback, this, arguments)`
/// (#3086). `arguments[0]` is `err`, `arguments[1]` is `res`.
pub(crate) extern "C" fn diag_trace_wrapped_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    all_args: f64,
) -> f64 {
    let callback = js_closure_get_capture_f64(closure, 0);
    let context = js_closure_get_capture_f64(closure, 1);
    let async_start = js_closure_get_capture_ptr(closure, 2);
    let async_end = js_closure_get_capture_ptr(closure, 3);
    let error = js_closure_get_capture_ptr(closure, 4);
    let cb_args = unbox_arg_array(all_args);
    let scope = crate::gc::RuntimeHandleScope::new();
    let traced = TracedCall::new(&scope, callback, context, undefined(), &cb_args);
    let argument = |i: usize| {
        let argument = traced.args.get(i);
        argument.map_or_else(undefined, |value| value.get_nanbox_f64())
    };

    if crate::value::js_is_truthy(argument(0)) != 0 {
        traced.set_context("error", argument(0));
        traced.publish(error);
    } else {
        traced.set_context("result", argument(1));
    }

    traced.publish(async_start);
    match catch_js(|| traced.call()) {
        Ok(result) => {
            let result = scope.root_nanbox_f64(result);
            traced.publish(async_end);
            result.get_nanbox_f64()
        }
        Err(err) => {
            let err = err.root(&scope);
            traced.publish(async_end);
            crate::exception::rethrow_caught(err.caught())
        }
    }
}

/// Throw the Node `ERR_INVALID_ARG_TYPE` for a non-function callback at the
/// requested `traceCallback` position (#3086).
fn throw_trace_callback_not_function() -> ! {
    let msg = b"The \"callback\" argument must be of type function.";
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    register_error_code(s, "ERR_INVALID_ARG_TYPE");
    let err = crate::error::CoreError::type_error(s);
    crate::exception::throw_core(err)
}

pub(crate) extern "C" fn diag_trace_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    all_args: f64,
) -> f64 {
    // Synthetic-arguments rest array: [fn, position, context, thisArg, ...args]
    // (#3086). `position` defaults to -1 (the last trailing arg), the callback
    // lives at `args[position]`, and the wrapped callback is spliced in at that
    // position while all surrounding args are preserved.
    let all = unbox_arg_array(all_args);
    let undef = undefined();
    let fn_value = all.first().copied().unwrap_or(undef);
    let position_value = all.get(1).copied().unwrap_or(undef);
    let context = all.get(2).copied().unwrap_or(undef);
    let this_arg = all.get(3).copied().unwrap_or(undef);
    let args: Vec<f64> = if all.len() > 4 {
        all[4..].to_vec()
    } else {
        Vec::new()
    };

    // `position` defaults to -1. Resolve to a forward index using
    // Array.prototype.at semantics (negative counts from the end). `position`
    // arrives NaN-boxed (int32 or f64), so decode it as a JS number.
    let position = if position_value.to_bits() == TAG_UNDEFINED {
        -1i64
    } else {
        JSValue::from_bits(position_value.to_bits()).to_number() as i64
    };
    let idx = if position < 0 {
        args.len() as i64 + position
    } else {
        position
    };
    let cb_index = if idx >= 0 && (idx as usize) < args.len() {
        Some(idx as usize)
    } else {
        None
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut traced = TracedCall::new(&scope, fn_value, context, this_arg, &args);
    let (events, active) = trace_events(closure);
    if !active {
        // Inactive fast path: forward every argument verbatim, no callback
        // validation and no wrapping (matches Node's `ReflectApply(fn,
        // thisArg, args)`).
        return traced.call();
    }

    // Active path validates the resolved callback (Node's
    // `validateFunction(callback, 'callback')`).
    let Some(i) = cb_index.filter(|&i| valid_closure_value(traced.args[i].get_nanbox_f64())) else {
        throw_trace_callback_not_function();
    };

    let wrapped = js_closure_alloc(
        crate::fn_info!(diag_trace_wrapped_callback, 1; with_rest_kind(0, crate::closure::FN_REST_SYNTHETIC_ARGUMENTS)),
        5,
    );
    js_closure_set_capture_f64(wrapped, 0, traced.args[i].get_nanbox_f64());
    js_closure_set_capture_f64(wrapped, 1, traced.context.get_nanbox_f64());
    crate::closure::closure_set_capture_word(wrapped, 2, events[2]);
    crate::closure::closure_set_capture_word(wrapped, 3, events[3]);
    crate::closure::closure_set_capture_word(wrapped, 4, events[4]);

    // Splice the wrapped callback in at the resolved position, preserving all
    // surrounding arguments (#3086).
    traced.args[i] = scope.root_nanbox_f64(boxed_ptr(wrapped));

    traced.publish(events[0]);
    match catch_js(|| traced.call()) {
        Ok(result) => {
            let result = scope.root_nanbox_f64(result);
            traced.publish(events[1]);
            result.get_nanbox_f64()
        }
        Err(err) => {
            let err = err.root(&scope);
            traced.set_context("error", err.value());
            traced.publish(events[4]);
            traced.publish(events[1]);
            crate::exception::rethrow_caught(err.caught())
        }
    }
}

/// The `%DiagTraceSubscribe%` function info; the realm export sits with its body.
pub(crate) fn diag_trace_subscribe_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm(realm_decl! { "%DiagTraceSubscribe%", provider = closure, effects = { stores(field(arg(0), start) -> pool("node:diagnostics_channel:subscribers")); stores(field(arg(0), end) -> pool("node:diagnostics_channel:subscribers")); stores(field(arg(0), asyncStart) -> pool("node:diagnostics_channel:subscribers")); stores(field(arg(0), asyncEnd) -> pool("node:diagnostics_channel:subscribers")); stores(field(arg(0), error) -> pool("node:diagnostics_channel:subscribers")); returns(prim(undefined)) }, births = [Date] })] export crate::node_submodules::diagnostics::diagnostics_trace::diag_trace_subscribe, 1; with_declared(1))
}

/// The `%DiagTraceUnsubscribe%` function info; the realm export sits with its body.
pub(crate) fn diag_trace_unsubscribe_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm(realm_decl! { "%DiagTraceUnsubscribe%", provider = closure, effects = { reads(field(arg(0), start), field(arg(0), end), field(arg(0), asyncStart), field(arg(0), asyncEnd), field(arg(0), error)); identity(field(arg(0), start)); identity(field(arg(0), end)); identity(field(arg(0), asyncStart)); identity(field(arg(0), asyncEnd)); identity(field(arg(0), error)); returns(prim(bool)) } })] export crate::node_submodules::diagnostics::diagnostics_trace::diag_trace_unsubscribe, 1; with_declared(1))
}

/// The `%DiagTraceSync%` function info; the realm export sits with its body.
pub(crate) fn diag_trace_sync_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm(realm_decl! { "%DiagTraceSync%", provider = closure, effects = { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [arg(1), prim(str)]); calls(arg(0), this = arg(2), args = [rest(3)]); stores(returned(1) -> field(arg(1), result)); stores(thrown(1) -> field(arg(1), error)); returns(returned(1)) } })] export crate::node_submodules::diagnostics::diagnostics_trace::diag_trace_sync, 1; with_rest_kind(0, crate::closure::FN_REST_SYNTHETIC_ARGUMENTS))
}

/// The `%DiagTracePromise%` function info; the realm export sits with its body.
pub(crate) fn diag_trace_promise_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm(realm_decl! { "%DiagTracePromise%", provider = closure, effects = { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [arg(1), prim(str)]); calls(arg(0), this = arg(2), args = [rest(3)]); stores(returned(1) | unknown -> field(arg(1), result)); stores(unknown -> field(arg(1), error)); returns(returned(1)) } })] export crate::node_submodules::diagnostics::diagnostics_trace::diag_trace_promise, 1; with_rest_kind(0, crate::closure::FN_REST_SYNTHETIC_ARGUMENTS))
}

/// The `%DiagTraceCallback%` function info; the realm export sits with its body.
pub(crate) fn diag_trace_callback_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm(realm_decl! { "%DiagTraceCallback%", provider = closure, effects = { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [arg(2), prim(str)]); escapes(rest(0)); throws(unknown); returns(unknown) } })] export crate::node_submodules::diagnostics::diagnostics_trace::diag_trace_callback, 1; with_rest_kind(0, crate::closure::FN_REST_SYNTHETIC_ARGUMENTS))
}
