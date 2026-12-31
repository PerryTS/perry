//! Spec-compliant `Promise.all` / `Promise.allSettled` / `Promise.race` /
//! `Promise.any` (ECMA-262 27.2.4.1–27.2.4.x).
//!
//! Unlike the simplified native path in `combinators.rs`, this implementation
//! follows the observable algorithm:
//!
//!   * `NewPromiseCapability(C)` — constructs `new C(executor)` with the
//!     `GetCapabilitiesExecutor` "called twice / not callable" `TypeError`s and
//!     the `IsConstructor(C)` guard.
//!   * `GetPromiseResolve(C)` — reads `C.resolve` once and requires it callable.
//!   * Per element: `nextPromise = Call(promiseResolve, C, «next»)`, then
//!     `Invoke(nextPromise, "then", «resolveElement, reject»)` with REAL
//!     resolve-element closures carrying the `[[AlreadyCalled]]`, `[[Index]]`,
//!     `[[Values]]`, `[[Capability]]`, `[[RemainingElements]]` slots.
//!
//! These observable steps are required by test262 (`built-ins/Promise/all/*`,
//! `allSettled/*`, `race/*`, `any/*`) — the per-element `this.resolve`
//! invocations, the `.then` invocations, and the resolve-element call counts
//! are all asserted.

use super::combinators::{CombinatorItems, combinator_catch_js, combinator_items_caught};
use super::*;
use crate::array::{
    js_array_alloc, js_array_get_f64, js_array_set_f64, private_slot, set_private_number,
};
use crate::closure::{js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64};
use crate::value::{JSValue, js_nanbox_pointer};

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

#[inline]
fn undef() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

#[inline]
fn is_undef(v: f64) -> bool {
    v.to_bits() == TAG_UNDEFINED
}

/// NaN-box a possibly-null raw heap pointer so it can be parked in a
/// `RuntimeHandleScope` (#7497). NaN-boxed rather than `root_raw_*_ptr` so
/// `scripts/check/raw_handle_debt.py` stays where it is — the round trip through
/// `get_nanbox_f64` is the RE-READ, which is the whole point: no call site below
/// may keep a pre-collection address nameable.
#[inline]
fn boxed_ptr<T>(p: *mut T) -> f64 {
    if p.is_null() {
        undef()
    } else {
        js_nanbox_pointer(p as i64)
    }
}

/// Inverse of [`boxed_ptr`]. `undefined` decodes back to null.
#[inline]
fn unboxed_ptr<T>(v: f64) -> *mut T {
    if is_undef(v) {
        std::ptr::null_mut()
    } else {
        crate::value::js_nanbox_get_pointer(v) as *mut T
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CombinatorKind {
    All,
    AllSettled,
    Race,
    Any,
}

/// A spec `PromiseCapability` record: the constructed promise plus its
/// resolving functions, all as NaN-boxed JS values.
pub(super) struct Capability {
    pub(super) promise: f64,
    pub(super) resolve: f64,
    pub(super) reject: f64,
}

// ---------------------------------------------------------------------------
// Arity registration so closures invoked with fewer args than declared pad the
// missing slots with `undefined` (rather than reading uninitialised registers).
//
// #10521: it also carries the functions' spec-visible facts by KIND. Each is
// an anonymous built-in non-constructor whose `length` is that arity
// (GetCapabilitiesExecutor 2, every element function 1), so no closure needs
// a per-instance `length` or non-constructable entry.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// TypeError helpers
// ---------------------------------------------------------------------------

fn throw_type_error(msg: &str) -> ! {
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s));
}

fn type_error_value(msg: &str) -> f64 {
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let err = crate::error::js_typeerror_new(s);
    f64::from_bits(JSValue::pointer(err as *const u8).bits())
}

/// Spec `IsCallable` for our purposes — a JS function value.
fn is_callable(value: f64) -> bool {
    // Tag-safe: the capability storage can hold ARBITRARY user values (numbers,
    // strings, objects passed to a user `executor(resolve, reject)`), so we must
    // not hand a bare number to `is_closure_ptr` (which dereferences the payload
    // at `ptr+12`). Two callable encodings exist:
    //   * NaN-boxed POINTER_TAG closures (user functions, our reified statics).
    //   * RAW pointer-bits closures — `js_promise_new_with_executor` passes the
    //     native resolve/reject as `f64::from_bits(closure_ptr)`, i.e. the bits
    //     ARE a heap address, outside the NaN range.
    // A finite JS number's bits-as-address always lands at/above 2^48 (the
    // exponent/sign bits are set), so an upper bound on the candidate address
    // cleanly separates real heap pointers from numbers.
    const HEAP_ADDR_CEILING: u64 = 0x0001_0000_0000_0000; // 2^48
    let bits = value.to_bits();
    let tag = bits & crate::value::TAG_MASK;
    let raw = if tag == crate::value::POINTER_TAG {
        (bits & crate::value::POINTER_MASK) as usize
    } else if bits < HEAP_ADDR_CEILING {
        bits as usize
    } else {
        return false;
    };
    if (raw as u64) >= HEAP_ADDR_CEILING {
        return false;
    }
    let is_function =
        !crate::value::addr_class::is_handle_band(raw) && crate::closure::is_closure_ptr(raw);
    is_function
        || (crate::proxy_hooks::proxy_is_proxy(value) == 1
            && crate::proxy_hooks::proxy_wraps_callable(value))
}

// ---------------------------------------------------------------------------
// NewPromiseCapability(C)
// ---------------------------------------------------------------------------

/// `capability_executor_fn`'s info: the anonymous built-in `GetCapabilitiesExecutor`
/// function — declared 2, no `[[Construct]]` (#10521).
static CAPABILITY_EXECUTOR_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        capability_executor_fn as crate::codegen_abi::JsBody2<crate::closure::ClosureHeader>,
    )
    .with_declared(2)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

/// `GetCapabilitiesExecutor` function. Captures the 2-slot capability storage
/// array (slot0 = resolve, slot1 = reject, both init `undefined`). Throws a
/// TypeError if either slot is already set (executor called twice).
extern "C" fn capability_executor_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    resolve: f64,
    reject: f64,
) -> f64 {
    let storage = crate::closure::closure_capture_ref(closure, 0) as *mut crate::array::ArrayHeader;
    if storage.is_null() {
        return undef();
    }
    let cur_resolve = js_array_get_f64(storage, 0);
    if !is_undef(cur_resolve) {
        throw_type_error("Promise resolve or reject function is not callable");
    }
    let cur_reject = js_array_get_f64(storage, 1);
    if !is_undef(cur_reject) {
        throw_type_error("Promise resolve or reject function is not callable");
    }
    js_array_set_f64(storage, 0, resolve);
    js_array_set_f64(storage, 1, reject);
    undef()
}

/// `NewPromiseCapability(C)`. Throws (via `js_throw`) on the `IsConstructor`
/// failure, the executor "already called" failure (propagated from the
/// constructor), and the post-construct "resolve/reject not callable" failure.
pub(super) fn new_promise_capability(c: f64) -> Capability {
    super::api_hooks::NEW_CAPABILITY.installed()(c)
}

