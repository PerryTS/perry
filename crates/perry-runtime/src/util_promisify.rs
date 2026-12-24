//! `util.promisify(original)` and `util.callbackify(original)` adapters.
//!
//! `promisify` wraps a Node-style callback function `original(arg1, …, argN, cb)`
//! (where `cb(err, value)`) into a function returning a Promise.
//!
//! Implementation strategy:
//!
//! 1. `js_util_promisify(fn)` allocates an outer closure that captures
//!    the original callable. The outer closure is registered as a rest
//!    function with `fixed_arity = 0`, so `dispatch_rest_bundled` bundles
//!    every forwarded arg into one array and invokes the body as
//!    `outer_thunk(closure, rest_array_value)`.
//! 2. `outer_thunk` allocates a fresh `Promise`, allocates an inner
//!    callback closure that captures the promise pointer, builds an args
//!    vector `[…rest, inner_cb_value]`, wraps the user call in
//!    setjmp/longjmp so a synchronous throw rejects the promise instead
//!    of crashing the process, and returns the promise NaN-boxed.
//! 3. `inner_callback_thunk(closure, err, value)` consults `err`: if it's
//!    null/undefined the promise resolves with `value`; otherwise it
//!    rejects with `err`.
//!
//! Out of scope: `promisify.custom` (needs Symbol support),
//! multi-value resolution (Node returns the first non-error arg only,
//! which is what we do — that matches the common case), and ad-hoc
//! `.call(thisArg, …)` binding (the wrapper forwards args
//! transparently but doesn't reach into `this`).

use std::cell::Cell;

use crate::array::{js_array_alloc, js_array_length, js_array_push_f64, ArrayHeader};
use crate::closure::{
    js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64, ClosureHeader,
};
use crate::promise::{
    js_promise_attach_handlers, js_promise_new, js_promise_reject, js_promise_resolve,
    js_value_is_promise, ClosurePtr, Promise,
};
use crate::string::js_string_from_bytes;
use crate::value::{
    JSValue, POINTER_MASK, POINTER_TAG, TAG_MASK, TAG_NULL, TAG_TRUE, TAG_UNDEFINED,
};

const TAG_UNDEFINED_F64: f64 = f64::from_bits(TAG_UNDEFINED);
const TAG_NULL_F64: f64 = f64::from_bits(TAG_NULL);
const PROMISIFY_CUSTOM_KEY: &[u8] = b"nodejs.util.promisify.custom";

fn nanbox_pointer(ptr: *const u8) -> f64 {
    f64::from_bits(JSValue::pointer(ptr).bits())
}

fn nanbox_promise(p: *mut Promise) -> f64 {
    f64::from_bits(JSValue::pointer(p as *const u8).bits())
}

fn promise_ptr_from_value(value: f64) -> *mut Promise {
    if js_value_is_promise(value) == 0 {
        return std::ptr::null_mut();
    }
    (value.to_bits() & POINTER_MASK) as *mut Promise
}

fn err_is_nullish(err: f64) -> bool {
    let bits = err.to_bits();
    bits == TAG_UNDEFINED || bits == TAG_NULL
}

pub(crate) fn promisify_custom_symbol() -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = crate::string::js_string_from_bytes(
        PROMISIFY_CUSTOM_KEY.as_ptr(),
        PROMISIFY_CUSTOM_KEY.len() as u32,
    );
    let key_handle = scope.root_string_ptr(key);
    let key_value = f64::from_bits(
        JSValue::string_ptr(key_handle.get_raw_const_ptr::<crate::StringHeader>() as *mut _).bits(),
    );
    unsafe { crate::symbol::js_symbol_for(key_value) }
}

fn is_callable_closure(value: f64) -> bool {
    let bits = value.to_bits();
    if (bits & TAG_MASK) != POINTER_TAG {
        return false;
    }
    let ptr = (bits & POINTER_MASK) as usize;
    crate::closure::is_closure_ptr(ptr)
}

