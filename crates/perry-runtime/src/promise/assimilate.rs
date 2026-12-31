//! Thenable assimilation and the `PromiseResolveThenableJob` machinery
//! (ECMA-262 27.2.1.3.2 / 27.2.2.2 — `PromiseResolveThenableJob`).
//!
//! Split out of `combinators.rs` to keep that file under the per-file size
//! gate (#5590). This is the cohesive resolve-with-thenable cluster: the
//! own-`then` classification, `get_then_action`, the microtask-enqueued
//! thenable job and its resolve/reject closures, `promise_resolve_assimilating`
//! (the spec resolve function's assimilation step), and the synchronous
//! `assimilate_via_then_property` helper.

use super::combinators::{
    PROMISE_REJECT_FN_INFO, PROMISE_RESOLVE_FN_INFO, callable_closure_value, combinator_catch_js,
};
use super::*;
use crate::object::field_get_set::runtime_read_site::object_receiver;

/// `Get(value, "then")` (27.2.1.3.2 step 8): the runtime read for an ordinary
/// object, the generic dynamic getter for every other value. Can run a
/// getter and throw; callers catch.
pub(super) fn get_then_collecting(value: f64) -> f64 {
    match object_receiver(value) {
        Some(obj) => unsafe { then_key().read_object(obj) },
        None => unsafe {
            crate::value::js_dynamic_object_get_property(value, b"then".as_ptr() as *const i8, 4)
        },
    }
}

/// [`get_then_collecting`] when the layouts answer it: no `setjmp`, nothing
/// runs or collects.
#[inline]
fn then_site_leaf(value: f64) -> Option<f64> {
    // SAFETY: `object_receiver` answers a live ordinary object.
    object_receiver(value).and_then(|obj| unsafe { then_key().probe_object(obj) })
}

fn then_key() -> crate::runtime_state_key::NamedStateKey {
    crate::runtime_state_key!(b"then")
}

/// `IsCallable(then)`: a function, or a Proxy around one.
fn then_is_callable(then: f64) -> bool {
    callable_closure_value(then).is_some()
        || (crate::proxy_hooks::proxy_is_proxy(then) == 1
            && crate::proxy_hooks::proxy_wraps_callable(then))
}

fn is_native_array_value(value: f64) -> bool {
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return false;
    }
    let ptr = crate::value::js_nanbox_get_pointer(value) as usize;
    if crate::value::addr_class::is_handle_band(ptr) {
        return false;
    }
    // Off-GC-heap header-less typed arrays / buffers are not Arrays and must
    // not be header-probed (#5226).
    if crate::typedarray_hook_slots::is_offheap_sidetable_alloc(ptr) {
        return false;
    }
    unsafe {
        let header = (ptr - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        matches!(
            (*header).obj_type,
            crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY
        )
    }
}

pub(super) fn get_array_prototype_then_action() -> Result<Option<f64>, f64> {
    // What an array inherits from: %Array.prototype%, not the writable
    // `globalThis.Array` binding's `prototype`.
    // The shape answers: neither %Array.prototype% nor %Object.prototype% has
    // been written since the realm sealed them (their shadow bits), and the
    // sealed intrinsics declare no `then`.
    if crate::object::builtin_proto::pristine(crate::object::builtin_proto::BuiltinProto::Array) {
        return Ok(None);
    }
    let array_proto = crate::object::builtin_prototype_value("Array");
    if is_definitely_primitive(array_proto) {
        return Ok(None);
    }
    let then = combinator_catch_js(|| unsafe {
        crate::value::js_dynamic_object_get_property(array_proto, b"then".as_ptr() as *const i8, 4)
    })?;
    Ok(then_is_callable(then).then_some(then))
}

