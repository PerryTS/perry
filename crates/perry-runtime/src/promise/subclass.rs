//! `class X extends Promise` — subclass backing support.
//!
//! Perry models a class instance as a plain `ObjectHeader`, not a real
//! `GC_TYPE_PROMISE` cell (a Promise carries its state in a dedicated
//! allocation, not in object fields). A subclass instance therefore needs a backing
//! promise state for `inst.then(...)` and `NewPromiseCapability(Subclass)`. As in
//! `object::map_set_subclass`, `super(executor)` calls
//! [`js_promise_subclass_init`], which runs the ECMA-262 27.2.3.1 Promise
//! constructor steps against a fresh backing `Promise` cell — CreateResolving
//! Functions + `Call(executor, «resolve, reject»)` — and stashes the backing
//! cell's NaN-boxed pointer on the instance under a hidden field. Because it is
//! a normal object field, the GC traces + relocates it.
//!
//! `inst.then/catch/finally`, `await inst`, and `js_value_is_promise(inst)` are
//! then served by unwrapping the backing cell via [`subclass_backing_promise`]
//! at the runtime dispatch points.

use crate::value::{JSValue, POINTER_MASK};

use super::Promise;
use crate::object::map_set_subclass::instance_object_ptr;

/// Hidden field on a Promise subclass instance holding the NaN-boxed backing
/// `Promise` cell pointer.
pub(crate) const BACKING_KEY: &[u8] = b"__perry_promise_backing__";

/// Has any `class X extends Promise` instance EVER stashed a backing cell in
/// this process? `subclass_backing_promise` costs a key-string alloc plus a
/// full recursive `js_object_get_field_by_name_f64` per call, and it is
/// consulted from `js_object_get_field_by_name`'s miss path — which every
/// `await` of a plain object reaches via the spec thenable check
/// (`Get(v, "then")`). A program that never subclasses `Promise` should pay a
/// relaxed load, not an allocation. Set by `stash_backing`, the only writer of
/// `BACKING_KEY`. (#7795)
pub(crate) static PROMISE_SUBCLASS_EVER: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// If `value` is a Promise *subclass instance* (a plain object carrying the
/// hidden backing field), return its backing `Promise` cell. Returns `None` for
/// real `Promise` cells, ordinary objects, and non-objects — so callers fall
/// through to their existing handling.
pub(crate) fn subclass_backing_promise(value: f64) -> Option<*mut Promise> {
    // #7795: no `class X extends Promise` instance exists, so this cannot
    // return `Some`. Answer from the monotone flag.
    if !PROMISE_SUBCLASS_EVER.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    unsafe {
        let obj = instance_object_ptr(value)?;
        promise_cell(crate::runtime_state_key!(BACKING_KEY).read_object(obj))
    }
}

/// IsPromise of `value`, an object that is no `Promise` cell: the cell in its
/// own hidden field. An object that inherits from an instance is no promise,
/// and no proxy in the prototype chain sees the read. Allocates nothing and
/// runs no code of the program.
pub(crate) fn own_backing_promise(value: f64) -> Option<*mut Promise> {
    if !PROMISE_SUBCLASS_EVER.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    // SAFETY: `instance_object_ptr` answers a live object only.
    unsafe {
        let obj = instance_object_ptr(value)?;
        promise_cell(crate::runtime_state_key!(BACKING_KEY).read_own(obj)?)
    }
}

/// The `Promise` cell that the value of the hidden field names.
unsafe fn promise_cell(backing: f64) -> Option<*mut Promise> {
    let bjs = JSValue::from_bits(backing.to_bits());
    if !bjs.is_pointer() {
        return None;
    }
    let raw = (backing.to_bits() & POINTER_MASK) as usize;
    if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    // Confirm the stashed pointer is a genuine Promise cell before handing it
    // back as one.
    (crate::promise::js_value_is_promise(backing) != 0).then_some(raw as *mut Promise)
}

/// Whether `value` is the subclass instance whose promise is `backing`. A
/// promise that no instance holds answers from its own mark.
#[inline]
pub(super) fn is_instance_over(value: f64, backing: *mut Promise) -> bool {
    // SAFETY: the caller passes a live promise.
    let held = unsafe { (*backing).marks & super::MARK_OF_INSTANCE != 0 };
    held && own_backing_promise(value) == Some(backing)
}

/// The class name in an error message about the subclass instance `instance`.
#[cold]
pub(super) fn instance_class_name(instance: f64) -> String {
    // SAFETY: the caller proved that `instance` is a subclass instance.
    unsafe { instance_object_ptr(instance) }
        .map(|obj| crate::object::object_member_class_id(obj))
        .and_then(crate::object::class_name_for_id)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Promise".to_string())
}