fn validate_original_function(fn_value: f64) {
    if is_callable_closure(fn_value) {
        return;
    }
    let message = format!(
        "The \"original\" argument must be of type function. Received {}",
        crate::fs::validate::describe_received(fn_value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

fn throw_plain_type_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn validate_deprecate_target(fn_value: f64) {
    if is_callable_closure(fn_value) {
        return;
    }
    let message = format!(
        "The \"fn\" argument must be of type function. Received {}",
        crate::fs::validate::describe_received(fn_value)
    );
    throw_plain_type_error(&message);
}

fn custom_promisified_value(fn_value: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let fn_handle = scope.root_nanbox_f64(fn_value);
    let custom_symbol = promisify_custom_symbol();
    let symbol_handle = scope.root_nanbox_f64(custom_symbol);
    let custom_value = unsafe {
        crate::symbol::js_object_get_symbol_property(
            fn_handle.get_nanbox_f64(),
            symbol_handle.get_nanbox_f64(),
        )
    };
    is_callable_closure(custom_value).then(|| mark_promisified(custom_value))
}

/// Make `promisified` its own `util.promisify.custom`, so that promisifying it
/// again gives it back.
fn mark_promisified(promisified: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promisified = scope.root_nanbox_f64(promisified);
    let symbol = promisify_custom_symbol();
    unsafe {
        crate::symbol::js_object_set_symbol_property(
            promisified.get_nanbox_f64(),
            symbol,
            promisified.get_nanbox_f64(),
        );
    }
    promisified.get_nanbox_f64()
}

fn deprecate_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(deprecate_outer_thunk, 1; with_rest(0))
}

fn register_thunks_once() {
    thread_local! {
        static REGISTERED: Cell<bool> = const { Cell::new(false) };
    }
    REGISTERED.with(|flag| {
        if flag.get() {
            return;
        }
        // Outer thunk: fixed_arity = 0 with a rest param, so dispatch
        // bundles ALL forwarded args into one array and we receive them
        // as `(closure, rest_array_nanbox)`.
        // Inner callback: declared arity 2 — `(err, value)`. Registering
        // the arity lets dispatch pad with `undefined` when callers
        // invoke it as `cb(err)` only, matching Node's contract.
        // crypto.generateKeyPair promisify wrapper: outer is a rest function;
        // inner callback takes `(err, publicKey, privateKey)`.
        crate::builtins::register_function_name_if_absent(
            unsafe { &*deprecate_info() },
            "deprecated",
        );
        flag.set(true);
    });
}

/// `util.promisify(fn)` — returns a wrapper closure as a NaN-boxed f64.
#[unsafe(no_mangle)]
pub extern "C" fn js_util_promisify(fn_value: f64) -> f64 {
    validate_original_function(fn_value);

    if let Some(custom) = custom_promisified_value(fn_value) {
        return custom;
    }
    if let Some(timer) = crate::node_submodules::promisified_timer(fn_value) {
        return mark_promisified(timer);
    }

    // #1857: `child_process.exec` / `execFile` carry a Node custom-promisify
    // hook that resolves to `{ stdout, stderr }` — not the single first-result
    // value the general wrapper below yields. Detect the bound export and hand
    // off to the child_process-specific wrapper.
    if let Some((module, method)) =
        unsafe { crate::object::bound_native_callable_module_and_method(fn_value) }
    {
        if module == "child_process" && (method == "exec" || method == "execFile") {
            return crate::child_process::make_promisified_child_process(&method);
        }
        // Node attaches a `customPromisifyArgs` of `['publicKey','privateKey']`
        // to `crypto.generateKeyPair`, so `promisify(generateKeyPair)` resolves
        // to a `{ publicKey, privateKey }` object rather than the single first
        // result the general wrapper yields. Without this, the awaited result
        // is just the public-key PEM string and `result.publicKey` is
        // undefined. Build a dedicated wrapper whose inner callback collects
        // the three `(err, publicKey, privateKey)` arguments into that object.
        if module == "crypto" && method == "generateKeyPair" {
            register_thunks_once();
            let scope = crate::gc::RuntimeHandleScope::new();
            let fn_handle = scope.root_nanbox_f64(fn_value);
            let closure = js_closure_alloc(crate::fn_info!(gkp_outer_thunk, 1; with_rest(0)), 1);
            if closure.is_null() {
                return TAG_UNDEFINED_F64;
            }
            let closure_handle = scope.root_raw_mut_ptr(closure);
            js_closure_set_capture_f64(
                closure_handle.get_raw_mut_ptr(),
                0,
                fn_handle.get_nanbox_f64(),
            );
            return nanbox_pointer(closure_handle.get_raw_const_ptr::<ClosureHeader>() as *const u8);
        }
    }

    register_thunks_once();

    let scope = crate::gc::RuntimeHandleScope::new();
    let fn_handle = scope.root_nanbox_f64(fn_value);
    let closure = js_closure_alloc(crate::fn_info!(outer_thunk, 1; with_rest(0)), 1);
    if closure.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let closure_handle = scope.root_raw_mut_ptr(closure);
    js_closure_set_capture_f64(
        closure_handle.get_raw_mut_ptr(),
        0,
        fn_handle.get_nanbox_f64(),
    );
    let wrapper = scope.root_nanbox_f64(nanbox_pointer(
        closure_handle.get_raw_const_ptr::<ClosureHeader>() as *const u8,
    ));
    adopt_original_surface(&scope, &wrapper, &fn_handle);
    wrapper.get_nanbox_f64()
}

/// Node's `promisify` (lib/internal/util.js) finishes its wrapper with
/// `ObjectSetPrototypeOf(fn, ObjectGetPrototypeOf(original))`, a
/// non-enumerable, non-writable `util.promisify.custom` that names the
/// wrapper itself, and `ObjectDefineProperties(fn,
/// ObjectGetOwnPropertyDescriptors(original))`: the wrapper reports the
/// original's `length`, `name`, `prototype` and own keys.
fn adopt_original_surface(
    scope: &crate::gc::RuntimeHandleScope,
    wrapper: &crate::gc::RuntimeHandle<'_>,
    original: &crate::gc::RuntimeHandle<'_>,
) {
    let proto = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
        original.get_nanbox_f64(),
    ));
    let current = crate::object::js_object_get_prototype_of(wrapper.get_nanbox_f64());
    if current.to_bits() != proto.get_nanbox_u64() {
        crate::object::js_object_set_prototype_of(wrapper.get_nanbox_f64(), proto.get_nanbox_f64());
    }
    let custom = scope.root_nanbox_f64(promisify_custom_symbol());
    let descriptor = crate::object::object_ops::DescView::data(
        scope,
        wrapper.get_nanbox_f64(),
        false,
        false,
        true,
    );
    unsafe {
        crate::object::object_ops::define_own_property_decoded(
            scope,
            wrapper,
            &custom,
            &descriptor,
        );
    }
    let descriptors = scope.root_nanbox_f64(crate::object::js_object_get_own_property_descriptors(
        original.get_nanbox_f64(),
    ));
    crate::object::js_object_define_properties(
        wrapper.get_nanbox_f64(),
        descriptors.get_nanbox_f64(),
    );
}