/// #5590: classification of a native Promise resolution's *own* `then` property
/// (`thenable.then = …` or `Object.defineProperty(p, "then", …)`). Per ECMA-262
/// 27.2.1.3.2 the resolve function reads `then = Get(resolution, "then")` and
/// branches on `IsCallable(then)` — even when `resolution` is a genuine promise,
/// where Perry would otherwise take its native promise→promise wiring.
enum OwnThen {
    /// No own `then` — the promise's `then` is the intrinsic; the native
    /// promise→promise fast-path is valid.
    None,
    /// An own `then` exists but is NOT callable — `IsCallable(then)` is false, so
    /// the promise is fulfilled with `resolution` directly (FulfillPromise); it
    /// must NOT adopt the inner promise's eventual state
    /// (test262 `resolve-prms-cstm-then*` with a non-function `then`).
    NonCallable,
    /// A callable own `then` override — assimilate via `PromiseResolveThenableJob`
    /// with this `then` action (test262 `resolve-*-prms-cstm-then*`).
    Callable(f64),
}

/// Classify a native Promise resolution's own `then` (see [`OwnThen`]). `Err`
/// is what a getter threw: the resolve function rejects with it.
fn promise_own_then(value: f64) -> Result<OwnThen, f64> {
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return Ok(OwnThen::None);
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if super::then::promise_has_intrinsic_layout(addr) {
        return Ok(OwnThen::None);
    }
    crate::exception::catch_js_throw(|| read_promise_then(value, addr))
}

fn read_promise_then(value: f64, addr: usize) -> OwnThen {
    let then = unsafe {
        crate::object::exotic_expando::exotic_get_own_property(
            addr,
            crate::object::exotic_expando::ExoticKind::Promise,
            "then",
            value,
        )
    };
    match then {
        None => match super::then::promise_inherited_user_then(addr) {
            Some(t) => OwnThen::Callable(t),
            None => OwnThen::None,
        },
        Some(t) if then_is_callable(t) => OwnThen::Callable(t),
        Some(_) => OwnThen::NonCallable,
    }
}

pub(super) fn get_then_action(value: f64) -> Result<Option<f64>, f64> {
    if is_definitely_primitive(value) {
        return Ok(None);
    }
    // #7910: an ordinary object with no `then` anywhere on its chain is the
    // overwhelmingly common resolution, and the spec's `Get(resolution,
    // "then")` costs a `setjmp` frame, a re-intern of `"then"`, the generic
    // dynamic getter's preamble and a miss-walk into `Object.prototype` to
    // answer `undefined`. `definitely_no_then` proves that answer from the
    // object's own header and keys array plus a signature-guarded verdict on
    // `Object.prototype`, and declines (false) for anything it cannot prove.
    // A plain object is never a native Array, so the array-prototype arm below
    // is unreachable under this gate.
    if super::then_probe::definitely_no_then(value) {
        return Ok(None);
    }
    get_then_action_read(value)
}

/// `get_then_action` past the probe: the `Get` itself. Out of line so the
/// probe's answer stays the whole inlined body of every resolve.
#[inline(never)]
fn get_then_action_read(value: f64) -> Result<Option<f64>, f64> {
    if let Some(then) = then_site_leaf(value) {
        return Ok(then_is_callable(then).then_some(then));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(value);
    let then = combinator_catch_js(|| get_then_collecting(value))?;
    let value = rooted.get_nanbox_f64();
    if then_is_callable(then) {
        return Ok(Some(then));
    }
    if is_native_array_value(value) {
        return get_array_prototype_then_action();
    }
    Ok(None)
}

pub(super) fn enqueue_thenable_job(promise: *mut Promise, thenable: f64, then_action: f64) {
    use crate::closure::{js_closure_alloc, js_closure_set_capture_f64};

    // The job closure's allocation and the `async_hooks` init callbacks can
    // collect: hold every value in a handle and read it after.
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(promise as i64));
    let thenable = scope.root_nanbox_f64(thenable);
    let then_action = scope.root_nanbox_f64(then_action);
    if super::then::is_intrinsic_then(then_action.get_nanbox_f64())
        && super::subclass::own_backing_promise(thenable.get_nanbox_f64()).is_some()
    {
        let promise = crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64());
        return enqueue_adoption(promise as *mut Promise, thenable.get_nanbox_f64());
    }
    let callback = js_closure_alloc(crate::fn_info!(promise_resolve_thenable_job, 0), 3);
    crate::closure::closure_set_capture_ref(
        callback,
        0,
        crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64()),
    );
    js_closure_set_capture_f64(callback, 1, thenable.get_nanbox_f64());
    js_closure_set_capture_f64(callback, 2, then_action.get_nanbox_f64());
    let callback = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(callback as i64));

    let context = capture_context();
    let ids = crate::async_hook_slots::init_resource(
        "PromiseResolveThenableJob",
        f64::from_bits(crate::value::TAG_UNDEFINED),
        false,
    );
    let callback = crate::value::js_nanbox_get_pointer(callback.get_nanbox_f64())
        as *mut crate::closure::ClosureHeader;
    TASK_QUEUE.with(|q| {
        q.borrow_mut().enqueue_promise_job(Task::Microtask {
            callback,
            context,
            async_id: ids.async_id,
            trigger_async_id: ids.trigger_async_id,
            resource: f64::from_bits(crate::value::TAG_UNDEFINED),
        });
    });
    crate::event_pump::js_notify_promise_progress();
}