/// `super(executor)` for a `class X extends Promise`. Runs ECMA-262 27.2.3.1
/// (Promise constructor): allocate a backing `Promise` cell, create its
/// resolving functions, call `executor(resolve, reject)` (catching an abrupt
/// completion into a rejection), and stash the backing cell on the instance
/// under the hidden field. `executor` is the (required-callable) first
/// constructor argument; a non-callable executor throws a `TypeError`
/// synchronously per step 2.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_subclass_init(this: f64, executor: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let executor = scope.root_nanbox_f64(executor);
    if unsafe { instance_object_ptr(this.get_nanbox_f64()) }.is_none() {
        return this.get_nanbox_f64();
    }

    // 27.2.3.1 step 2: a non-callable executor throws a TypeError, before any
    // promise is created.
    if !super::spec_combinators::is_callable_value(executor.get_nanbox_f64()) {
        let msg = b"Promise resolver is not a function";
        let s = scope.root_string_ptr(crate::string::js_string_from_bytes(
            msg.as_ptr(),
            msg.len() as u32,
        ));
        let err = s.with_mut_ptr::<crate::StringHeader, _>(crate::error::CoreError::type_error);
        let v = err;
        crate::exception::throw_core(v);
    }

    // Build the backing promise + resolving functions, run the executor. Keep a
    // raw root on the backing cell across the string-key allocation below (which
    // can GC) by stashing it immediately after the executor runs.
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        super::js_promise_new() as i64
    ));
    let promise_ptr = crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64()) as *mut Promise;
    let (resolve_closure, reject_closure) =
        super::combinators::make_resolving_functions(promise_ptr);
    let resolve = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(resolve_closure as i64));
    let reject = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(reject_closure as i64));

    // 27.2.3.1 step 10: run the executor; a throw rejects the promise via the
    // shared resolving `reject` (so the [[AlreadyResolved]] guard makes a later
    // resolve/reject a no-op). `js_native_call_value` accepts both POINTER_TAG
    // closures and raw-pointer-bits closures, so `executor` is passed as-is.
    let args = [resolve.get_nanbox_f64(), reject.get_nanbox_f64()];
    if let Err(reason) = super::combinators::combinator_catch_js(|| unsafe {
        crate::promise::host_calls::call_value_this(
            executor.get_nanbox_f64(),
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        )
    }) {
        let reject = crate::value::js_nanbox_get_pointer(reject.get_nanbox_f64())
            as *const crate::closure::ClosureHeader;
        crate::promise::host_calls::call1(reject, crate::closure::plain_call_receiver(), reason);
    }

    stash_backing(&this, &promise);
    this.get_nanbox_f64()
}

/// Put the native promise `backing` holds on the instance `this` holds.
fn stash_backing(this: &crate::gc::RuntimeHandle<'_>, backing: &crate::gc::RuntimeHandle<'_>) {
    // #7795: arm the probe gate before the field exists, so no reader can
    // observe a stashed backing cell while the flag still says "never".
    PROMISE_SUBCLASS_EVER.store(true, std::sync::atomic::Ordering::Relaxed);
    let obj = unsafe { instance_object_ptr(this.get_nanbox_f64()) }
        .expect("rooted Promise subclass receiver must remain an object");
    // SAFETY: the live promise, read from its root.
    unsafe {
        let cell = crate::value::js_nanbox_get_pointer(backing.get_nanbox_f64()) as *mut Promise;
        (*cell).marks |= super::MARK_OF_INSTANCE;
    }
    // SAFETY: the live receiver, read from its root.
    unsafe {
        crate::runtime_state_key!(BACKING_KEY).put_object(obj, backing.get_nanbox_f64());
    }
}

/// Whether `new ctor(executor)` is [`construct`]. The first instance of a
/// program takes the general road, so that a program without a subclass of
/// Promise pays one load for the question.
#[inline]
pub(crate) fn constructs_directly(ctor: f64) -> bool {
    PROMISE_SUBCLASS_EVER.load(std::sync::atomic::Ordering::Relaxed) && makes_plain_instances(ctor)
}

/// Whether an instance of `ctor` is its prototype and a promise, with no code
/// of the program run to make it. A native realm constructs for real.
pub(super) fn makes_plain_instances(ctor: f64) -> bool {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return false;
    }
    crate::object::default_derived_constructor::constructs_only_promise(ctor)
}

/// `new ctor(executor)` for a class [`constructs_directly`] accepts.
pub(crate) fn construct(ctor: f64, executor: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let executor = scope.root_nanbox_f64(executor);
    let this = crate::object::allocate_plain_instance(ctor);
    js_promise_subclass_init(this, executor.get_nanbox_f64())
}

/// The instance of `ctor` whose promise is the native `backing`, for a class
/// [`makes_plain_instances`] accepts: what `NewPromiseCapability(ctor)` makes,
/// without the executor and the functions nobody else can hold.
pub(super) fn instance_over(ctor: f64, backing: *mut Promise) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let backing = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(backing as i64));
    let this = scope.root_nanbox_f64(crate::object::allocate_plain_instance(ctor));
    stash_backing(&this, &backing);
    this.get_nanbox_f64()
}