fn function_length(value: f64) -> u32 {
    if let Some(arity) = unsafe { crate::object::bound_native_callable_value_arity(value) } {
        return arity;
    }
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return 0;
    }
    let closure = jv.as_pointer::<ClosureHeader>();
    if closure.is_null() {
        return 0;
    }
    if let Some(len) = crate::object::builtin_closure_length(closure as usize) {
        return len;
    }
    crate::closure::closure_length(closure).unwrap_or(0)
}

/// `util.deprecate(fn, msg, code)` — returns a wrapper named `deprecated` that
/// emits one `DeprecationWarning` on first invocation, then forwards all calls.
#[unsafe(no_mangle)]
pub extern "C" fn js_util_deprecate(fn_value: f64, msg: f64, code: f64) -> f64 {
    validate_deprecate_target(fn_value);

    register_thunks_once();

    let scope = crate::gc::RuntimeHandleScope::new();
    let fn_handle = scope.root_nanbox_f64(fn_value);
    let msg_handle = scope.root_nanbox_f64(msg);
    let code_handle = scope.root_nanbox_f64(code);
    let closure = js_closure_alloc(deprecate_info(), 4);
    if closure.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let closure_handle = scope.root_raw_mut_ptr(closure);
    js_closure_set_capture_f64(
        closure_handle.get_raw_mut_ptr(),
        0,
        fn_handle.get_nanbox_f64(),
    );
    js_closure_set_capture_f64(
        closure_handle.get_raw_mut_ptr(),
        1,
        msg_handle.get_nanbox_f64(),
    );
    js_closure_set_capture_f64(
        closure_handle.get_raw_mut_ptr(),
        2,
        code_handle.get_nanbox_f64(),
    );
    js_closure_set_capture_f64(closure_handle.get_raw_mut_ptr(), 3, TAG_UNDEFINED_F64);
    crate::object::set_builtin_closure_length(
        closure_handle.get_raw_const_ptr::<ClosureHeader>() as usize,
        function_length(fn_handle.get_nanbox_f64()),
    );
    nanbox_pointer(closure_handle.get_raw_const_ptr::<ClosureHeader>() as *const u8)
}

/// `util.callbackify(fn)` — returns a wrapper closure as a NaN-boxed f64.
#[unsafe(no_mangle)]
pub extern "C" fn js_util_callbackify(fn_value: f64) -> f64 {
    validate_original_function(fn_value);

    register_thunks_once();

    let scope = crate::gc::RuntimeHandleScope::new();
    let fn_handle = scope.root_nanbox_f64(fn_value);
    let closure = js_closure_alloc(crate::fn_info!(callbackify_outer_thunk, 1; with_rest(0)), 1);
    if closure.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let closure_handle = scope.root_raw_mut_ptr(closure);
    js_closure_set_capture_f64(
        closure_handle.get_raw_mut_ptr(),
        0,
        fn_handle.get_nanbox_f64(),
    );
    nanbox_pointer(closure_handle.get_raw_const_ptr::<ClosureHeader>() as *const u8)
}