pub(crate) fn promise_resolve_assimilating(promise: *mut Promise, value: f64) {
    super::api_hooks::RESOLVE_ASSIMILATING.installed()(promise, value)
}

/// 27.2.1.3.2 step 7: a promise resolved with itself is rejected with a
/// TypeError.
#[cold]
pub(super) fn reject_self_resolution(promise: *mut Promise, class_name: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(promise);
    let msg = format!("Chaining cycle detected for promise #<{class_name}>");
    let msg = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let error = crate::value::js_nanbox_pointer(crate::error::js_typeerror_new(msg) as i64);
    promise.with_mut_ptr(|p: *mut Promise| js_promise_reject(p, error));
}

pub(super) fn promise_resolve_installed(promise: *mut Promise, value: f64) {
    if promise.is_null() {
        return;
    }
    unsafe {
        if (*promise).state != PromiseState::Pending {
            return;
        }
    }

    // Reading `then` can run a getter, and the jobs below allocate and run
    // `async_hooks` init callbacks: hold the promise and the value in handles.
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(promise as i64));
    let p = || crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64()) as *mut Promise;
    let value = scope.root_nanbox_f64(adapt_foreign_promise_value(value));
    if js_value_is_promise(value.get_nanbox_f64()) != 0 {
        if value.get_nanbox_u64() == promise.get_nanbox_u64() {
            reject_self_resolution(p(), "Promise");
            return;
        }
        // #5590: branch on a user-installed own `then` before the native
        // promise→promise fast-path (spec reads `Get(resolution, "then")` and
        // switches on `IsCallable(then)`).
        match promise_own_then(value.get_nanbox_f64()) {
            // Callable override: assimilate via PromiseResolveThenableJob.
            Ok(OwnThen::Callable(then_action)) => {
                enqueue_thenable_job(p(), value.get_nanbox_f64(), then_action);
                return;
            }
            // Present but non-callable: `IsCallable(then)` is false → fulfill
            // with the resolution VALUE directly, do NOT adopt the inner promise.
            Ok(OwnThen::NonCallable) => {
                js_promise_resolve(p(), value.get_nanbox_f64());
                return;
            }
            // No own `then` → intrinsic `then`. Adopt via the native job so
            // the outer settles exactly two ticks later (V8 hop parity; see
            // `enqueue_native_adoption_job`).
            Ok(OwnThen::None)
                if {
                    let addr =
                        (value.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK) as usize;
                    super::then::promise_has_intrinsic_layout(addr)
                        || !super::promise_has_own_constructor(addr)
                } =>
            {
                let inner =
                    crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as *mut Promise;
                enqueue_native_adoption_job(p(), inner);
                return;
            }
            // An own constructor is read by the intrinsic then (its
            // SpeciesConstructor step), so the job calls it as a thenable.
            Ok(OwnThen::None) => {}
            Err(reason) => {
                js_promise_reject(p(), reason);
                return;
            }
        }
    }

    let resolution = value.get_nanbox_f64();
    if super::subclass::is_instance_over(resolution, p()) {
        reject_self_resolution(p(), &super::subclass::instance_class_name(resolution));
        return;
    }
    match get_then_action(resolution) {
        Ok(Some(then_action)) => enqueue_thenable_job(p(), value.get_nanbox_f64(), then_action),
        Ok(None) => js_promise_resolve(p(), value.get_nanbox_f64()),
        Err(reason) => js_promise_reject(p(), reason),
    }
}