pub(super) fn installed_promise_capability(c: f64) -> Capability {
    // #7497: `is_default_promise_constructor` performs a `globalThis.Promise`
    // lookup that allocates its key, and both paths below allocate repeatedly
    // while holding the values they are about to return. Root `c` for the whole
    // helper and re-read every address at its point of use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor_h = scope.root_nanbox_f64(c);

    if !crate::object::js_value_is_constructor(ctor_h.get_nanbox_f64()) {
        throw_type_error("Promise.all called on non-constructor");
    }

    // Fast path: the intrinsic `Promise` constructor. Build a native capability
    // directly (the generic construct path does not model `new Promise`).
    // A subclass that only runs `Promise` differs in the object around it.
    let subclass = !use_standalone_default_fast_path(ctor_h.get_nanbox_f64());
    if !subclass || super::subclass::makes_plain_instances(ctor_h.get_nanbox_f64()) {
        let promise_h = scope.root_nanbox_f64(boxed_ptr(js_promise_new()));
        // `make_resolving_functions` allocates two closures,
        // and their `length` 1 comes with the function kind (#10521).
        let (resolve, reject) =
            super::combinators::make_resolving_functions(unboxed_ptr(promise_h.get_nanbox_f64()));
        let resolve_h = scope.root_nanbox_f64(boxed_ptr(resolve));
        let reject_h = scope.root_nanbox_f64(boxed_ptr(reject));
        if subclass {
            promise_h.set_nanbox_f64(super::subclass::instance_over(
                ctor_h.get_nanbox_f64(),
                unboxed_ptr(promise_h.get_nanbox_f64()),
            ));
        }
        return Capability {
            promise: promise_h.get_nanbox_f64(),
            resolve: resolve_h.get_nanbox_f64(),
            reject: reject_h.get_nanbox_f64(),
        };
    }

    // Generic path: `new C(executor)`.
    let storage = js_array_alloc(2);
    unsafe {
        (*storage).length = 2;
    }
    js_array_set_f64(storage, 0, undef());
    js_array_set_f64(storage, 1, undef());
    let storage_h = scope.root_nanbox_f64(boxed_ptr(storage));

    let executor_h =
        scope.root_nanbox_f64(boxed_ptr(js_closure_alloc(&CAPABILITY_EXECUTOR_FN_INFO, 1)));
    crate::closure::closure_set_capture_ref(
        unboxed_ptr(executor_h.get_nanbox_f64()),
        0,
        unboxed_ptr::<u8>(storage_h.get_nanbox_f64()) as i64,
    );

    let args = [executor_h.get_nanbox_f64()];
    // Any exception thrown by the constructor (including the executor's
    // "called twice" TypeError) propagates as a real throw — correct for the
    // `? NewPromiseCapability(C)` step in Promise.all.
    let promise = unsafe {
        crate::object::js_new_function_construct(ctor_h.get_nanbox_f64(), args.as_ptr(), args.len())
    };
    let promise_h = scope.root_nanbox_f64(promise);

    // `storage` is re-read here: the user constructor above ran arbitrary JS.
    let storage = unboxed_ptr(storage_h.get_nanbox_f64());
    let resolve = js_array_get_f64(storage, 0);
    let reject = js_array_get_f64(storage, 1);
    if !is_callable(resolve) || !is_callable(reject) {
        throw_type_error("Promise resolve or reject function is not callable");
    }

    Capability {
        promise: promise_h.get_nanbox_f64(),
        resolve,
        reject,
    }
}

/// A native realm builds its capabilities by actual construction, which keeps
/// the creation-realm prototype and the executor/notification order.
fn use_standalone_default_fast_path(c: f64) -> bool {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return false;
    }
    is_default_promise_constructor(c)
}

pub(super) fn is_default_promise_constructor(c: f64) -> bool {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return crate::object::global_this::host_promise_intrinsics::is_constructor(c);
    }
    let promise_ctor = crate::object::builtin_constructor_value("Promise");
    !is_undef(promise_ctor) && promise_ctor.to_bits() == c.to_bits()
}

pub(crate) fn is_callable_value(value: f64) -> bool {
    is_callable(value)
}

// ---------------------------------------------------------------------------
// GetPromiseResolve(C) + Call/Invoke helpers
// ---------------------------------------------------------------------------

/// `GetPromiseResolve(C)` = `? Get(C, "resolve")`, require callable. Returns the
/// `resolve` function value on success, or `Err(thrown)` (a TypeError or the
/// getter's own throw) to be funnelled through `IfAbruptRejectPromise`.
fn get_promise_resolve(c: f64) -> Result<f64, f64> {
    let resolve = combinator_catch_js(|| unsafe {
        crate::value::js_dynamic_object_get_property(c, b"resolve".as_ptr() as *const i8, 7)
    })?;
    if !is_callable(resolve) {
        return Err(type_error_value("Promise.resolve is not a function"));
    }
    Ok(resolve)
}

/// `Call(func, thisArg, args)` catching exceptions into `Err`.
fn call_with_this(func: f64, this_arg: f64, args: &[f64]) -> Result<f64, crate::exception::Caught> {
    let (ptr, len) = if args.is_empty() {
        (std::ptr::null(), 0)
    } else {
        (args.as_ptr(), args.len())
    };
    let this = crate::closure::JsThis::from_f64(this_arg);
    crate::exception::catch_thrown(|| unsafe {
        crate::promise::host_calls::call_value_this(func, this, ptr, len)
    })
}

/// `Invoke(obj, "then", args)` catching exceptions into `Err`.
fn invoke_then(obj: f64, args: &[f64]) -> Result<f64, f64> {
    let (ptr, len) = if args.is_empty() {
        (std::ptr::null(), 0)
    } else {
        (args.as_ptr(), args.len())
    };
    combinator_catch_js(|| unsafe {
        crate::promise::host_calls::call_method(obj, b"then".as_ptr() as *const i8, 4, ptr, len)
    })
}

// ---------------------------------------------------------------------------
// Resolve-element closures
// ---------------------------------------------------------------------------
//
// Shared capture layout for the per-element functions:
//   slot 0: already_called guard array ([0] = 0/1)   (per element)
//   slot 1: index (f64)
//   slot 2: values/errors array (shared)
//   slot 3: remaining-count state array ([0] = count) (shared)
//   slot 4: capability resolve (f64) (shared)
//   slot 5: capability reject (f64) (shared)   [allSettled/any use one of these]

#[inline]
fn take_already_called(guard: *mut crate::array::ArrayHeader) -> bool {
    if guard.is_null() {
        return false;
    }
    // SAFETY: the guard `new_guard` made; only the element functions name it.
    unsafe {
        if private_slot(guard, 0) != 0.0 {
            return false;
        }
        set_private_number(guard, 0, 1.0);
    }
    true
}

#[inline]
fn build_element_closure(
    info: *const crate::closure::JsFunctionInfo,
    guard: *mut crate::array::ArrayHeader,
    index: u32,
    values: *mut crate::array::ArrayHeader,
    state: *mut crate::array::ArrayHeader,
    cap_resolve: f64,
    cap_reject: f64,
) -> *mut crate::closure::ClosureHeader {
    // #7497: `js_closure_alloc` allocates, and every one of the five GC values
    // handed in has to be STORED at its post-collection address afterwards.
    // Pre-fix, all five were read at the call site, held in argument registers
    // across the allocation, and then written into the capture slots — so a
    // copying minor here published from-space addresses into a closure the
    // collector will happily keep rewriting from that point on.
    let scope = crate::gc::RuntimeHandleScope::new();
    let guard_h = scope.root_nanbox_f64(boxed_ptr(guard));
    let values_h = scope.root_nanbox_f64(boxed_ptr(values));
    let state_h = scope.root_nanbox_f64(boxed_ptr(state));
    let cap_resolve_h = scope.root_nanbox_f64(cap_resolve);
    let cap_reject_h = scope.root_nanbox_f64(cap_reject);

    let closure_h = scope.root_nanbox_f64(boxed_ptr(js_closure_alloc(info, 6)));
    let c: *mut crate::closure::ClosureHeader = unboxed_ptr(closure_h.get_nanbox_f64());
    crate::closure::closure_set_capture_ref(
        c,
        0,
        unboxed_ptr::<u8>(guard_h.get_nanbox_f64()) as i64,
    );
    js_closure_set_capture_f64(c, 1, index as f64);
    crate::closure::closure_set_capture_ref(
        c,
        2,
        unboxed_ptr::<u8>(values_h.get_nanbox_f64()) as i64,
    );
    crate::closure::closure_set_capture_ref(
        c,
        3,
        unboxed_ptr::<u8>(state_h.get_nanbox_f64()) as i64,
    );
    js_closure_set_capture_f64(c, 4, cap_resolve_h.get_nanbox_f64());
    js_closure_set_capture_f64(c, 5, cap_reject_h.get_nanbox_f64());
    // Spec: the resolve/reject element functions are anonymous built-in
    // functions with `length` 1 and are NOT constructors, so
    // `new resolveElement()` throws. Both facts come with the body's static
    // info (#10521), not a per-element entry.
    unboxed_ptr(closure_h.get_nanbox_f64())
}

/// Add `by` to the shared remaining-count and return the new count.
#[inline]
fn add_remaining(state: *mut crate::array::ArrayHeader, by: f64) -> f64 {
    // SAFETY: the call's own state array, made by `perform`; no program value
    // names it. Every caller holds its current address.
    unsafe {
        let remaining = private_slot(state, 0) + by;
        set_private_number(state, 0, remaining);
        remaining
    }
}

/// Decrement the shared remaining-count; return true if it just hit zero.
#[inline]
fn dec_remaining(state: *mut crate::array::ArrayHeader) -> bool {
    add_remaining(state, -1.0) == 0.0
}