/// Outer wrapper body: `(closure, rest_array_value) -> promise_value`.
///
/// Receives the rest array of forwarded args (NaN-boxed pointer to an
/// `ArrayHeader`). Builds an args list `[…rest, inner_cb]`, runs the
/// original under a setjmp trap so a sync `throw` rejects the promise.
extern "C" fn outer_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest_value: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();

    let fn_value = if closure.is_null() {
        TAG_UNDEFINED_F64
    } else {
        js_closure_get_capture_f64(closure, 0)
    };
    let fn_handle = scope.root_nanbox_f64(fn_value);
    // Node calls `original` with the wrapper's own receiver
    // (`ReflectApply(original, this, args)`).
    let this_handle = scope.root_nanbox_f64(this.as_f64());

    let promise_ptr = js_promise_new();
    if promise_ptr.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let promise_handle = scope.root_raw_mut_ptr(promise_ptr);

    // Allocate the inner (err, value) callback that captures the promise.
    // #7341: the alloc and the re-read are one step, so the pre-alloc promise
    // address is never nameable on the early-return path.
    let (cb_closure, promise_after_alloc) = promise_handle.across_mut::<Promise, _>(|| {
        js_closure_alloc(
            crate::fn_info!(inner_callback_thunk, 2; with_declared(2)),
            1,
        )
    });
    if cb_closure.is_null() {
        return nanbox_promise(promise_after_alloc);
    }
    let cb_handle = scope.root_raw_mut_ptr(cb_closure);
    crate::closure::closure_set_capture_ref(
        cb_handle.get_raw_mut_ptr(),
        0,
        promise_handle.get_raw_const_ptr::<Promise>() as i64,
    );
    let cb_value = nanbox_pointer(cb_handle.get_raw_const_ptr::<ClosureHeader>() as *const u8);
    let cb_value_handle = scope.root_nanbox_f64(cb_value);

    // Compose args: copy rest array elements then push the callback as
    // the trailing arg. A fresh array keeps us from mutating the
    // dispatch-supplied rest array (and lets us tolerate a null/empty
    // rest cleanly).
    let rest_bits = rest_value.to_bits();
    let rest_arr_ptr = if (rest_bits & TAG_MASK) == POINTER_TAG {
        (rest_bits & POINTER_MASK) as *const ArrayHeader
    } else {
        std::ptr::null()
    };
    let rest_len = if rest_arr_ptr.is_null() {
        0
    } else {
        js_array_length(rest_arr_ptr) as usize
    };

    let mut combined = js_array_alloc((rest_len + 1) as u32);
    if !rest_arr_ptr.is_null() && rest_len > 0 {
        let rest_data = unsafe {
            crate::array::array_elements_ptr(rest_arr_ptr as *const ArrayHeader) as *const f64
        };
        for i in 0..rest_len {
            let v = unsafe { *rest_data.add(i) };
            combined = js_array_push_f64(combined, v);
        }
    }
    combined = js_array_push_f64(combined, cb_value_handle.get_nanbox_f64());
    let combined_handle = scope.root_raw_mut_ptr(combined);

    // Trap synchronous throws so the wrapper can reject the promise
    // instead of crashing the process. Mirrors the timer / microtask
    // runners' guard shape.
    let mut called = false;
    // Runs under the trap shim (`exception::trap`). Loop shape: the rejection
    // handler runs under the next `trap`, so a throw out of it (promise hooks
    // can run JS) lands back here, under this entry.
    loop {
        let completed = crate::exception::trap(|| {
            if !called {
                called = true;
                let arr = combined_handle.get_raw_const_ptr::<ArrayHeader>();
                let data = unsafe {
                    crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64
                };
                let n = js_array_length(arr) as usize;
                unsafe {
                    crate::closure::js_native_call_value(
                        fn_handle.get_nanbox_f64(),
                        crate::closure::JsThis::from_f64(this_handle.get_nanbox_f64()),
                        data,
                        n,
                    );
                }
            } else {
                // #7341: `js_get_exception` can allocate, so pair it with the
                // re-read.
                let (exc, promise_after_exc) = promise_handle.across_mut::<Promise, _>(|| {
                    let exc = crate::exception::js_get_exception();
                    crate::exception::js_clear_exception();
                    exc
                });
                js_promise_reject(promise_after_exc, exc);
            }
        });
        if completed.is_some() {
            break;
        }
    }

    nanbox_promise(promise_handle.get_raw_mut_ptr())
}

/// Inner callback body: `(closure, err, value) -> undefined`.
///
/// Standard Node convention: a null/undefined `err` means the call
/// succeeded with `value`. Anything else is a rejection.
extern "C" fn inner_callback_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
    value: f64,
) -> f64 {
    if closure.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let promise_ptr = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    if promise_ptr.is_null() {
        return TAG_UNDEFINED_F64;
    }
    if err_is_nullish(err) {
        js_promise_resolve(promise_ptr, value);
    } else {
        js_promise_reject(promise_ptr, err);
    }
    TAG_UNDEFINED_F64
}