/// ECMA-262 hop parity for resolving a promise WITH a native promise (no own
/// `then`): V8 still runs `PromiseResolveThenableJob` (+1 tick) and the
/// intrinsic `then` it invokes registers a reaction (+1 tick), so adoption of
/// an already-settled inner is observable exactly two ticks after resolve —
/// `new Promise(res => res(Promise.resolve(1))).then(X)` fires `X` on tick 3
/// in Node, and `async fn` returning a promise behaves identically. The old
/// synchronous `js_promise_resolve_with_promise` wiring settled the outer
/// ZERO ticks later, which reordered any promise chain racing the adoption
/// (Next.js cold-start head reorder: the flight client's module-dep chain
/// lost exactly one such race against the RSC stream read loop).
pub(super) fn enqueue_native_adoption_job(outer: *mut Promise, inner: *mut Promise) {
    // `outer` is adopting `inner`'s eventual state — `inner`'s rejection (now or
    // later) is consumed by `outer`, so `inner` is no longer an unhandled
    // rejection. The synchronous adoption path (`js_promise_resolve_with_promise`)
    // marks this at then.rs's Pending arm; this deferred native-job path
    // (V8-hop-parity adoption used by `async fn` return) must mark it too.
    // Async-step catch wrappers are forwarded directly by both runners. Without it the already-rejected wrapper
    // had no reaction of its own and was spuriously reported "Uncaught (in
    // promise)" — once PER caught throw-after-await, which floods a server's
    // `process.on('unhandledRejection')` (Next.js's RSC renders catch such
    // rejections internally) and can crash it.
    crate::promise::mark_rejection_handled(inner);
    enqueue_adoption(outer, crate::value::js_nanbox_pointer(inner as i64));
}

/// NewPromiseResolveThenableJob(outer, inner, %Promise.prototype.then%) as a
/// declared job record, for a native promise or a subclass instance: with the
/// intrinsic `then` the job's closure is unobservable, so the job names both
/// promises directly.
fn enqueue_adoption(outer: *mut Promise, inner: f64) {
    // The init callbacks can collect: hold both in handles.
    let scope = crate::gc::RuntimeHandleScope::new();
    let outer_h = scope.root_raw_mut_ptr(outer);
    let inner_h = scope.root_nanbox_f64(inner);
    let ((context, ids), outer) = outer_h.across_mut::<Promise, _>(|| {
        let context = capture_context();
        let ids = crate::async_hook_slots::init_resource(
            "PromiseResolveThenableJob",
            f64::from_bits(crate::value::TAG_UNDEFINED),
            false,
        );
        (context, ids)
    });
    let inner = inner_h.get_nanbox_f64();
    TASK_QUEUE.with(|q| {
        q.borrow_mut().enqueue_promise_job(Task::Adopt {
            inner,
            outer,
            context,
            async_id: ids.async_id,
            trigger_async_id: ids.trigger_async_id,
        });
    });
    crate::event_pump::js_notify_promise_progress();
}