/// `all_resolve_element_fn`'s info: an anonymous built-in element function —
/// declared 1, no `[[Construct]]` (#10521).
static ALL_RESOLVE_ELEMENT_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        all_resolve_element_fn as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    )
    .with_declared(1)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

/// Promise.all Resolve Element Function.
extern "C" fn all_resolve_element_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let guard = crate::closure::closure_capture_ref(closure, 0) as *mut crate::array::ArrayHeader;
    if !take_already_called(guard) {
        return undef();
    }
    let index = js_closure_get_capture_f64(closure, 1) as u32;
    let values = crate::closure::closure_capture_ref(closure, 2) as *mut crate::array::ArrayHeader;
    let state = crate::closure::closure_capture_ref(closure, 3) as *mut crate::array::ArrayHeader;
    let cap_resolve = js_closure_get_capture_f64(closure, 4);

    js_array_set_f64(values, index, value);
    if dec_remaining(state) {
        let arr = js_nanbox_pointer(values as i64);
        let _ = call_with_this(cap_resolve, undef(), &[arr]);
    }
    undef()
}

/// `settled_fulfill_element_fn`'s info: an anonymous built-in element function —
/// declared 1, no `[[Construct]]` (#10521).
static SETTLED_FULFILL_ELEMENT_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        settled_fulfill_element_fn as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    )
    .with_declared(1)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

/// Promise.allSettled Resolve Element Function → `{status:"fulfilled", value}`.
extern "C" fn settled_fulfill_element_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    settled_element(closure, value, true)
}

/// `settled_reject_element_fn`'s info: an anonymous built-in element function —
/// declared 1, no `[[Construct]]` (#10521).
static SETTLED_REJECT_ELEMENT_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        settled_reject_element_fn as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    )
    .with_declared(1)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

/// Promise.allSettled Reject Element Function → `{status:"rejected", reason}`.
extern "C" fn settled_reject_element_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    settled_element(closure, reason, false)
}

/// Shared body of the two `Promise.allSettled` element functions.
///
/// #7497: `build_settled_{fulfilled,rejected}` allocates an object AND a string,
/// so the shared arrays and the capability function cannot be carried across it
/// in registers — they are re-read from the closure's capture slots afterwards
/// (the collector rewrites those; a register copy it cannot see).
fn settled_element(
    closure: *const crate::closure::ClosureHeader,
    value: f64,
    fulfilled: bool,
) -> f64 {
    let guard = crate::closure::closure_capture_ref(closure, 0) as *mut crate::array::ArrayHeader;
    if !take_already_called(guard) {
        return undef();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_h = scope.root_nanbox_f64(boxed_ptr(closure as *mut crate::closure::ClosureHeader));
    let value_h = scope.root_nanbox_f64(value);
    let index = js_closure_get_capture_f64(closure, 1) as u32;

    let record = if fulfilled {
        build_settled_fulfilled(value_h.get_nanbox_f64())
    } else {
        build_settled_rejected(value_h.get_nanbox_f64())
    };
    let record_h = scope.root_nanbox_f64(record);

    let closure: *const crate::closure::ClosureHeader =
        unboxed_ptr(closure_h.get_nanbox_f64()) as *const _;
    let values = crate::closure::closure_capture_ref(closure, 2) as *mut crate::array::ArrayHeader;
    let state = crate::closure::closure_capture_ref(closure, 3) as *mut crate::array::ArrayHeader;
    let cap_resolve = js_closure_get_capture_f64(closure, 4);

    js_array_set_f64(values, index, record_h.get_nanbox_f64());
    if dec_remaining(state) {
        let _ = call_with_this(cap_resolve, undef(), &[boxed_ptr(values)]);
    }
    undef()
}

/// `any_reject_element_fn`'s info: an anonymous built-in element function —
/// declared 1, no `[[Construct]]` (#10521).
static ANY_REJECT_ELEMENT_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        any_reject_element_fn as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    )
    .with_declared(1)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

/// Promise.any Reject Element Function → collect into errors array; reject with
/// AggregateError once all reject.
extern "C" fn any_reject_element_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let guard = crate::closure::closure_capture_ref(closure, 0) as *mut crate::array::ArrayHeader;
    if !take_already_called(guard) {
        return undef();
    }
    let index = js_closure_get_capture_f64(closure, 1) as u32;
    let errors = crate::closure::closure_capture_ref(closure, 2) as *mut crate::array::ArrayHeader;
    let state = crate::closure::closure_capture_ref(closure, 3) as *mut crate::array::ArrayHeader;

    js_array_set_f64(errors, index, reason);
    if dec_remaining(state) {
        // #7497: the message allocates; `errors` is the AggregateError's own
        // payload and `cap_reject` is what we are about to call, so both are
        // read from the capture slots AFTER it.
        let scope = crate::gc::RuntimeHandleScope::new();
        let closure_h =
            scope.root_nanbox_f64(boxed_ptr(closure as *mut crate::closure::ClosureHeader));
        let msg = crate::string::js_string_from_bytes(b"All promises were rejected".as_ptr(), 26);
        let closure: *const crate::closure::ClosureHeader =
            unboxed_ptr(closure_h.get_nanbox_f64()) as *const _;
        let errors =
            crate::closure::closure_capture_ref(closure, 2) as *mut crate::array::ArrayHeader;
        let cap_reject = js_closure_get_capture_f64(closure, 5);
        let agg_v = boxed_ptr(crate::error::js_aggregateerror_new(errors, msg));
        let _ = call_with_this(cap_reject, undef(), &[agg_v]);
    }
    undef()
}

fn build_settled_fulfilled(value: f64) -> f64 {
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_F470_0);
    obj.set(1, JSValue::from_bits(value.to_bits()));
    let status = crate::string::js_string_from_bytes(b"fulfilled".as_ptr(), 9);
    obj.set(
        0,
        JSValue::from_bits(crate::value::js_nanbox_string(status as i64).to_bits()),
    );
    crate::value::js_nanbox_pointer(obj.finish() as i64)
}

fn build_settled_rejected(reason: f64) -> f64 {
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_F471_0);
    obj.set(1, JSValue::from_bits(reason.to_bits()));
    let status = crate::string::js_string_from_bytes(b"rejected".as_ptr(), 8);
    obj.set(
        0,
        JSValue::from_bits(crate::value::js_nanbox_string(status as i64).to_bits()),
    );
    crate::value::js_nanbox_pointer(obj.finish() as i64)
}

// ---------------------------------------------------------------------------
// PerformPromise{All,AllSettled,Race,Any}
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// #7911: `Promise.all` per-element fast arm.
//
// The two per-element steps the spec makes observable — `Call(promiseResolve,
// C, «next»)` and `Invoke(nextPromise, "then", …)` — are BOTH inert when the
// combinator is running on the intrinsic `Promise` with the intrinsic
// `Promise.resolve`, and the element resolves to a native promise carrying no
// own `then` / `constructor` expando. `fast_element_ok` states that condition;
// see `docs`/`changelog.d` for the enumerated observables. The fast arm calls
// the SAME two runtime primitives the slow arm reaches through the dispatch
// towers, so the resulting microtask job graph is identical:
//
//   Call(%Promise.resolve%, %Promise%, «next») == js_promise_resolved(next)
//        (`js_promise_resolve_spec`'s own `is_default_promise_constructor` arm)
//   Invoke(p, "then", «onFul, onRej»)          == js_promise_then(p, …)
//        (`native_call_method/primitive_methods.rs`'s intrinsic then arm)
//
// with one deliberate difference: the intrinsic-only arm attaches a compact
// `PromiseAllState` rather than allocating the resolve-element closure, its
// `[[AlreadyCalled]]` record, and the chained promise that
// `Promise.prototype.then` would return. A native Promise settles once, and
// `Promise.all` discards the chained promise, so none is observable after the
// guard excludes `v8.promiseHooks` / `async_hooks` lifecycle callbacks.