/// Outer body for `promisify(crypto.generateKeyPair)`. Mirrors
/// [`outer_thunk`] but installs a 3-arg inner callback so the resolved
/// value is Node's `{ publicKey, privateKey }` object (via
/// `customPromisifyArgs`) rather than just the public key.
extern "C" fn gkp_outer_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest_value: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();

    let fn_value = if closure.is_null() {
        TAG_UNDEFINED_F64
    } else {
        js_closure_get_capture_f64(closure, 0)
    };
    let fn_handle = scope.root_nanbox_f64(fn_value);
    // Node calls `original` with the wrapper's own receiver
    // (`ReflectApply(original, this, args)`).
    let this_handle = scope.root_nanbox_f64(this.as_f64());

    let promise_ptr = js_promise_new();
    if promise_ptr.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let promise_handle = scope.root_raw_mut_ptr(promise_ptr);

    // Inner `(err, publicKey, privateKey)` callback capturing the promise.
    // #7341: as above — alloc and re-read as one step.
    let (cb_closure, promise_after_alloc) = promise_handle.across_mut::<Promise, _>(|| {
        js_closure_alloc(
            crate::fn_info!(gkp_inner_callback_thunk, 3; with_declared(3)),
            1,
        )
    });
    if cb_closure.is_null() {
        return nanbox_promise(promise_after_alloc);
    }
    let cb_handle = scope.root_raw_mut_ptr(cb_closure);
    crate::closure::closure_set_capture_ref(
        cb_handle.get_raw_mut_ptr(),
        0,
        promise_handle.get_raw_const_ptr::<Promise>() as i64,
    );
    let cb_value = nanbox_pointer(cb_handle.get_raw_const_ptr::<ClosureHeader>() as *const u8);
    let cb_value_handle = scope.root_nanbox_f64(cb_value);

    // Compose `[...rest, inner_cb]` — same shape as `outer_thunk`.
    let rest_bits = rest_value.to_bits();
    let rest_arr_ptr = if (rest_bits & TAG_MASK) == POINTER_TAG {
        (rest_bits & POINTER_MASK) as *const ArrayHeader
    } else {
        std::ptr::null()
    };
    let rest_len = if rest_arr_ptr.is_null() {
        0
    } else {
        js_array_length(rest_arr_ptr) as usize
    };

    let mut combined = js_array_alloc((rest_len + 1) as u32);
    if !rest_arr_ptr.is_null() && rest_len > 0 {
        let rest_data = unsafe {
            crate::array::array_elements_ptr(rest_arr_ptr as *const ArrayHeader) as *const f64
        };
        for i in 0..rest_len {
            let v = unsafe { *rest_data.add(i) };
            combined = js_array_push_f64(combined, v);
        }
    }
    combined = js_array_push_f64(combined, cb_value_handle.get_nanbox_f64());
    let combined_handle = scope.root_raw_mut_ptr(combined);

    let mut called = false;
    // Runs under the trap shim (`exception::trap`). Loop shape: the rejection
    // handler runs under the next `trap`, so a throw out of it (promise hooks
    // can run JS) lands back here, under this entry.
    loop {
        let completed = crate::exception::trap(|| {
            if !called {
                called = true;
                let arr = combined_handle.get_raw_const_ptr::<ArrayHeader>();
                let data = unsafe {
                    crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64
                };
                let n = js_array_length(arr) as usize;
                unsafe {
                    crate::closure::js_native_call_value(
                        fn_handle.get_nanbox_f64(),
                        crate::closure::JsThis::from_f64(this_handle.get_nanbox_f64()),
                        data,
                        n,
                    );
                }
            } else {
                // #7341: `js_get_exception` can allocate, so pair it with the
                // re-read.
                let (exc, promise_after_exc) = promise_handle.across_mut::<Promise, _>(|| {
                    let exc = crate::exception::js_get_exception();
                    crate::exception::js_clear_exception();
                    exc
                });
                js_promise_reject(promise_after_exc, exc);
            }
        });
        if completed.is_some() {
            break;
        }
    }

    nanbox_promise(promise_handle.get_raw_mut_ptr())
}