/// Job body — the intrinsic-`then` invocation of the adoption job. For a
/// settled inner the adoption must land as a REACTION (one more tick), never
/// a synchronous copy, matching V8's reaction-job. A still-pending inner
/// falls back to the existing chain wiring: its settlement path already
/// delivers through the microtask runner.
/// Runs from the `Task::Adopt` arm of the microtask runner.
/// `outer` and `inner` are the runner's roots for the job (the arm holds them
/// across its context switch and hooks).
pub(super) fn run_native_adoption_job(
    outer_h: &crate::gc::RuntimeHandle<'_>,
    inner_h: &crate::gc::RuntimeHandle<'_>,
) {
    let inner = crate::value::js_nanbox_get_pointer(inner_h.get_nanbox_f64()) as *mut Promise;
    if inner.is_null() || outer_h.with_mut_ptr::<Promise, _>(|outer| outer.is_null()) {
        return;
    }
    if js_value_is_promise(inner_h.get_nanbox_f64()) == 0 {
        let outer = outer_h.with_mut_ptr::<Promise, _>(|outer| outer);
        return run_thenable_job(outer, inner_h.get_nanbox_f64(), None);
    }
    let settled = unsafe {
        match (*inner).state {
            PromiseState::Fulfilled => Some(((*inner).value, false)),
            PromiseState::Rejected => Some(((*inner).reason, true)),
            PromiseState::Pending => None,
        }
    };
    match settled {
        Some((value, is_error)) => {
            // This job is the intrinsic `then` call that attaches `outer`'s reaction
            // to `inner`. When `inner` rejected between the resolve (where
            // `enqueue_native_adoption_job` already cleared it) and now, which is
            // the case for an `async` arrow returning a call to an `async` function
            // that throws after an await (that continuation was queued first), it
            // re-entered the unhandled set with no reaction attached, and the
            // checkpoint at the end of this drain reported a rejection `outer`
            // delivers to its own handlers. Node reports nothing here.
            if is_error {
                crate::promise::mark_rejection_handled(inner);
            }
            // Null-closure AsyncStep = a pure propagation task: the runner
            // resolves/rejects `outer` with `value` on the next tick. The
            // context snapshot can allocate: `value` is rooted before it and
            // `outer` re-read after it.
            let scope = crate::gc::RuntimeHandleScope::new();
            let value_handle = scope.root_nanbox_f64(value);
            let (context, outer) = outer_h.across_mut::<Promise, _>(capture_context);
            let (async_id, trigger_async_id) =
                unsafe { ((*outer).async_id, (*outer).trigger_async_id) };
            TASK_QUEUE.with(|q| {
                q.borrow_mut().enqueue_promise_job(Task::AsyncStep(
                    std::ptr::null(),
                    value_handle.get_nanbox_f64(),
                    outer,
                    is_error,
                    context,
                    std::ptr::null_mut(),
                    async_id,
                    trigger_async_id,
                ));
            });
            crate::event_pump::js_notify_promise_progress();
        }
        // `js_promise_resolve_with_promise` is the runtime's adoption entry;
        // `inner` stays rooted by the runner's handle.
        None => outer_h.with_mut_ptr::<Promise, _>(|outer| {
            super::then::js_promise_resolve_with_promise(outer, inner)
        }),
    }
}

#[inline]
fn thenable_job_take_guard(guard_arr: *mut crate::array::ArrayHeader) -> bool {
    use crate::array::{js_array_get_f64, js_array_set_f64};

    if guard_arr.is_null() {
        return false;
    }
    if js_array_get_f64(guard_arr, 0) != 0.0 {
        return false;
    }
    js_array_set_f64(guard_arr, 0, 1.0);
    true
}

/// `thenable_job_resolve_fn`'s info: an anonymous built-in resolving function (ECMA-262
/// 27.2.1.3) — declared 1, so a zero-argument call pads to `undefined`, and
/// no `[[Construct]]`.
pub(super) static THENABLE_JOB_RESOLVE_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        thenable_job_resolve_fn as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    )
    .with_declared(1)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

pub(super) extern "C" fn thenable_job_resolve_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let guard_arr =
        crate::closure::closure_capture_ref(closure, 1) as *mut crate::array::ArrayHeader;
    if thenable_job_take_guard(guard_arr) {
        promise_resolve_assimilating(promise, value);
    }
    // ECMA-262 27.2.1.3.2 step 16: the resolve function returns undefined.
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `thenable_job_reject_fn`'s info: an anonymous built-in resolving function (ECMA-262
/// 27.2.1.3) — declared 1, so a zero-argument call pads to `undefined`, and
/// no `[[Construct]]`.
pub(super) static THENABLE_JOB_REJECT_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        thenable_job_reject_fn as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    )
    .with_declared(1)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