// A test-only tally of how many elements actually took the fast arm. A test
// that only asserts "nothing broke" cannot tell a working fast path from a
// dead one — CLAUDE.md's "a gate must assert its subject was live".
#[cfg(test)]
crate::perry_thread_local! {
    pub(super) static FAST_ARM_ELEMENTS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[inline]
fn note_fast_arm_element(taken: bool) {
    #[cfg(test)]
    if taken {
        FAST_ARM_ELEMENTS.with(|c| c.set(c.get() + 1));
    }
    let _ = taken;
}

/// True iff `resolve_fn` is the intrinsic `Promise.resolve` — i.e. the reified
/// `promise_resolve_static` thunk, not a user replacement. Compares the
/// CLOSURE'S FUNCTION POINTER, not the closure object: `Get(Promise,
/// "resolve")` may hand back a freshly reified closure each read, so object
/// identity is not stable, but the underlying thunk is.
fn is_intrinsic_promise_resolve(resolve_fn: f64) -> bool {
    let Some((intrinsic, _, _, _)) = crate::object::promise_static_function_spec("resolve") else {
        return false;
    };
    let bits = resolve_fn.to_bits();
    if (bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return false;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if crate::value::addr_class::is_handle_band(raw) || !crate::closure::is_closure_ptr(raw) {
        return false;
    }
    unsafe { (*(raw as *const crate::closure::ClosureHeader)).code() == intrinsic }
}

/// True while any promise-lifecycle observer is installed. Re-checked per
/// element because the loop runs user JS (a thenable's `then` getter) between
/// elements and `v8.promiseHooks` can be armed from it.
#[inline]
fn promise_lifecycle_observed() -> bool {
    crate::v8::promise_hooks_active() || crate::async_hook_slots::promise_hooks_active()
}

/// The element's resolved promise, when it is a plain native `Promise` whose
/// `then` would dispatch to the intrinsic `Promise.prototype.then`. Mirrors the
/// own-property tests in `native_call_method/primitive_methods.rs`: an own
/// `then` is a user override that must be invoked, and an own `constructor`
/// sends `then` through `SpeciesConstructor` (a user-observable read).
fn attachable_native_promise(value: f64) -> Option<*mut Promise> {
    if crate::promise::js_value_is_promise(value) == 0 {
        return None;
    }
    let p: *mut Promise = unboxed_ptr(value);
    if p.is_null() {
        return None;
    }
    let addr = p as usize;
    if crate::promise::promise_has_own_property(addr, "then")
        || crate::promise::promise_has_own_constructor(addr)
    {
        return None;
    }
    Some(p)
}

/// The element itself when it is a native Promise cell that carries no
/// per-object metadata. `meta` is where every own property, accessor
/// descriptor and recorded prototype of a Promise cell lives, so null proves
/// the element has no own `then`/`constructor` and no prototype override. Its
/// `then`/`constructor` therefore resolve exactly as the intrinsic Promise
/// ones do, which is what `js_promise_resolved` (returns the element itself)
/// and `attachable_native_promise` (accepts it) each re-derive with keyed
/// lookups. Pure header read, no allocation, runs no JS.
fn plain_native_promise(value: f64) -> Option<*mut Promise> {
    if crate::promise::js_value_is_promise(value) == 0 {
        return None;
    }
    let p: *mut Promise = unboxed_ptr(value);
    if p.is_null() || unsafe { !crate::object::cell_meta::promise_cell_meta(p).is_null() } {
        return None;
    }
    Some(p)
}

/// A capability resolving function as a raw `ClosurePtr`, or `None` if it is
/// not a plain closure (a user constructor's capability can hold anything).
fn as_closure_ptr(value: f64) -> Option<crate::promise::ClosurePtr> {
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if crate::value::addr_class::is_handle_band(raw) || !crate::closure::is_closure_ptr(raw) {
        return None;
    }
    Some(raw as crate::promise::ClosurePtr)
}

/// Where `perform` takes each value from.
enum Items {
    /// The listed values ([`CombinatorItems::Listed`]).
    Listed(*mut crate::array::ArrayHeader),
    /// An iterator record: the iterator and the `next` method GetIterator
    /// read. Each value is stepped after the previous value's steps ran.
    Record { iter: f64, next: f64 },
}

/// Run the per-element loop. `cap` is the result capability, `promise_resolve`
/// the `C.resolve` function, `items` the source of iterated values.
/// Returns `Ok(())` on success or `Err(thrown)` for `IfAbruptRejectPromise`;
/// a throw from a value's steps closes an iterator record first.
fn perform(
    kind: CombinatorKind,
    c: f64,
    cap: &Capability,
    promise_resolve: f64,
    items: Items,
) -> Result<(), f64> {
    // #7497: this loop runs USER JS twice per element — `Call(promiseResolve, C,
    // «next»)` and `Invoke(nextPromise, "then", …)` — and allocates a guard array
    // plus one or two closures in between. Pre-fix, the shared `state` and
    // `values` arrays, the `elements` snapshot, the two capability functions and
    // the constructor were all bare Rust locals held across every one of those
    // calls. Root them; re-read every address at its point of use. The
    // per-element handles live in a scope INSIDE the loop so a 50 000-element
    // combinator does not push 50 000 entries onto the handle stack.
    let scope = crate::gc::RuntimeHandleScope::new();
    let (elements_h, record) = match items {
        Items::Listed(elements) => (scope.root_nanbox_f64(boxed_ptr(elements)), None),
        Items::Record { iter, next } => (
            scope.root_nanbox_f64(undef()),
            Some((scope.root_nanbox_f64(iter), scope.root_nanbox_f64(next))),
        ),
    };
    let ctor_h = scope.root_nanbox_f64(c);
    let resolve_fn_h = scope.root_nanbox_f64(promise_resolve);
    let cap_promise_h = scope.root_nanbox_f64(cap.promise);
    let cap_resolve_h = scope.root_nanbox_f64(cap.resolve);
    let cap_reject_h = scope.root_nanbox_f64(cap.reject);

    // A record's values are counted as they are stepped; `values` grows with
    // them.
    let count = match record {
        Some(_) => 0,
        None => unsafe {
            (*unboxed_ptr::<crate::array::ArrayHeader>(elements_h.get_nanbox_f64())).length
        },
    };

    // Shared state: remaining-count (init 1, spec's remainingElementsCount).
    // The intrinsic Promise.all state uses slot 1 as its rejection latch and
    // slot 2 for the values array, so an element reaction held in the
    // element's slot names the whole call through this one array (`all_slot`).
    // Other combinators retain the single spec remaining-count slot.
    let state_slots = if kind == CombinatorKind::All {
        super::all_slot::STATE_LEN
    } else {
        1
    };
    let state = js_array_alloc(state_slots);
    unsafe {
        (*state).length = state_slots;
    }
    js_array_set_f64(state, 0, 1.0);
    if kind == CombinatorKind::All {
        js_array_set_f64(state, 1, 0.0);
    }
    // Rooted BEFORE the `values` allocation below, which can collect.
    let state_h = scope.root_nanbox_f64(boxed_ptr(state));

    // Shared values/errors array (not used by Race).
    let values_h = if kind == CombinatorKind::Race {
        scope.root_nanbox_f64(undef())
    } else {
        let v_h = scope.root_nanbox_f64(boxed_ptr(crate::array::undefined_array(count)));
        if kind == CombinatorKind::All {
            js_array_set_f64(
                unboxed_ptr(state_h.get_nanbox_f64()),
                super::all_slot::STATE_VALUES,
                v_h.get_nanbox_f64(),
            );
        }
        v_h
    };
    let state_ptr = || -> *mut crate::array::ArrayHeader { unboxed_ptr(state_h.get_nanbox_f64()) };
    let values_ptr =
        || -> *mut crate::array::ArrayHeader { unboxed_ptr(values_h.get_nanbox_f64()) };

    // #7911: hoisted half of the fast-arm guard. Both operands are read ONCE by
    // the spec (`C` is the captured `this`, `promiseResolve` the single
    // `Get(C, "resolve")` in `run_combinator`), so hoisting is not just an
    // optimisation — re-reading `globalThis.Promise` per element would be the
    // less faithful thing to do.
    let fast_arm = kind == CombinatorKind::All
        && use_standalone_default_fast_path(ctor_h.get_nanbox_f64())
        && is_intrinsic_promise_resolve(resolve_fn_h.get_nanbox_f64());
    // Only a BOOLEAN is hoisted. The capability's reject function is a GC
    // object; caching its raw address across the per-element loop (which
    // allocates a guard array and a closure every iteration, and runs user JS)
    // is the #7184/#7497 defect shape verbatim. The address is re-read from
    // `cap_reject_h` at each point of use.
    let cap_reject_is_closure = fast_arm && as_closure_ptr(cap_reject_h.get_nanbox_f64()).is_some();

    let mut i = 0u32;
    loop {
        let iter = crate::gc::RuntimeHandleScope::new();
        let next = match &record {
            None if i >= count => break,
            // SAFETY: the rooted list's current address.
            None => unsafe {
                crate::array::listed_element(unboxed_ptr(elements_h.get_nanbox_f64()), i)
            },
            // IteratorStepValue: a throw sets [[Done]], so it rejects without
            // IteratorClose.
            Some((iter_h, next_h)) => match crate::exception::catch_js_throw(|| {
                crate::collection_iter::iterator_next_value(
                    iter_h.get_nanbox_f64(),
                    next_h.get_nanbox_f64(),
                )
            })? {
                None => break,
                Some(value) => {
                    let value_h = iter.root_nanbox_f64(value);
                    if kind != CombinatorKind::Race {
                        let grown = crate::array::js_array_push_f64(values_ptr(), undef());
                        values_h.set_nanbox_f64(boxed_ptr(grown));
                    }
                    value_h.get_nanbox_f64()
                }
            },
        };
        let step = (|| -> Result<(), f64> {
            // nextPromise = ? Call(promiseResolve, C, «next»)
            //
            // #7911 fast arm: with C = %Promise% and the intrinsic `Promise.resolve`
            // this call is `js_promise_resolved(next)` verbatim — see
            // `js_promise_resolve_spec`'s `is_default_promise_constructor` branch.
            // The `combinator_catch_js` frame is kept because thenable assimilation
            // reads `Get(next, "then")`, whose getter may throw and must funnel
            // through IfAbruptRejectPromise exactly as the generic call does.
            let element_fast = cap_reject_is_closure && !promise_lifecycle_observed();
            // A plain native promise needs neither the catch frame (no getter can
            // run) nor the constructor/`then` probes; see `plain_native_promise`.
            let plain = if element_fast {
                plain_native_promise(next)
            } else {
                None
            };
            let next_promise = if plain.is_some() {
                next
            } else if element_fast {
                let next_h = iter.root_nanbox_f64(next);
                combinator_catch_js(|| {
                    let p = crate::promise::js_promise_resolved(next_h.get_nanbox_f64());
                    boxed_ptr(p)
                })?
            } else {
                call_with_this(
                    resolve_fn_h.get_nanbox_f64(),
                    ctor_h.get_nanbox_f64(),
                    &[next],
                )
                .map_err(|error| error.value())?
            };
            let next_promise_h = iter.root_nanbox_f64(next_promise);

            match kind {
                CombinatorKind::All => {
                    add_remaining(state_ptr(), 1.0);

                    // `attachable_native_promise` is tested after
                    // `js_promise_resolved`: that call may return the element
                    // itself, so the expandos that make `Invoke` observable belong
                    // to the resolved promise rather than the raw input.
                    let direct = if plain.is_some() {
                        // No JS ran since `plain` was proved, so the observers
                        // checked there are unchanged and the element is still the
                        // same cell (re-read from its handle).
                        Some(unboxed_ptr(next_promise_h.get_nanbox_f64()))
                    } else if element_fast && !promise_lifecycle_observed() {
                        attachable_native_promise(next_promise_h.get_nanbox_f64())
                    } else {
                        None
                    };

                    if let Some(promise) = direct {
                        // Re-read every pointer from a live handle after the
                        // expandos probe above, the last operation that can
                        // allocate. The keyed table / Task queue becomes their GC
                        // root before this function does any more runtime work.
                        super::combinators::attach_promise_all_state(
                            promise,
                            super::combinators::PromiseAllState {
                                result_promise: unboxed_ptr(cap_promise_h.get_nanbox_f64()),
                                results_arr: values_ptr(),
                                state_arr: state_ptr(),
                                index: i,
                            },
                        );
                        note_fast_arm_element(true);
                    } else {
                        let guard_h = iter.root_nanbox_f64(boxed_ptr(new_guard()));
                        let elem_h = iter.root_nanbox_f64(boxed_ptr(build_element_closure(
                            &ALL_RESOLVE_ELEMENT_FN_INFO,
                            unboxed_ptr(guard_h.get_nanbox_f64()),
                            i,
                            values_ptr(),
                            state_ptr(),
                            cap_resolve_h.get_nanbox_f64(),
                            cap_reject_h.get_nanbox_f64(),
                        )));
                        note_fast_arm_element(false);
                        invoke_then(
                            next_promise_h.get_nanbox_f64(),
                            &[elem_h.get_nanbox_f64(), cap_reject_h.get_nanbox_f64()],
                        )?;
                    }
                }
                CombinatorKind::AllSettled => {
                    let guard_h = iter.root_nanbox_f64(boxed_ptr(new_guard()));
                    let on_ful_h = iter.root_nanbox_f64(boxed_ptr(build_element_closure(
                        &SETTLED_FULFILL_ELEMENT_FN_INFO,
                        unboxed_ptr(guard_h.get_nanbox_f64()),
                        i,
                        values_ptr(),
                        state_ptr(),
                        cap_resolve_h.get_nanbox_f64(),
                        cap_reject_h.get_nanbox_f64(),
                    )));
                    let on_rej_h = iter.root_nanbox_f64(boxed_ptr(build_element_closure(
                        &SETTLED_REJECT_ELEMENT_FN_INFO,
                        unboxed_ptr(guard_h.get_nanbox_f64()),
                        i,
                        values_ptr(),
                        state_ptr(),
                        cap_resolve_h.get_nanbox_f64(),
                        cap_reject_h.get_nanbox_f64(),
                    )));
                    add_remaining(state_ptr(), 1.0);
                    invoke_then(
                        next_promise_h.get_nanbox_f64(),
                        &[on_ful_h.get_nanbox_f64(), on_rej_h.get_nanbox_f64()],
                    )?;
                }
                CombinatorKind::Any => {
                    let guard_h = iter.root_nanbox_f64(boxed_ptr(new_guard()));
                    let on_rej_h = iter.root_nanbox_f64(boxed_ptr(build_element_closure(
                        &ANY_REJECT_ELEMENT_FN_INFO,
                        unboxed_ptr(guard_h.get_nanbox_f64()),
                        i,
                        values_ptr(),
                        state_ptr(),
                        cap_resolve_h.get_nanbox_f64(),
                        cap_reject_h.get_nanbox_f64(),
                    )));
                    add_remaining(state_ptr(), 1.0);
                    invoke_then(
                        next_promise_h.get_nanbox_f64(),
                        &[cap_resolve_h.get_nanbox_f64(), on_rej_h.get_nanbox_f64()],
                    )?;
                }
                CombinatorKind::Race => {
                    invoke_then(
                        next_promise_h.get_nanbox_f64(),
                        &[
                            cap_resolve_h.get_nanbox_f64(),
                            cap_reject_h.get_nanbox_f64(),
                        ],
                    )?;
                }
            }
            Ok(())
        })();
        if let Err(thrown) = step {
            if let Some((iter_h, _)) = &record {
                let thrown_h = iter.root_nanbox_f64(thrown);
                crate::collection_iter::iterator_close(iter_h.get_nanbox_f64());
                return Err(thrown_h.get_nanbox_f64());
            }
            return Err(thrown);
        }
        i += 1;
    }

    // Iterator exhausted: remainingElementsCount -= 1.
    if kind != CombinatorKind::Race {
        let state = state_ptr();
        let remaining = add_remaining(state, -1.0);
        if remaining == 0.0 {
            match kind {
                CombinatorKind::All | CombinatorKind::AllSettled => {
                    call_with_this(
                        cap_resolve_h.get_nanbox_f64(),
                        undef(),
                        &[values_h.get_nanbox_f64()],
                    )
                    .map_err(|error| error.value())?;
                }
                CombinatorKind::Any => {
                    // The message allocates; `values` (the errors array) is the
                    // AggregateError's own payload, so re-read it afterwards.
                    let msg = crate::string::js_string_from_bytes(
                        b"All promises were rejected".as_ptr(),
                        26,
                    );
                    let agg_v = boxed_ptr(crate::error::js_aggregateerror_new(values_ptr(), msg));
                    // Nothing allocates between the line above and the call, so
                    // `agg_v` needs no handle of its own.
                    call_with_this(cap_reject_h.get_nanbox_f64(), undef(), &[agg_v])
                        .map_err(|error| error.value())?;
                }
                CombinatorKind::Race => unreachable!(),
            }
        }
    }

    Ok(())
}

fn new_guard() -> *mut crate::array::ArrayHeader {
    let g = js_array_alloc(1);
    unsafe {
        (*g).length = 1;
    }
    js_array_set_f64(g, 0, 0.0);
    g
}

// ---------------------------------------------------------------------------
// Top-level entry: Promise.<combinator>(iterable) with `this` = C
// ---------------------------------------------------------------------------

/// Spec entry for a Promise combinator. `c` is the `this` constructor; throws
/// synchronously for `NewPromiseCapability` failures, otherwise returns the
/// (possibly already-rejected) result promise.
pub fn run_combinator(kind: CombinatorKind, c: f64, iterable: f64) -> f64 {
    super::api_hooks::RUN_COMBINATOR.installed()(kind, c, iterable)
}

pub(super) fn run_installed_combinator(kind: CombinatorKind, c: f64, iterable: f64) -> f64 {
    // #7497: `c`, `iterable` and all three capability slots stay live across
    // `get_promise_resolve` (a property read that can run a getter),
    // `combinator_items_caught` and GetIterator (program iterator code) and
    // `perform` (the per-element user-JS loop). `cap.promise` in particular is
    // the value this function RETURNS, so a stale copy hands the caller a
    // from-space promise.
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor_h = scope.root_nanbox_f64(c);
    let iterable_h = scope.root_nanbox_f64(iterable);

    // 2. Let promiseCapability be ? NewPromiseCapability(C). (may throw)
    let cap = new_promise_capability(ctor_h.get_nanbox_f64());
    let cap_promise_h = scope.root_nanbox_f64(cap.promise);
    let cap_resolve_h = scope.root_nanbox_f64(cap.resolve);
    let cap_reject_h = scope.root_nanbox_f64(cap.reject);

    // 3-8. The remaining steps are IfAbruptRejectPromise-guarded.
    let result: Result<(), f64> = (|| {
        let promise_resolve = get_promise_resolve(ctor_h.get_nanbox_f64())?;
        let resolve_fn_h = scope.root_nanbox_f64(promise_resolve);
        let items = match combinator_items_caught(iterable_h.get_nanbox_f64(), true)? {
            CombinatorItems::Listed(elements) => Items::Listed(elements),
            CombinatorItems::Stepped(iter) => {
                let iter_h = scope.root_nanbox_f64(iter);
                let next = combinator_catch_js(|| {
                    crate::collection_iter::iterator_next_method(iter_h.get_nanbox_f64())
                })?;
                Items::Record {
                    iter: iter_h.get_nanbox_f64(),
                    next,
                }
            }
        };
        // Rebuild the capability from the handles AFTER the iterator is
        // acquired, so `perform` roots post-collection addresses.
        let cap = Capability {
            promise: cap_promise_h.get_nanbox_f64(),
            resolve: cap_resolve_h.get_nanbox_f64(),
            reject: cap_reject_h.get_nanbox_f64(),
        };
        perform(
            kind,
            ctor_h.get_nanbox_f64(),
            &cap,
            resolve_fn_h.get_nanbox_f64(),
            items,
        )
    })();

    if let Err(reason) = result {
        let _ = call_with_this(cap_reject_h.get_nanbox_f64(), undef(), &[reason]);
    }
    cap_promise_h.get_nanbox_f64()
}

// ---------------------------------------------------------------------------
// Public C-ABI entries (constructor-aware). Used by codegen direct-call path
// (C = intrinsic Promise) and by the reified static thunks (C = implicit this).
// ---------------------------------------------------------------------------

/// The intrinsic `Promise` constructor value — `this` for the codegen
/// direct-call path (`Promise.all([...])`).
pub(super) fn default_promise_ctor() -> f64 {
    crate::object::builtin_constructor_value("Promise")
}

// NOTE: `this_ctor` is passed through verbatim — `undefined`/`null`/primitive
// `this` (e.g. `Promise.all.call(undefined, [])`) must reach
// `NewPromiseCapability` and throw a TypeError, NOT silently default to the
// intrinsic Promise. The codegen direct-call path supplies the real Promise
// constructor via the `*_iterable` entries in `combinators.rs`.

#[unsafe(no_mangle)]
pub extern "C" fn js_promise_all_spec(this_ctor: f64, iterable: f64) -> f64 {
    run_combinator(CombinatorKind::All, this_ctor, iterable)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_promise_all_settled_spec(this_ctor: f64, iterable: f64) -> f64 {
    run_combinator(CombinatorKind::AllSettled, this_ctor, iterable)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_promise_race_spec(this_ctor: f64, iterable: f64) -> f64 {
    run_combinator(CombinatorKind::Race, this_ctor, iterable)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_promise_any_spec(this_ctor: f64, iterable: f64) -> f64 {
    run_combinator(CombinatorKind::Any, this_ctor, iterable)
}

/// Spec `IsObject` — true only for heap object/function values, NOT primitives.
/// Symbols are NaN-boxed pointers but are primitives, so exclude them.
///
/// A `class X extends Promise {}` constructor arriving as `this` for
/// `Promise.resolve`/`Promise.try` is a callable *constructor* value — for user
/// classes this is an INT32-tagged ClassRef, not a POINTER_TAG heap object — so
/// it fails the plain pointer-tag test even though `Type(C) is Object` per spec.
/// Accept any constructor value here so `Promise.resolve.call(Subclass, …)` and
/// inherited-static `Subclass.resolve(…)` reach `NewPromiseCapability(C)`.
fn is_object_value(value: f64) -> bool {
    // Non-pointer-tagged constructors (user-class ClassRefs) are still Objects.
    crate::builtins::arithmetic::js_value_is_object(value)
        || crate::object::js_value_is_constructor(value)
}

/// `Promise.reject(r)` (ECMA-262 27.2.4.6) with `this` = C: build the result
/// capability via `NewPromiseCapability(C)` (so a custom/subclass constructor's
/// executor runs and a non-constructor `this` throws), then
/// `Call(capability.[[Reject]], undefined, «r»)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_reject_spec(this_ctor: f64, reason: f64) -> f64 {
    // #7497: `is_default_promise_constructor` reaches `globalThis.Promise`, which
    // allocates a key string on every call — so neither argument may be carried
    // across it in a register. See `js_promise_resolve_spec`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor_h = scope.root_nanbox_f64(this_ctor);
    let reason_h = scope.root_nanbox_f64(reason);
    // Default `Promise`: the optimized native rejected-promise path.
    if use_standalone_default_fast_path(ctor_h.get_nanbox_f64()) {
        let p = crate::promise::js_promise_rejected(reason_h.get_nanbox_f64());
        return js_nanbox_pointer(p as i64);
    }
    if super::subclass::makes_plain_instances(ctor_h.get_nanbox_f64()) {
        let p = crate::promise::js_promise_rejected(reason_h.get_nanbox_f64());
        return super::subclass::instance_over(ctor_h.get_nanbox_f64(), p);
    }
    let cap = new_promise_capability(ctor_h.get_nanbox_f64());
    let cap_promise_h = scope.root_nanbox_f64(cap.promise);
    if let Err(thrown) = call_with_this(cap.reject, undef(), &[reason_h.get_nanbox_f64()]) {
        crate::exception::rethrow_caught(thrown);
    }
    cap_promise_h.get_nanbox_f64()
}

/// `Promise.resolve(x)` (ECMA-262 27.2.4.7 → PromiseResolve) with `this` = C:
/// require C to be an Object, short-circuit when `x` is already a promise whose
/// `constructor` is C, else `NewPromiseCapability(C)` +
/// `Call(capability.[[Resolve]], undefined, «x»)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_resolve_spec(this_ctor: f64, value: f64) -> f64 {
    // #7497, and this is THE hot one: `Promise.all` calls this once per element,
    // and `is_default_promise_constructor` below reaches `globalThis.Promise`
    // through a lookup that allocates a fresh key string EVERY time. `value` —
    // the element, which for `Promise.all([...promises])` is itself a promise —
    // used to sit in a register across that allocation and was then dereferenced
    // by `js_promise_resolved`. `PERRY_GC_PROTECT_FROMSPACE=1` faults here on a
    // 72-byte `GC_TYPE_PROMISE` at minor #0.
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor_h = scope.root_nanbox_f64(this_ctor);
    let value_h = scope.root_nanbox_f64(value);
    if !is_object_value(ctor_h.get_nanbox_f64()) {
        throw_type_error("Promise.resolve called on non-object");
    }
    // Default `Promise`: keep the optimized native path — it preserves promise
    // identity AND assimilates thenables (object-literal `then`), which the
    // generic capability path below would not (its resolve just stores the
    // value). The per-element resolve of the combinators routes through here.
    if use_standalone_default_fast_path(ctor_h.get_nanbox_f64()) {
        let p = crate::promise::js_promise_resolved(value_h.get_nanbox_f64());
        return js_nanbox_pointer(p as i64);
    }
    // IsPromise: an instance of a class that extends Promise is one too.
    if crate::promise::js_value_is_promise(value_h.get_nanbox_f64()) != 0
        || super::subclass::own_backing_promise(value_h.get_nanbox_f64()).is_some()
    {
        let xctor = unsafe {
            crate::value::js_dynamic_object_get_property(
                value_h.get_nanbox_f64(),
                b"constructor".as_ptr() as *const i8,
                11,
            )
        };
        if xctor.to_bits() == ctor_h.get_nanbox_f64().to_bits() {
            return value_h.get_nanbox_f64();
        }
    }
    if super::subclass::makes_plain_instances(ctor_h.get_nanbox_f64()) {
        let promise_h = scope.root_nanbox_f64(boxed_ptr(js_promise_new()));
        super::assimilate::promise_resolve_assimilating(
            unboxed_ptr(promise_h.get_nanbox_f64()),
            value_h.get_nanbox_f64(),
        );
        return super::subclass::instance_over(
            ctor_h.get_nanbox_f64(),
            unboxed_ptr(promise_h.get_nanbox_f64()),
        );
    }
    let cap = new_promise_capability(ctor_h.get_nanbox_f64());
    let cap_promise_h = scope.root_nanbox_f64(cap.promise);
    if let Err(thrown) = call_with_this(cap.resolve, undef(), &[value_h.get_nanbox_f64()]) {
        crate::exception::rethrow_caught(thrown);
    }
    cap_promise_h.get_nanbox_f64()
}

/// `Promise.withResolvers()` (ECMA-262 27.2.4.x) with `this` = C:
/// `NewPromiseCapability(C)` then return `{ promise, resolve, reject }`. Honors a
/// subclass / custom constructor `this`; a non-constructor `this` throws from the
/// capability flow (test262 `withResolvers/newpromisecapability-this-value`).
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_with_resolvers_spec(this_ctor: f64) -> f64 {
    // #7497: see `js_promise_resolve_spec` — `is_default_promise_constructor`
    // allocates, and the three capability slots below outlive the record
    // allocation they are stored into.
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor_h = scope.root_nanbox_f64(this_ctor);
    if use_standalone_default_fast_path(ctor_h.get_nanbox_f64()) {
        let obj = crate::promise::js_promise_with_resolvers();
        return js_nanbox_pointer(obj as i64);
    }
    let cap = new_promise_capability(ctor_h.get_nanbox_f64());
    let mut values = [cap.promise, cap.resolve, cap.reject];
    let obj = unsafe { crate::object::runtime_layouts::RECORD_F473_0::build_record(&mut values) };
    boxed_ptr(obj)
}

/// `Promise.try(callbackfn, ...args)` (ECMA-262 27.2.4.x) with `this` = C:
/// `NewPromiseCapability(C)`, call the callback synchronously, then resolve with
/// its return value or reject with the thrown completion. Honors a subclass /
/// custom constructor `this`; a non-object `this` throws.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_try_spec(this_ctor: f64, callback: f64, rest: f64) -> f64 {
    // #7497: see `js_promise_resolve_spec` — `is_default_promise_constructor`
    // allocates, and `callback` / `rest` are dereferenced after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor_h = scope.root_nanbox_f64(this_ctor);
    let callback_h = scope.root_nanbox_f64(callback);
    let rest_h = scope.root_nanbox_f64(rest);
    if !is_object_value(ctor_h.get_nanbox_f64()) {
        throw_type_error("Promise.try called on non-object");
    }
    // Default `Promise`: keep the optimized native path (synchronous call +
    // resolve/reject), which also assimilates a thenable return value.
    if use_standalone_default_fast_path(ctor_h.get_nanbox_f64()) {
        let rest_v = JSValue::from_bits(rest_h.get_nanbox_f64().to_bits());
        let rest_ptr = if rest_v.is_pointer() {
            rest_v.as_pointer::<crate::array::ArrayHeader>()
        } else {
            std::ptr::null()
        };
        let p = crate::promise::js_promise_try(callback_h.get_nanbox_f64(), rest_ptr);
        return js_nanbox_pointer(p as i64);
    }
    let cap = new_promise_capability(ctor_h.get_nanbox_f64());
    let cap_promise_h = scope.root_nanbox_f64(cap.promise);
    let rest_v = JSValue::from_bits(rest_h.get_nanbox_f64().to_bits());
    let args: Vec<f64> = if rest_v.is_pointer() {
        let arr = rest_v.as_pointer::<crate::array::ArrayHeader>();
        let n = unsafe { (*arr).length };
        (0..n).map(|i| js_array_get_f64(arr, i)).collect()
    } else {
        Vec::new()
    };
    let cap_resolve_h = scope.root_nanbox_f64(cap.resolve);
    let cap_reject_h = scope.root_nanbox_f64(cap.reject);
    match call_with_this(callback_h.get_nanbox_f64(), undef(), &args) {
        Ok(value) => {
            let _ = call_with_this(cap_resolve_h.get_nanbox_f64(), undef(), &[value]);
        }
        Err(reason) => {
            let _ = call_with_this(cap_reject_h.get_nanbox_f64(), undef(), &[reason.value()]);
        }
    }
    cap_promise_h.get_nanbox_f64()
}

// ---------------------------------------------------------------------------
// #7911 fast-arm tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod fast_arm_tests {
    use super::*;
    use crate::array::{js_array_alloc, js_array_get_f64, js_array_set_f64};
    use crate::closure::{js_closure_alloc, js_closure_set_capture_f64};
    use crate::promise::{PromiseState, js_promise_run_microtasks};

    fn reset() {
        FAST_ARM_ELEMENTS.with(|c| c.set(0));
    }

    fn taken() -> u64 {
        FAST_ARM_ELEMENTS.with(|c| c.get())
    }

    fn array_of(values: &[f64]) -> f64 {
        let arr = js_array_alloc(values.len() as u32);
        unsafe {
            (*arr).length = values.len() as u32;
        }
        for (i, v) in values.iter().enumerate() {
            js_array_set_f64(arr, i as u32, *v);
        }
        js_nanbox_pointer(arr as i64)
    }

    fn settled_promise(value: f64) -> f64 {
        boxed_ptr(crate::promise::js_promise_resolved(value))
    }

    fn run_all(iterable: f64) -> *mut Promise {
        let c = default_promise_ctor();
        unboxed_ptr(js_promise_all_spec(c, iterable))
    }

    /// The guard's identity test must accept the reified intrinsic and reject
    /// anything else — including another `Promise` static, which is the shape a
    /// `Promise.resolve = Promise.reject` assignment produces.
    #[test]
    fn intrinsic_promise_resolve_is_identified_by_thunk_not_by_object() {
        let (resolve_thunk, _, _, _) =
            crate::object::promise_static_function_spec("resolve").expect("resolve spec");
        let (reject_thunk, _, _, _) =
            crate::object::promise_static_function_spec("reject").expect("reject spec");
        assert_ne!(resolve_thunk, reject_thunk);

        // The thunks are private to their module; the spec hands out only
        // their code, so the test builds a bare info around each.
        let info_of = |code: *const u8| -> *const crate::closure::JsFunctionInfo {
            // SAFETY: both statics are one-parameter JS bodies.
            Box::leak(Box::new(unsafe {
                crate::closure::JsFunctionInfo::from_code(code, 1)
            }))
        };
        let good = boxed_ptr(js_closure_alloc(info_of(resolve_thunk), 0));
        assert!(is_intrinsic_promise_resolve(good));

        let wrong_static = boxed_ptr(js_closure_alloc(info_of(reject_thunk), 0));
        assert!(!is_intrinsic_promise_resolve(wrong_static));

        // Non-closure values must not be probed as closures.
        assert!(!is_intrinsic_promise_resolve(undef()));
        assert!(!is_intrinsic_promise_resolve(1.0));
        assert!(!is_intrinsic_promise_resolve(js_nanbox_pointer(0x40001)));
    }

    /// The subject is live: `Promise.all` over plain native promises takes the
    /// fast arm for every element, and still resolves with the right values.
    #[test]
    fn fast_arm_is_taken_for_plain_native_promises() {
        reset();
        let elements = array_of(&[
            settled_promise(1.0),
            settled_promise(2.0),
            settled_promise(3.0),
        ]);
        let all = run_all(elements);
        assert!(!all.is_null());
        js_promise_run_microtasks();
        unsafe {
            assert_eq!((*all).state, PromiseState::Fulfilled);
            let results = crate::value::js_nanbox_get_pointer((*all).value)
                as *const crate::array::ArrayHeader;
            assert_eq!(js_array_get_f64(results, 0), 1.0);
            assert_eq!(js_array_get_f64(results, 1), 2.0);
            assert_eq!(js_array_get_f64(results, 2), 3.0);
        }
        assert_eq!(taken(), 3, "every element should have taken the fast arm");
    }

    /// Non-promise elements resolve through the same `js_promise_resolved`, so
    /// they are still eligible once wrapped.
    #[test]
    fn fast_arm_handles_plain_values() {
        reset();
        let all = run_all(array_of(&[10.0, 20.0]));
        js_promise_run_microtasks();
        unsafe {
            assert_eq!((*all).state, PromiseState::Fulfilled);
        }
        assert_eq!(taken(), 2);
    }

    /// A single pending input may feed more than one intrinsic Promise.all.
    /// The compact fast arm must append both states to the keyed table rather
    /// than overwrite the first registration.
    #[test]
    fn fast_arm_tracks_shared_pending_inputs() {
        reset();
        let shared = crate::promise::js_promise_new();
        let shared_value = boxed_ptr(shared);
        let first = run_all(array_of(&[shared_value]));
        let second = run_all(array_of(&[shared_value]));

        unsafe {
            assert_eq!((*first).state, PromiseState::Pending);
            assert_eq!((*second).state, PromiseState::Pending);
        }

        crate::promise::js_promise_resolve(shared, 42.0);
        js_promise_run_microtasks();

        unsafe {
            assert_eq!((*first).state, PromiseState::Fulfilled);
            assert_eq!((*second).state, PromiseState::Fulfilled);
            let first_values = crate::value::js_nanbox_get_pointer((*first).value)
                as *const crate::array::ArrayHeader;
            let second_values = crate::value::js_nanbox_get_pointer((*second).value)
                as *const crate::array::ArrayHeader;
            assert_eq!(js_array_get_f64(first_values, 0), 42.0);
            assert_eq!(js_array_get_f64(second_values, 0), 42.0);
        }
        assert_eq!(taken(), 2);
    }

    extern "C" fn own_then_fn(
        closure: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis,
        on_fulfilled: f64,
        _on_rejected: f64,
    ) -> f64 {
        let v = crate::closure::js_closure_get_capture_f64(closure, 0);
        unsafe {
            crate::promise::host_calls::call_value_this(
                on_fulfilled,
                crate::closure::plain_call_receiver(),
                [v].as_ptr(),
                1,
            );
        }
        undef()
    }

    /// The plain-promise proof is the metadata bit: a bare cell passes, a cell
    /// with any own property (`then` or `constructor`), and anything that is
    /// not a native promise, fails.
    #[test]
    fn plain_native_promise_requires_no_metadata() {
        let plain = settled_promise(1.0);
        assert_eq!(
            plain_native_promise(plain),
            Some(unboxed_ptr::<Promise>(plain))
        );
        for key in ["then", "constructor"] {
            let p = settled_promise(1.0);
            unsafe {
                crate::object::exotic_expando::exotic_set_property(
                    unboxed_ptr::<u8>(p) as usize,
                    crate::object::exotic_expando::ExoticKind::Promise,
                    key,
                    1.0,
                    p,
                );
            }
            assert!(plain_native_promise(p).is_none(), "own `{key}`");
        }
        assert!(plain_native_promise(1.0).is_none());
        assert!(plain_native_promise(undef()).is_none());
        assert!(plain_native_promise(js_nanbox_pointer(0x40001)).is_none());
        let arr = array_of(&[1.0]);
        assert!(plain_native_promise(arr).is_none());
    }

    /// Plain and overridden elements in one call keep their order: the plain
    /// ones attach directly, the overridden one goes through its own `then`.
    #[test]
    fn mixed_plain_and_overridden_elements_keep_order() {
        reset();
        let overridden = settled_promise(1.0);
        let then = js_closure_alloc(crate::fn_info!(own_then_fn, 2), 1);
        js_closure_set_capture_f64(then, 0, 99.0);
        unsafe {
            crate::object::exotic_expando::exotic_set_property(
                unboxed_ptr::<u8>(overridden) as usize,
                crate::object::exotic_expando::ExoticKind::Promise,
                "then",
                boxed_ptr(then),
                overridden,
            );
        }
        let all = run_all(array_of(&[
            settled_promise(10.0),
            overridden,
            settled_promise(30.0),
        ]));
        js_promise_run_microtasks();
        unsafe {
            assert_eq!((*all).state, PromiseState::Fulfilled);
            let results = crate::value::js_nanbox_get_pointer((*all).value)
                as *const crate::array::ArrayHeader;
            assert_eq!(js_array_get_f64(results, 0), 10.0);
            assert_eq!(js_array_get_f64(results, 1), 99.0);
            assert_eq!(js_array_get_f64(results, 2), 30.0);
        }
        assert_eq!(taken(), 2);
    }

    /// An own `then` on the resolved element is a user override the spec must
    /// invoke — the fast arm must refuse it, and the override must run.
    #[test]
    fn own_then_expando_forces_the_slow_arm_and_is_invoked() {
        reset();
        let p = settled_promise(1.0);
        let then = js_closure_alloc(crate::fn_info!(own_then_fn, 2), 1);
        js_closure_set_capture_f64(then, 0, 99.0);
        unsafe {
            crate::object::exotic_expando::exotic_set_property(
                unboxed_ptr::<u8>(p) as usize,
                crate::object::exotic_expando::ExoticKind::Promise,
                "then",
                boxed_ptr(then),
                p,
            );
        }
        assert!(attachable_native_promise(p).is_none());

        let all = run_all(array_of(&[p]));
        js_promise_run_microtasks();
        unsafe {
            assert_eq!((*all).state, PromiseState::Fulfilled);
            let results = crate::value::js_nanbox_get_pointer((*all).value)
                as *const crate::array::ArrayHeader;
            assert_eq!(
                js_array_get_f64(results, 0),
                99.0,
                "the own `then` override must supply the value"
            );
        }
        assert_eq!(taken(), 0, "an own `then` must not take the fast arm");
    }

    /// An own `constructor` sends `then` through SpeciesConstructor, a
    /// user-observable read, so it is likewise excluded.
    #[test]
    fn own_constructor_expando_forces_the_slow_arm() {
        let p = settled_promise(5.0);
        assert!(attachable_native_promise(p).is_some());
        unsafe {
            crate::object::exotic_expando::exotic_set_property(
                unboxed_ptr::<u8>(p) as usize,
                crate::object::exotic_expando::ExoticKind::Promise,
                "constructor",
                1.0,
                p,
            );
        }
        assert!(attachable_native_promise(p).is_none());
    }

    /// Values that are not native promises are never attachable, and the probe
    /// must not dereference them as promise headers.
    #[test]
    fn non_promise_values_are_never_attachable() {
        assert!(attachable_native_promise(undef()).is_none());
        assert!(attachable_native_promise(3.5).is_none());
        assert!(attachable_native_promise(js_nanbox_pointer(0x40001)).is_none());
        assert!(attachable_native_promise(array_of(&[1.0])).is_none());
    }
}

// Exact current runtime endpoints and their real allocation capture layouts.
#[cfg(feature = "native-host-jobs")]
pub(crate) fn native_promise_internal_shape(code: *const u8, captures: u32) -> bool {
    (code == capability_executor_fn as *const u8 && matches!(captures, 1))
        || (code == all_resolve_element_fn as *const u8 && matches!(captures, 6))
        || (code == settled_fulfill_element_fn as *const u8 && matches!(captures, 6))
        || (code == settled_reject_element_fn as *const u8 && matches!(captures, 6))
        || (code == any_reject_element_fn as *const u8 && matches!(captures, 6))
}