/// Inner callback for the generateKeyPair promisify wrapper:
/// `(closure, err, publicKey, privateKey)`. On success resolves with a
/// freshly-built `{ publicKey, privateKey }` object (matching Node's
/// `customPromisifyArgs`); otherwise rejects with `err`.
extern "C" fn gkp_inner_callback_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
    public_key: f64,
    private_key: f64,
) -> f64 {
    if closure.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let promise_ptr = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    if promise_ptr.is_null() {
        return TAG_UNDEFINED_F64;
    }
    if !err_is_nullish(err) {
        js_promise_reject(promise_ptr, err);
        return TAG_UNDEFINED_F64;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_handle = scope.root_raw_mut_ptr(promise_ptr);
    let pub_handle = scope.root_nanbox_f64(public_key);
    let priv_handle = scope.root_nanbox_f64(private_key);

    let obj = crate::object::js_object_alloc(0, 2);
    if obj.is_null() {
        // Fall back to resolving with the public key alone rather than hang.
        js_promise_resolve(
            promise_handle.get_raw_mut_ptr(),
            pub_handle.get_nanbox_f64(),
        );
        return TAG_UNDEFINED_F64;
    }
    let obj_handle = scope.root_raw_mut_ptr(obj);

    let pub_key = js_string_from_bytes(b"publicKey".as_ptr(), b"publicKey".len() as u32);
    let pub_key_handle = scope.root_string_ptr(pub_key);
    crate::object::js_object_set_field_by_name(
        obj_handle.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        pub_key_handle.get_raw_const_ptr::<crate::StringHeader>(),
        pub_handle.get_nanbox_f64(),
    );
    let priv_key = js_string_from_bytes(b"privateKey".as_ptr(), b"privateKey".len() as u32);
    let priv_key_handle = scope.root_string_ptr(priv_key);
    crate::object::js_object_set_field_by_name(
        obj_handle.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        priv_key_handle.get_raw_const_ptr::<crate::StringHeader>(),
        priv_handle.get_nanbox_f64(),
    );

    let obj_value =
        nanbox_pointer(obj_handle.get_raw_const_ptr::<crate::object::ObjectHeader>() as *const u8);
    js_promise_resolve(promise_handle.get_raw_mut_ptr(), obj_value);
    TAG_UNDEFINED_F64
}

/// `util.deprecate()` wrapper body. Receives all user arguments bundled in
/// `rest_value`, emits one warning per wrapper, then forwards the call.
extern "C" fn deprecate_outer_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest_value: f64,
) -> f64 {
    if closure.is_null() {
        return TAG_UNDEFINED_F64;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let fn_value = js_closure_get_capture_f64(closure, 0);
    let msg = js_closure_get_capture_f64(closure, 1);
    let code = js_closure_get_capture_f64(closure, 2);
    let fn_handle = scope.root_nanbox_f64(fn_value);
    // Node calls `original` with the wrapper's own receiver
    // (`ReflectApply(original, this, args)`).
    let this_handle = scope.root_nanbox_f64(this.as_f64());
    let msg_handle = scope.root_nanbox_f64(msg);
    let code_handle = scope.root_nanbox_f64(code);
    let rest_handle = scope.root_nanbox_f64(rest_value);

    if js_closure_get_capture_f64(closure, 3).to_bits() != TAG_TRUE {
        js_closure_set_capture_f64(closure as *mut ClosureHeader, 3, f64::from_bits(TAG_TRUE));
        let warning_type = js_string_from_bytes(b"DeprecationWarning".as_ptr(), 18);
        let warning_type_value = f64::from_bits(JSValue::string_ptr(warning_type).bits());
        let warning_type_handle = scope.root_nanbox_f64(warning_type_value);
        crate::process::js_process_emit_warning(
            msg_handle.get_nanbox_f64(),
            warning_type_handle.get_nanbox_f64(),
            code_handle.get_nanbox_f64(),
        );
    }

    let rest_bits = rest_handle.get_nanbox_f64().to_bits();
    let rest_arr_ptr = if (rest_bits & TAG_MASK) == POINTER_TAG {
        (rest_bits & POINTER_MASK) as *const ArrayHeader
    } else {
        std::ptr::null()
    };
    let rest_len = if rest_arr_ptr.is_null() {
        0
    } else {
        js_array_length(rest_arr_ptr) as usize
    };
    let rest_data = if rest_arr_ptr.is_null() {
        std::ptr::null()
    } else {
        unsafe {
            crate::array::array_elements_ptr(rest_arr_ptr as *const ArrayHeader) as *const f64
        }
    };

    unsafe {
        crate::closure::js_native_call_value(
            fn_handle.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(this_handle.get_nanbox_f64()),
            rest_data,
            rest_len,
        )
    }
}

/// Outer callbackify body: `(closure, rest_array_value) -> undefined`.
///
/// The last incoming argument is the Node-style callback. Every preceding
/// argument is forwarded to the original promise-returning function.
extern "C" fn callbackify_outer_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest_value: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();

    let fn_value = if closure.is_null() {
        TAG_UNDEFINED_F64
    } else {
        js_closure_get_capture_f64(closure, 0)
    };
    let fn_handle = scope.root_nanbox_f64(fn_value);
    // Node calls `original` with the wrapper's own receiver
    // (`ReflectApply(original, this, args)`).
    let this_handle = scope.root_nanbox_f64(this.as_f64());

    let rest_bits = rest_value.to_bits();
    let rest_arr_ptr = if (rest_bits & TAG_MASK) == POINTER_TAG {
        (rest_bits & POINTER_MASK) as *const ArrayHeader
    } else {
        std::ptr::null()
    };
    let rest_len = if rest_arr_ptr.is_null() {
        0
    } else {
        js_array_length(rest_arr_ptr) as usize
    };
    if rest_len == 0 {
        return TAG_UNDEFINED_F64;
    }

    let rest_data = unsafe {
        crate::array::array_elements_ptr(rest_arr_ptr as *const ArrayHeader) as *const f64
    };
    let callback_value = unsafe { *rest_data.add(rest_len - 1) };
    let callback_handle = scope.root_nanbox_f64(callback_value);

    let original_arg_len = rest_len - 1;
    let mut original_args = js_array_alloc(original_arg_len as u32);
    for i in 0..original_arg_len {
        let v = unsafe { *rest_data.add(i) };
        original_args = js_array_push_f64(original_args, v);
    }
    let original_args_handle = scope.root_raw_mut_ptr(original_args);

    // #2917: Node's callbackified wrapper does NOT catch synchronous throws
    // from `original` — they propagate to the caller. Likewise, if `original`
    // returns a non-thenable, Node throws `TypeError` synchronously (it reaches
    // for `.then` on the result). Only genuine Promise fulfillment/rejection
    // routes through the callback. We therefore run the call WITHOUT a try
    // trap so any sync exception unwinds past us.
    let returned = unsafe {
        let arr = original_args_handle.get_raw_const_ptr::<ArrayHeader>();
        let data = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64;
        crate::closure::js_native_call_value(
            fn_handle.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(this_handle.get_nanbox_f64()),
            data,
            original_arg_len,
        )
    };
    // #9539: `returned` is a heap value that outlives two closure allocations,
    // an interned-key lookup and `js_assimilate_thenable` (which runs the
    // thenable's own `then`). Root it so every later read sees the current
    // address rather than a pre-collection one.
    let returned_handle = scope.root_nanbox_f64(returned);

    // Build the onFulfilled / onRejected closures (bound to the user callback).
    let fulfilled = js_closure_alloc(
        crate::fn_info!(callbackify_fulfilled_thunk, 1; with_declared(1)),
        1,
    );
    if fulfilled.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let fulfilled_handle = scope.root_raw_mut_ptr(fulfilled);
    js_closure_set_capture_f64(
        fulfilled_handle.get_raw_mut_ptr(),
        0,
        callback_handle.get_nanbox_f64(),
    );

    let rejected = js_closure_alloc(
        crate::fn_info!(callbackify_rejected_thunk, 1; with_declared(1)),
        1,
    );
    if rejected.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let rejected_handle = scope.root_raw_mut_ptr(rejected);
    js_closure_set_capture_f64(
        rejected_handle.get_raw_mut_ptr(),
        0,
        callback_handle.get_nanbox_f64(),
    );

    // Native Perry Promise → attach our handlers directly.
    let promise_ptr = promise_ptr_from_value(returned_handle.get_nanbox_f64());
    if !promise_ptr.is_null() {
        let promise_handle = scope.root_raw_mut_ptr(promise_ptr);
        js_promise_attach_handlers(
            promise_handle.get_raw_mut_ptr(),
            fulfilled_handle.get_raw_const_ptr::<ClosureHeader>() as ClosurePtr,
            rejected_handle.get_raw_const_ptr::<ClosureHeader>() as ClosurePtr,
        );
        return TAG_UNDEFINED_F64;
    }

    // Class-based thenable (e.g. a custom Promise subclass) → assimilate into a
    // real Promise wrapper, then attach.
    let assimilated = scope.root_nanbox_f64(crate::promise::js_assimilate_thenable(
        returned_handle.get_nanbox_f64(),
    ));
    let assimilated_ptr = promise_ptr_from_value(assimilated.get_nanbox_f64());
    if !assimilated_ptr.is_null() {
        let promise_handle = scope.root_raw_mut_ptr(assimilated_ptr);
        js_promise_attach_handlers(
            promise_handle.get_raw_mut_ptr(),
            fulfilled_handle.get_raw_const_ptr::<ClosureHeader>() as ClosurePtr,
            rejected_handle.get_raw_const_ptr::<ClosureHeader>() as ClosurePtr,
        );
        return TAG_UNDEFINED_F64;
    }

    // Object-literal thenable (`{ then(onF, onR) { … } }`) → its `.then` lives
    // as an own field, not a vtable method, so `js_assimilate_thenable` passes
    // it through unchanged. Probe for a callable `.then` field and invoke it
    // with the thenable as `this`, passing our fulfilled/rejected handlers.
    if let Some(then_fn) = callable_then_field(returned_handle.get_nanbox_f64()) {
        let then_handle = scope.root_nanbox_f64(then_fn);
        let on_fulfilled =
            nanbox_pointer(fulfilled_handle.get_raw_const_ptr::<ClosureHeader>() as *const u8);
        let on_rejected =
            nanbox_pointer(rejected_handle.get_raw_const_ptr::<ClosureHeader>() as *const u8);
        let args = [on_fulfilled, on_rejected];
        unsafe {
            crate::closure::native_call_value_this(
                then_handle.get_nanbox_f64(),
                crate::closure::JsThis::from_f64(returned_handle.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            );
        }
        return TAG_UNDEFINED_F64;
    }

    // Not a Promise or thenable — Node throws `TypeError` synchronously because
    // it attempts to call `.then` on the result.
    throw_callbackify_not_thenable(returned_handle.get_nanbox_f64());
}

/// Locate a callable own `then` field on a heap-object value (object-literal
/// thenable). Returns the closure value to invoke, or `None`.
fn callable_then_field(value: f64) -> Option<f64> {
    let bits = value.to_bits();
    if (bits & TAG_MASK) != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    // #7531: `value` is whatever `original` (the function passed to
    // `util.callbackify`) synchronously returned -- user code, so it can be
    // a Web Fetch / zlib / revocable-Proxy / common-registry handle id
    // smuggled under the same POINTER_TAG as a real heap object (e.g.
    // `callbackify(() => new Response())`). A bare magnitude floor
    // (`GC_HEADER_SIZE + 0x1000` = 0x1008) sits below every handle band, so it would let a
    // fetch handle (id 0x40000) through to an `addr - GC_HEADER_SIZE` deref: unmapped low
    // memory, SIGSEGV on Linux (masked on macOS by its ~2 TB heap floor).
    // `try_read_gc_header` classifies by band first and only then reads the
    // header.
    let Some(gc_header) = (unsafe { crate::value::addr_class::try_read_gc_header(addr) }) else {
        return None;
    };
    if crate::gc_type_is_not_object!(gc_header.obj_type) {
        return None;
    }
    // #9539: interning `"then"` allocates, so the receiver must be a root
    // across it — a raw local would be read back at its pre-collection address.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_raw_const_ptr(addr as *const crate::object::ObjectHeader);
    let key_handle = scope.root_string_ptr(js_string_from_bytes(b"then".as_ptr(), 4));
    let then_value = obj_handle.with_const_ptr::<crate::object::ObjectHeader, _>(|obj| {
        key_handle.with_const_ptr::<crate::StringHeader, _>(|key| {
            crate::object::js_object_get_field_by_name_f64(obj, key)
        })
    });
    if is_callable_closure(then_value) {
        Some(then_value)
    } else {
        None
    }
}

/// `TypeError` Node raises when the callbackified original returns a
/// non-thenable. Node's message reads `<expr>.then is not a function` (the
/// `<expr>` text varies by version); we use a stable, descriptive form.
fn throw_callbackify_not_thenable(value: f64) -> ! {
    let _ = value;
    throw_plain_type_error("The \"original\" function did not return a Promise");
}

extern "C" fn callbackify_fulfilled_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    if closure.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let callback_value = js_closure_get_capture_f64(closure, 0);
    let args = [TAG_NULL_F64, value];
    unsafe {
        crate::closure::js_native_call_value(
            callback_value,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        );
    }
    TAG_UNDEFINED_F64
}