pub(super) extern "C" fn thenable_job_reject_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let guard_arr =
        crate::closure::closure_capture_ref(closure, 1) as *mut crate::array::ArrayHeader;
    if thenable_job_take_guard(guard_arr) {
        js_promise_reject(promise, reason);
    }
    // ECMA-262 27.2.1.3.1 step 7: the reject function returns undefined.
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Is `promise` rejected, or fulfilled with a primitive? Its reaction then
/// settles the outer promise without a `Get(value, "then")`.
fn settles_without_then(promise: f64) -> bool {
    // SAFETY: a live native promise.
    unsafe {
        let promise = &*(crate::value::js_nanbox_get_pointer(promise) as *const Promise);
        match promise.state {
            PromiseState::Fulfilled => is_definitely_primitive(promise.value),
            PromiseState::Rejected => true,
            PromiseState::Pending => false,
        }
    }
}

extern "C" fn promise_resolve_thenable_job(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    use crate::closure::js_closure_get_capture_f64;

    let promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    if promise.is_null() {
        return 0.0;
    }
    let thenable = js_closure_get_capture_f64(closure, 1);
    let then_action = js_closure_get_capture_f64(closure, 2);
    if !then_is_callable(then_action) {
        js_promise_resolve(promise, thenable);
        return 0.0;
    }
    run_thenable_job(promise, thenable, Some(then_action));
    0.0
}

/// The thenable job: `then_action.call(thenable, ...resolving functions)`.
/// `None` is %Promise.prototype.then%, called on a subclass instance.
fn run_thenable_job(promise: *mut Promise, thenable: f64, then_action: Option<f64>) {
    use crate::array::{js_array_alloc, js_array_set_f64};
    use crate::closure::js_closure_alloc;

    // The allocations below and the `then` call can collect: hold every value
    // in a handle and read it at its use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(promise as i64));
    let thenable = scope.root_nanbox_f64(thenable);
    let then_action = then_action.map(|then| scope.root_nanbox_f64(then));
    let live_promise = || crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64());
    let intrinsic = match &then_action {
        Some(then) => super::then::is_intrinsic_then(then.get_nanbox_f64()),
        None => true,
    };
    let adopt = if !intrinsic {
        Ok(None)
    } else if let Some(inner) = super::then::adopt_plain_instance(thenable.get_nanbox_f64()) {
        Ok(Some(super::then::AdoptThen::Direct(inner)))
    } else {
        crate::exception::catch_js_throw(|| {
            super::then::adopt_subclass_instance(thenable.get_nanbox_f64())
        })
    };
    let adopt = match adopt {
        Ok(adopt) => adopt,
        Err(reason) => {
            js_promise_reject(live_promise() as *mut Promise, reason);
            return;
        }
    };
    let adopt = match adopt {
        // A settled native promise whose result has no `then` to read needs no
        // resolving functions: the runner settles `promise` a tick later, as
        // the reaction would.
        Some(super::then::AdoptThen::Direct(inner)) if settles_without_then(inner) => {
            let inner = scope.root_nanbox_f64(inner);
            let outer = scope.root_raw_mut_ptr(live_promise() as *mut Promise);
            run_native_adoption_job(&outer, &inner);
            return;
        }
        other => other,
    };
    let adopt = adopt.map(|adopt| adopt.root(&scope));
    let then_action = then_action.unwrap_or_else(|| {
        let then = super::then::promise_proto_method("then");
        scope.root_nanbox_f64(then.unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED)))
    });
    let guard_arr = js_array_alloc(1);
    unsafe {
        (*guard_arr).length = 1;
    }
    js_array_set_f64(guard_arr, 0, 0.0);
    let guard_arr = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(guard_arr as i64));
    let live_guard = || {
        crate::value::js_nanbox_get_pointer(guard_arr.get_nanbox_f64())
            as *mut crate::array::ArrayHeader
    };

    // `then` may call these with zero arguments; their infos declare 1, so the
    // missing value pads to `undefined`.
    let resolve_closure = js_closure_alloc(&THENABLE_JOB_RESOLVE_FN_INFO, 2);
    crate::closure::closure_set_capture_ref(resolve_closure, 0, live_promise());
    crate::closure::closure_set_capture_ref(resolve_closure, 1, live_guard() as i64);
    let resolve_value =
        scope.root_nanbox_f64(crate::value::js_nanbox_pointer(resolve_closure as i64));
    let reject_closure = js_closure_alloc(&THENABLE_JOB_REJECT_FN_INFO, 2);
    crate::closure::closure_set_capture_ref(reject_closure, 0, live_promise());
    crate::closure::closure_set_capture_ref(reject_closure, 1, live_guard() as i64);

    let args = [
        resolve_value.get_nanbox_f64(),
        crate::value::js_nanbox_pointer(reject_closure as i64),
    ];

    let result = crate::exception::catch_js_throw(|| match &adopt {
        Some(adopt) => adopt.run(args[0], args[1]),
        None => {
            // SAFETY: two live arguments.
            unsafe {
                crate::promise::host_calls::call_value_this(
                    then_action.get_nanbox_f64(),
                    crate::closure::JsThis::from_f64(thenable.get_nanbox_f64()),
                    args.as_ptr(),
                    args.len(),
                )
            };
        }
    });
    if let Err(reason) = result
        && thenable_job_take_guard(live_guard())
    {
        js_promise_reject(live_promise() as *mut Promise, reason);
    }
}