extern "C" fn callbackify_rejected_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if closure.is_null() {
        return TAG_UNDEFINED_F64;
    }
    let callback_value = js_closure_get_capture_f64(closure, 0);
    call_callback_rejected(callback_value, reason);
    TAG_UNDEFINED_F64
}

fn call_callback_rejected(callback_value: f64, reason: f64) {
    let err = if crate::value::js_is_truthy(reason) == 0 {
        make_falsy_rejection_error(reason)
    } else {
        reason
    };
    let args = [err];
    unsafe {
        crate::closure::js_native_call_value(
            callback_value,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        );
    }
}

fn make_falsy_rejection_error(reason: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason_handle = scope.root_nanbox_f64(reason);

    let msg = js_string_from_bytes(
        b"Promise was rejected with falsy value".as_ptr(),
        b"Promise was rejected with falsy value".len() as u32,
    );
    let msg_handle = scope.root_string_ptr(msg);
    let error = crate::error::js_error_new_with_message(
        msg_handle.get_raw_const_ptr::<crate::StringHeader>() as *mut crate::StringHeader,
    );
    let error_handle = scope.root_raw_mut_ptr(error);

    let reason_key = js_string_from_bytes(b"reason".as_ptr(), b"reason".len() as u32);
    let reason_key_handle = scope.root_string_ptr(reason_key);
    crate::object::js_object_set_field_by_name(
        error_handle.get_raw_mut_ptr::<crate::error::ErrorHeader>()
            as *mut crate::object::ObjectHeader,
        reason_key_handle.get_raw_const_ptr::<crate::StringHeader>(),
        reason_handle.get_nanbox_f64(),
    );

    nanbox_pointer(error_handle.get_raw_const_ptr::<crate::error::ErrorHeader>() as *const u8)
}

#[cfg(test)]
mod callable_then_field_tests {
    use super::callable_then_field;
    use crate::value::{addr_class, POINTER_TAG};

    fn handle_boxed(addr: usize) -> f64 {
        f64::from_bits(POINTER_TAG | (addr as u64))
    }

    /// #7531: a bare magnitude floor (`GC_HEADER_SIZE + 0x1000` = 0x1008) sits below every
    /// handle band, so it would dereference `addr - GC_HEADER_SIZE` for each of these --
    /// unmapped low memory, SIGSEGV on Linux. `try_read_gc_header`, via
    /// `is_plausible_heap_addr`, rejects all of them by magnitude alone, without touching
    /// memory.
    #[test]
    fn old_floor_admitted_every_handle_band_the_new_predicate_rejects() {
        const OLD_FLOOR: usize = 0x1008;
        let probes = [
            (
                addr_class::COMMON_HANDLE_BAND_END,
                "common/fetch band boundary",
            ),
            (
                addr_class::FETCH_HANDLE_BAND_START,
                "fetch band start (new Response())",
            ),
            (
                addr_class::FETCH_HANDLE_BAND_END,
                "reserved fetch/proxy boundary",
            ),
            (addr_class::UI_STATE_ID_BAND_START, "ui state id band start"),
            (addr_class::HANDLE_BAND_MAX - 1, "last handle-band address"),
        ];
        for (addr, what) in probes {
            assert!(
                addr >= OLD_FLOOR,
                "{what} ({addr:#x}) is below the old floor -- pick a bigger probe"
            );
            assert!(
                unsafe { crate::value::addr_class::try_read_gc_header(addr) }.is_none(),
                "{what} ({addr:#x}) must be rejected by the new predicate"
            );
        }
    }

    /// Walks the same boundaries through the real, now-fixed function --
    /// reaching the assertion at all (no SIGSEGV) is half the test, in the
    /// style of #7530's `fetch_subclass_probe_rejects_every_handle_band_
    /// without_dereferencing`.
    #[test]
    fn callable_then_field_rejects_every_handle_band_without_dereferencing() {
        let probes = [
            addr_class::COMMON_HANDLE_BAND_END,
            addr_class::FETCH_HANDLE_BAND_START,
            addr_class::FETCH_HANDLE_BAND_START + 1,
            addr_class::FETCH_HANDLE_BAND_END,
            addr_class::UI_STATE_ID_BAND_START,
            addr_class::HANDLE_BAND_MAX - 1,
        ];
        for addr in probes {
            assert!(
                callable_then_field(handle_boxed(addr)).is_none(),
                "{addr:#x} must not probe as a thenable"
            );
        }
    }
}