/// allocates a wrapper promise and runs `value.then(resolve, reject)` to follow
/// its eventual state. Returns the wrapper promise, or — when `then` is absent
/// or not callable — the original `value` unchanged (resolve-plain).
pub(super) fn assimilate_via_then_property(value: f64) -> f64 {
    // #7910: same fast negative as `get_then_action`. When there is provably no
    // `then`, `Get` would answer `undefined`, `IsCallable(undefined)` is false,
    // and this function returns `value` unchanged (resolve-plain) — which is
    // exactly what the early return does, without allocating the key or paying
    // the `setjmp`.
    if super::then_probe::definitely_no_then(value) {
        return value;
    }
    // #9539: `js_native_call_value` below runs the thenable's `then` body —
    // arbitrary user code. With the moving nursery (default-on) a loop
    // safepoint inside it evacuates the young generation, so every heap value
    // this function still needs afterwards must live in a transient handle the
    // collector rewrites; a bare `*mut Promise` local would name retired
    // from-space by the time the call returns.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);

    // `Get(value, "then")` (27.2.1.3.2 step 8). A throwing getter is an abrupt
    // completion → resolve-with-thenable rejects the wrapper promise with the
    // thrown value (step 9), rather than letting the exception unwind out of the
    // resolve path. Return that rejected wrapper so callers chain it.
    let then_val = match then_site_leaf(value_handle.get_nanbox_f64())
        .map(Ok)
        .unwrap_or_else(|| {
            combinator_catch_js(|| get_then_collecting(value_handle.get_nanbox_f64()))
        }) {
        Ok(v) => v,
        Err(reason) => {
            let reason_handle = scope.root_nanbox_f64(reason);
            let rejected_handle = scope.root_raw_mut_ptr(js_promise_new());
            let ((), rejected) = rejected_handle.across_mut::<Promise, _>(|| {
                rejected_handle.with_mut_ptr::<Promise, _>(|rejected| {
                    js_promise_reject(rejected, reason_handle.get_nanbox_f64());
                })
            });
            return crate::value::js_nanbox_pointer(rejected as i64);
        }
    };
    let then_handle = scope.root_nanbox_f64(then_val);
    if !then_is_callable(then_handle.get_nanbox_f64()) {
        return value_handle.get_nanbox_f64();
    }

    let promise_handle = scope.root_raw_mut_ptr(js_promise_new());

    let resolve_handle = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        &PROMISE_RESOLVE_FN_INFO,
        1,
    ));
    resolve_handle.with_mut_ptr(|resolve| {
        promise_handle.with_mut_ptr::<Promise, _>(|promise| {
            crate::closure::closure_set_capture_ref(resolve, 0, promise as i64);
        })
    });
    let reject_handle =
        scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(&PROMISE_REJECT_FN_INFO, 1));
    reject_handle.with_mut_ptr(|reject| {
        promise_handle.with_mut_ptr::<Promise, _>(|promise| {
            crate::closure::closure_set_capture_ref(reject, 0, promise as i64);
        })
    });

    // Pass the resolving functions as proper NaN-boxed function values (not the
    // raw closure-pointer-bits convention used internally by
    // `js_promise_new_with_executor`): a thenable's `then(onFulfilled,
    // onRejected)` is a USER-visible call, and spec/Node hand it real functions —
    // so `typeof onFulfilled === "function"` must hold (test262
    // yield-star-async-* / yield-star-next-then-* check this). A NaN-boxed
    // closure is still invoked through the normal call path.
    let resolve_f64 = resolve_handle
        .with_mut_ptr::<u8, _>(|resolve| crate::value::js_nanbox_pointer(resolve as i64));
    let reject_f64 = reject_handle
        .with_mut_ptr::<u8, _>(|reject| crate::value::js_nanbox_pointer(reject as i64));
    let args = [resolve_f64, reject_f64];

    // Call `Get(value, "then")` as a value (own data property) with the
    // thenable as its receiver, so a non-arrow `then` body reads the right `this`.
    unsafe {
        crate::promise::host_calls::call_value_this(
            then_handle.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(value_handle.get_nanbox_f64()),
            args.as_ptr(),
            args.len(),
        );
    }

    // Re-read the wrapper through its handle: the user `then` just ran and may
    // have relocated it (#9539). Returning `new_promise`'s pre-call address is
    // what handed callers (util.callbackify, await) a retired from-space
    // pointer they then classified, rooted and attached reactions to.
    promise_handle
        .with_mut_ptr::<Promise, _>(|promise| crate::value::js_nanbox_pointer(promise as i64))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::js_nanbox_pointer;

    #[test]
    fn resolve_with_promise_having_noncallable_own_then_fulfills_with_value() {
        // #5590: resolving a promise with a native promise that carries an own
        // NON-callable `then` (`p.then = 123`) must fulfill with that promise
        // VALUE directly — `IsCallable(then)` is false, so FulfillPromise runs
        // and the inner promise's eventual state is NOT adopted. A callable own
        // `then` is classified for the thenable-job path; no own `then` keeps the
        // native promise->promise wiring.
        unsafe {
            use crate::object::exotic_expando::{ExoticKind, exotic_set_property};
            TASK_QUEUE.with(|q| q.borrow_mut().clear());

            // Inner promise left PENDING: if its state were adopted (the bug),
            // `outer` would also stay pending; fulfilling with the value settles
            // `outer` synchronously, which is the discriminating signal.
            let inner = js_promise_new();
            let inner_val = js_nanbox_pointer(inner as i64);
            let inner_addr = (inner_val.to_bits() & crate::value::POINTER_MASK) as usize;

            // No own `then` yet -> intrinsic, native wiring.
            assert!(matches!(promise_own_then(inner_val), Ok(OwnThen::None)));

            // Install an own, NON-callable `then` (a plain number).
            assert!(exotic_set_property(
                inner_addr,
                ExoticKind::Promise,
                "then",
                123.0,
                inner_val,
            ));
            assert!(matches!(
                promise_own_then(inner_val),
                Ok(OwnThen::NonCallable)
            ));

            let outer = js_promise_new();
            promise_resolve_assimilating(outer, inner_val);

            assert_eq!((*outer).state, PromiseState::Fulfilled);
            assert_eq!((*outer).value.to_bits(), inner_val.to_bits());
        }
    }
}

// Exact current runtime endpoints and their real allocation capture layouts.
#[cfg(feature = "native-host-jobs")]
pub(crate) fn native_promise_internal_shape(code: *const u8, captures: u32) -> bool {
    (code == thenable_job_resolve_fn as *const u8 && matches!(captures, 2))
        || (code == thenable_job_reject_fn as *const u8 && matches!(captures, 2))
        || (code == promise_resolve_thenable_job as *const u8 && matches!(captures, 3))
}
