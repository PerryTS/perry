//! TC39 explicit-resource-management globals: `DisposableStack`,
//! `AsyncDisposableStack`, and `SuppressedError` (#2875).
//!
//! Node 22+ exposes these as real global constructors. Perry already
//! desugars `using` / `await using` declarations, but the standalone stack
//! constructors and the `SuppressedError` error type were missing, so
//! `new DisposableStack()` / `new SuppressedError(...)` and the stack
//! instance methods (`use` / `adopt` / `defer` / `dispose` / `move` /
//! `disposed`) had no implementation.
//!
//! Representation
//! --------------
//! A stack instance is a GC-managed `ObjectHeader` (NaN-boxed pointer)
//! with two fields:
//!   field 0: disposers — an array of zero-arg closure values, in
//!            registration order. Each entry is invoked LIFO on dispose.
//!   field 1: disposed — a NaN-boxed bool.
//!
//! `use(resource)` stores `resource[Symbol.dispose]` (a bound method).
//! `adopt(value, onDispose)` stores a synthesized closure that calls
//! `onDispose(value)`. `defer(fn)` stores `fn` directly. All three are
//! reduced to "a callable invoked with no arguments at dispose time", so
//! `dispose()` is a single LIFO walk that unboxes each entry to a closure
//! pointer and calls `js_closure_call0`.
//!
//! `SuppressedError` is a plain `ObjectHeader` stamped with a reserved
//! class id and registered (once) via `js_register_class_extends_error`
//! so `err instanceof Error` and `err instanceof SuppressedError` hold.
//! It carries `name` / `message` / `error` / `suppressed` / `stack` as
//! named fields read through the ordinary by-name object getter.

use crate::array::{js_array_alloc, js_array_get_f64, js_array_length, js_array_push_f64};
use crate::closure::{
    is_closure_ptr, js_closure_alloc, js_closure_call0, js_closure_get_capture_ptr,
    js_closure_set_capture_ptr, native_call_value_this, ClosureHeader, JsThis,
};
use crate::object::{
    js_object_alloc, js_object_get_field_f64, js_object_set_field_by_name, js_object_set_field_f64,
    js_register_class_extends_error,
};
use crate::string::js_string_from_bytes;
use crate::value::{
    js_is_truthy, js_nanbox_get_pointer, js_nanbox_pointer, js_nanbox_string, JSValue, TAG_FALSE,
    TAG_TRUE, TAG_UNDEFINED,
};
use crate::{ArrayHeader, ObjectHeader};

/// Is `value` a callable closure value?
fn is_callable_value(value: f64) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let ptr = (jv.bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    is_closure_ptr(ptr)
}

/// Throw a `TypeError` with the given message. Never returns.
fn throw_type_error(msg: &str) -> ! {
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

/// GetDisposeMethod(V, hint) — read the disposer method off a resource value.
///
/// For `async` hint, prefer `[Symbol.asyncDispose]` and fall back to
/// `[Symbol.dispose]` (which the spec wraps so its result is awaited). For the
/// sync hint, read `[Symbol.dispose]`. Returns `undefined` when no callable
/// disposer is present. `resource` must be non-null/undefined.
fn resolve_dispose_method(resource: f64, want_async: bool) -> f64 {
    let undef = undefined();
    // The first of two reads can run a getter.
    let scope = crate::gc::RuntimeHandleScope::new();
    let resource = scope.root_nanbox_f64(resource);
    let read_sym = |short: &str| -> f64 {
        let sym = crate::symbol::well_known_symbol(short);
        if sym.is_null() {
            return undef;
        }
        let sym_f64 = f64::from_bits(JSValue::pointer(sym as *const u8).bits());
        unsafe { crate::symbol::js_object_get_symbol_property(resource.get_nanbox_f64(), sym_f64) }
    };
    if want_async {
        let m = read_sym("asyncDispose");
        if m.to_bits() != TAG_UNDEFINED && !JSValue::from_bits(m.to_bits()).is_null() {
            return m;
        }
    }
    let m = read_sym("dispose");
    if m.to_bits() != TAG_UNDEFINED && !JSValue::from_bits(m.to_bits()).is_null() {
        return m;
    }
    undef
}

// ---------------------------------------------------------------------------
// Bound dispose thunk: captures (method, resource) and invokes
// `method.call(resource)` at dispose time so `[Symbol.dispose]` bodies that
// read `this` observe the resource. Used by `stack.use(resource)`.
// ---------------------------------------------------------------------------

extern "C" fn bound_dispose_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let method = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let resource = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    if !is_callable_value(method) {
        return undefined();
    }
    unsafe { native_call_value_this(method, JsThis::from_f64(resource), std::ptr::null(), 0) }
}

fn make_bound_dispose_thunk(method: f64, resource: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let method = scope.root_nanbox_f64(method);
    let resource = scope.root_nanbox_f64(resource);
    let closure = js_closure_alloc(crate::fn_info!(bound_dispose_thunk, 0; with_declared(0)), 2);
    if closure.is_null() {
        return undefined();
    }
    js_closure_set_capture_ptr(closure, 0, method.get_nanbox_u64() as i64);
    js_closure_set_capture_ptr(closure, 1, resource.get_nanbox_u64() as i64);
    js_nanbox_pointer(closure as i64)
}

/// Reserved class id for a `DisposableStack` instance (`typeof` of the
/// instance is "object"; the constructor's "function" typeof comes from
/// the `globalThis` builtin-constructor list).
pub const CLASS_ID_DISPOSABLE_STACK: u32 = 0xFFFF_003C;
/// Reserved class id for an `AsyncDisposableStack` instance.
pub const CLASS_ID_ASYNC_DISPOSABLE_STACK: u32 = 0xFFFF_003D;
/// Reserved class id for a `SuppressedError` instance. Registered as an
/// Error subclass at first construction so `instanceof Error` holds.
///
/// #6364 — must stay OUT of the typed-array reserved range
/// (`0xFFFF0030..=0xFFFF003B`, Int8Array..Float16Array). This previously read
/// `0xFFFF_003B`, colliding with `CLASS_ID_FLOAT16_ARRAY`, which made
/// `err instanceof Float16Array` (and the reverse) true once `SuppressedError`
/// was wired into the codegen `instanceof` table. `0xFFFF_003E` is the first
/// free id after the DisposableStack/AsyncDisposableStack block below.
pub const CLASS_ID_SUPPRESSED_ERROR: u32 = 0xFFFF_003E;

// The internal slots of a stack (ECMA-262 27.3.3 / 27.4.3):
// [[DisposeCapability]] (the disposers array) and [[DisposableState]] (the
// disposed flag). They are private runtime-symbol keys of the instance's own
// layout, its first two keys: never a property, so a program property added
// later (`stack.x = 1`) takes a slot after them instead of replacing the
// disposers, and they are read and written by storage slot.
const FIELD_DISPOSERS: u32 = 0;
const FIELD_DISPOSED: u32 = 1;
const STACK_FIELD_COUNT: u32 = 2;
const STACK_SLOTS: [&crate::object::layout_desc::StaticAtom; STACK_FIELD_COUNT as usize] = [
    &crate::object::runtime_layouts::NP_SYMBOL_DISPOSE_CAPABILITY,
    &crate::object::runtime_layouts::NP_SYMBOL_DISPOSABLE_STATE,
];

#[inline]
fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

#[inline]
fn bool_f64(b: bool) -> f64 {
    f64::from_bits(if b { TAG_TRUE } else { TAG_FALSE })
}

/// Allocate an empty stack instance with the given class id, inheriting from
/// the realm's `%DisposableStack.prototype%` / `%AsyncDisposableStack.prototype%`
/// (which `move()` also requires). The prototype holds the reflective methods,
/// the `disposed` getter and `@@toStringTag`; a reserved class id names no
/// prototype of its own (#12629).
fn alloc_stack(class_id: u32) -> *mut ObjectHeader {
    let obj = js_object_alloc(class_id, STACK_FIELD_COUNT);
    if obj.is_null() {
        return obj;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    crate::object::shaped_symbols::define_internal_slots(&obj, &STACK_SLOTS);
    let name = if class_id == CLASS_ID_ASYNC_DISPOSABLE_STACK {
        "AsyncDisposableStack"
    } else {
        "DisposableStack"
    };
    let proto = scope.root_nanbox_f64(crate::object::builtin_prototype_value(name));
    obj.with_mut_ptr::<ObjectHeader, _>(|ptr| {
        crate::object::prototype_chain::object_link_class_default_prototype(
            ptr as usize,
            proto.get_nanbox_u64(),
        )
    });
    let arr = scope.root_raw_mut_ptr(js_array_alloc(0));
    obj.with_mut_ptr::<ObjectHeader, _>(|ptr| {
        let arr = arr.with_mut_ptr::<ArrayHeader, _>(|arr_ptr| arr_ptr);
        js_object_set_field_f64(ptr, FIELD_DISPOSERS, js_nanbox_pointer(arr as i64));
        js_object_set_field_f64(ptr, FIELD_DISPOSED, bool_f64(false));
    });
    obj.with_mut_ptr(|obj_ptr| obj_ptr)
}

/// Resolve a NaN-boxed receiver to a stack `ObjectHeader`, or null.
fn receiver_obj(stack: *mut ObjectHeader) -> *mut ObjectHeader {
    stack
}

fn stack_is_disposed(stack: *const ObjectHeader) -> bool {
    if stack.is_null() {
        return true;
    }
    js_is_truthy(js_object_get_field_f64(stack, FIELD_DISPOSED)) != 0
}

fn stack_disposers(stack: *const ObjectHeader) -> *mut ArrayHeader {
    if stack.is_null() {
        return std::ptr::null_mut();
    }
    let v = js_object_get_field_f64(stack, FIELD_DISPOSERS);
    js_nanbox_get_pointer(v) as *mut ArrayHeader
}

fn push_disposer(stack: *mut ObjectHeader, callable: f64) {
    if stack.is_null() {
        return;
    }
    // The push can grow the array, which allocates.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stack = scope.root_raw_mut_ptr(stack);
    let arr = stack.with_mut_ptr(|ptr: *mut ObjectHeader| stack_disposers(ptr));
    let new_arr = js_array_push_f64(arr, callable);
    stack.with_mut_ptr::<ObjectHeader, _>(|ptr| {
        js_object_set_field_f64(ptr, FIELD_DISPOSERS, js_nanbox_pointer(new_arr as i64))
    });
}

/// Throw a `ReferenceError` matching Node's "already-disposed" message.
fn throw_disposed() -> ! {
    let msg = js_string_from_bytes(
        b"Cannot add values to a disposed stack".as_ptr(),
        "Cannot add values to a disposed stack".len() as u32,
    );
    crate::exception::throw_core(crate::error::CoreError::reference_error(msg))
}

/// Invoke a single disposer value (a closure) with no arguments. Non-callable
/// entries are skipped (defensive — `use`/`adopt`/`defer` only ever store
/// closures).
fn call_disposer(callable: f64) {
    let jsv = JSValue::from_bits(callable.to_bits());
    if !jsv.is_pointer() {
        return;
    }
    let ptr = js_nanbox_get_pointer(callable) as *const ClosureHeader;
    if ptr.is_null() {
        return;
    }
    js_closure_call0(ptr, crate::closure::plain_call_receiver());
}

/// Run every registered disposer in LIFO order and clear the array. Marks the
/// stack disposed first so a disposer that re-enters observes `.disposed`.
fn run_disposers(stack: *mut ObjectHeader) {
    if stack.is_null() {
        return;
    }
    // A disposer is user code: the stack and its disposers are held in roots
    // across every call and read back after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stack = scope.root_raw_mut_ptr(stack);
    stack.with_mut_ptr::<ObjectHeader, _>(|ptr| {
        js_object_set_field_f64(ptr, FIELD_DISPOSED, bool_f64(true))
    });
    let arr =
        scope.root_raw_mut_ptr(stack.with_mut_ptr(|ptr: *mut ObjectHeader| stack_disposers(ptr)));
    let len = arr.with_mut_ptr(|arr: *mut ArrayHeader| {
        if arr.is_null() {
            0
        } else {
            js_array_length(arr)
        }
    });
    for i in (0..len).rev() {
        let callable = arr.with_mut_ptr(|arr: *mut ArrayHeader| js_array_get_f64(arr, i));
        call_disposer(callable);
    }
    // Replace with an empty array so the disposers can be collected.
    let empty = js_array_alloc(0);
    stack.with_mut_ptr::<ObjectHeader, _>(|ptr| {
        js_object_set_field_f64(ptr, FIELD_DISPOSERS, js_nanbox_pointer(empty as i64))
    });
}

// ---------------------------------------------------------------------------
// `adopt` closure: captures (value, onDispose) and calls onDispose(value).
// ---------------------------------------------------------------------------

extern "C" fn adopt_disposer_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let value = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let on_dispose = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    let cb = JSValue::from_bits(on_dispose.to_bits());
    if cb.is_pointer() {
        let cb_ptr = js_nanbox_get_pointer(on_dispose) as *const ClosureHeader;
        if !cb_ptr.is_null() {
            crate::closure::js_closure_call1(cb_ptr, crate::closure::plain_call_receiver(), value);
        }
    }
    undefined()
}

fn make_adopt_disposer(value: f64, on_dispose: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let on_dispose = scope.root_nanbox_f64(on_dispose);
    let closure = js_closure_alloc(
        crate::fn_info!(adopt_disposer_thunk, 0; with_declared(0)),
        2,
    );
    if closure.is_null() {
        return undefined();
    }
    js_closure_set_capture_ptr(closure, 0, value.get_nanbox_u64() as i64);
    js_closure_set_capture_ptr(closure, 1, on_dispose.get_nanbox_u64() as i64);
    js_nanbox_pointer(closure as i64)
}

// ---------------------------------------------------------------------------
// DisposableStack FFI surface.
// ---------------------------------------------------------------------------

/// `new DisposableStack()`
#[unsafe(no_mangle)]
pub extern "C" fn js_disposable_stack_new() -> *mut ObjectHeader {
    alloc_stack(CLASS_ID_DISPOSABLE_STACK)
}

/// `new AsyncDisposableStack()`
#[unsafe(no_mangle)]
pub extern "C" fn js_async_disposable_stack_new() -> *mut ObjectHeader {
    alloc_stack(CLASS_ID_ASYNC_DISPOSABLE_STACK)
}

/// `stack.disposed` getter → bool.
#[unsafe(no_mangle)]
pub extern "C" fn js_disposable_stack_disposed(stack: *mut ObjectHeader) -> f64 {
    bool_f64(stack_is_disposed(receiver_obj(stack)))
}

/// `stack.defer(onDispose)` → undefined. Stores the callback to run at
/// dispose time. Throws ReferenceError if the stack is already disposed and
/// TypeError if `onDispose` is not callable.
#[unsafe(no_mangle)]
pub extern "C" fn js_disposable_stack_defer(stack: *mut ObjectHeader, on_dispose: f64) -> f64 {
    let obj = receiver_obj(stack);
    if stack_is_disposed(obj) {
        throw_disposed();
    }
    if !is_callable_value(on_dispose) {
        throw_type_error("DisposableStack.prototype.defer requires a callable argument");
    }
    push_disposer(obj, on_dispose);
    undefined()
}

/// Shared `use(resource)` implementation for both sync and async stacks.
/// `want_async` selects `[Symbol.asyncDispose]` (with sync fallback) vs the
/// plain `[Symbol.dispose]`. Stores a bound disposer so the disposer method
/// runs with `this === resource`. Returns the resource unchanged. `null` /
/// `undefined` resources add no disposer (per spec). Throws TypeError when the
/// resource is a non-nullish value with no callable disposer.
fn disposable_stack_use_impl(stack: *mut ObjectHeader, resource: f64, want_async: bool) -> f64 {
    let obj = receiver_obj(stack);
    if stack_is_disposed(obj) {
        throw_disposed();
    }
    let jsv = JSValue::from_bits(resource.to_bits());
    if jsv.is_null() || jsv.is_undefined() {
        return resource;
    }
    // Reading the method can run a getter, and the thunk is an allocation.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stack = scope.root_raw_mut_ptr(obj);
    let resource = scope.root_nanbox_f64(resource);
    let method = resolve_dispose_method(resource.get_nanbox_f64(), want_async);
    if method.to_bits() == TAG_UNDEFINED {
        let sym = if want_async {
            "Symbol.asyncDispose"
        } else {
            "Symbol.dispose"
        };
        throw_type_error(&format!(
            "The value used with `using` must have a {sym} method"
        ));
    }
    if !is_callable_value(method) {
        throw_type_error("The Symbol.dispose / Symbol.asyncDispose property must be callable");
    }
    let disposer = make_bound_dispose_thunk(method, resource.get_nanbox_f64());
    stack.with_mut_ptr(|ptr| push_disposer(ptr, disposer));
    resource.get_nanbox_f64()
}

/// `stack.use(resource)` → resource (DisposableStack — sync hint).
#[unsafe(no_mangle)]
pub extern "C" fn js_disposable_stack_use(stack: *mut ObjectHeader, resource: f64) -> f64 {
    disposable_stack_use_impl(stack, resource, false)
}

/// `asyncStack.use(resource)` → resource (AsyncDisposableStack — async hint,
/// falling back to `[Symbol.dispose]`).
#[unsafe(no_mangle)]
pub extern "C" fn js_async_disposable_stack_use(stack: *mut ObjectHeader, resource: f64) -> f64 {
    disposable_stack_use_impl(stack, resource, true)
}

/// `stack.adopt(value, onDispose)` → value. Stores a disposer that calls
/// `onDispose(value)`. Throws ReferenceError if already disposed and TypeError
/// if `onDispose` is not callable.
#[unsafe(no_mangle)]
pub extern "C" fn js_disposable_stack_adopt(
    stack: *mut ObjectHeader,
    value: f64,
    on_dispose: f64,
) -> f64 {
    let obj = receiver_obj(stack);
    if stack_is_disposed(obj) {
        throw_disposed();
    }
    if !is_callable_value(on_dispose) {
        throw_type_error("DisposableStack.prototype.adopt requires a callable second argument");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stack = scope.root_raw_mut_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let disposer = make_adopt_disposer(value.get_nanbox_f64(), on_dispose);
    stack.with_mut_ptr(|ptr| push_disposer(ptr, disposer));
    value.get_nanbox_f64()
}

/// `stack.dispose()` → undefined. Runs all disposers LIFO. Idempotent: a
/// second call is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn js_disposable_stack_dispose(stack: *mut ObjectHeader) -> f64 {
    let obj = receiver_obj(stack);
    if !stack_is_disposed(obj) {
        run_disposers(obj);
    }
    undefined()
}

/// `stack[Symbol.dispose]()` — alias of `dispose()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_disposable_stack_symbol_dispose(stack: *mut ObjectHeader) -> f64 {
    js_disposable_stack_dispose(stack)
}

/// `stack.move()` → a new stack that takes ownership of the disposers; the
/// receiver is marked disposed (without running them). Throws ReferenceError
/// if already disposed.
#[unsafe(no_mangle)]
pub extern "C" fn js_disposable_stack_move(stack: *mut ObjectHeader) -> f64 {
    let obj = receiver_obj(stack);
    if stack_is_disposed(obj) {
        throw_disposed();
    }
    let class_id = unsafe { (*obj).class_id };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let fresh = alloc_stack(class_id);
    if fresh.is_null() {
        return undefined();
    }
    let fresh = scope.root_raw_mut_ptr(fresh);
    // Transfer the disposers array wholesale.
    let arr = obj.with_mut_ptr(|obj_ptr| js_object_get_field_f64(obj_ptr, FIELD_DISPOSERS));
    fresh.with_mut_ptr(|fresh_ptr| js_object_set_field_f64(fresh_ptr, FIELD_DISPOSERS, arr));
    // Empty + mark the source disposed (without running anything).
    let empty = js_array_alloc(0);
    obj.with_mut_ptr::<ObjectHeader, _>(|ptr| {
        js_object_set_field_f64(ptr, FIELD_DISPOSERS, js_nanbox_pointer(empty as i64));
        js_object_set_field_f64(ptr, FIELD_DISPOSED, bool_f64(true));
    });
    fresh.with_mut_ptr::<ObjectHeader, _>(|fresh_ptr| js_nanbox_pointer(fresh_ptr as i64))
}

/// `asyncStack.disposeAsync()` → Promise<undefined>. Synchronously runs the
/// registered async disposers in LIFO order (each is invoked with no args;
/// the returned promise of each is not awaited in this implementation — see
/// follow-up note in the PR) and resolves a Promise. The disposers still run
/// in the correct LIFO order, which is what the parity coverage checks.
#[unsafe(no_mangle)]
pub extern "C" fn js_async_disposable_stack_dispose_async(stack: *mut ObjectHeader) -> f64 {
    let obj = receiver_obj(stack);
    if !stack_is_disposed(obj) {
        run_disposers(obj);
    }
    let promise = crate::promise::js_promise_resolved(undefined());
    js_nanbox_pointer(promise as i64)
}

/// `asyncStack[Symbol.asyncDispose]()` — alias of `disposeAsync()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_async_disposable_stack_symbol_async_dispose(stack: *mut ObjectHeader) -> f64 {
    js_async_disposable_stack_dispose_async(stack)
}

// ---------------------------------------------------------------------------
// SuppressedError.
// ---------------------------------------------------------------------------

fn register_suppressed_error_once() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        js_register_class_extends_error(CLASS_ID_SUPPRESSED_ERROR);
    });
}

/// `new SuppressedError(error, suppressed, message?)` → an Error-subclass
/// object carrying `.error`, `.suppressed`, `.message`, `.name`, `.stack`.
#[unsafe(no_mangle)]
pub extern "C" fn js_suppressed_error_new(error: f64, suppressed: f64, message: f64) -> f64 {
    register_suppressed_error_once();
    // Both errors are held across every allocation below.
    let scope = crate::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    let suppressed = scope.root_nanbox_f64(suppressed);
    let message = scope.root_nanbox_f64(message);
    let obj = js_object_alloc(CLASS_ID_SUPPRESSED_ERROR, 6);
    if obj.is_null() {
        return undefined();
    }
    // Spec: `error` / `suppressed` / `message` are non-enumerable own data
    // properties { writable:true, enumerable:false, configurable:true }. The
    // `name` default ("SuppressedError") lives on `SuppressedError.prototype`,
    // so it is *not* set as an own property here.
    // #6949(b): `obj` is a raw Rust local — neither a GC root nor a shadow slot
    // — and everything below it allocates: `js_string_from_bytes` per key,
    // `js_object_set_field_by_name` when the object grows, and
    // `js_string_coerce` on the message. Any of those can collect and EVACUATE.
    //
    // A single rebind after the coercion would not be enough here for two
    // reasons: the closure captures `obj` BY VALUE, so every `set_nonenum` call
    // would keep using the address captured at definition time; and
    // `object_set_static_prototype` at the end keys a SIDE TABLE on
    // `obj as usize`, so a stale address does not fault — it files the
    // prototype under an address nothing will look up, and `instanceof
    // SuppressedError` quietly stops resolving.
    //
    // So root once and re-read at every use, which is what the handle gives —
    // through `across_mut`, so the pre-call address is never *nameable* (#7341).
    // Note the second `across_mut` below is not cosmetic: `set_property_attrs`
    // keys the attribute side table on `obj as usize`, and it runs AFTER
    // `js_object_set_field_by_name`, which allocates when the object grows. A
    // pre-call address there does not fault — it files the attributes under an
    // address nothing will look up, and the property silently becomes
    // enumerable.
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let set_nonenum = |key: &str, value: &crate::gc::RuntimeHandle<'_>| {
        let (key_ptr, obj) = obj_handle.across_mut::<crate::object::ObjectHeader, _>(|| {
            js_string_from_bytes(key.as_ptr(), key.len() as u32)
        });
        let ((), obj) = obj_handle.across_mut::<crate::object::ObjectHeader, _>(|| {
            js_object_set_field_by_name(obj, key_ptr, value.get_nanbox_f64())
        });
        crate::object::set_property_attrs(
            obj as usize,
            key.to_string(),
            crate::object::PropertyAttrs::new(true, false, true),
        );
    };
    set_nonenum("error", &error);
    set_nonenum("suppressed", &suppressed);
    // `message` is only installed when the argument is not `undefined`; an
    // absent message falls through to `SuppressedError.prototype.message` ("").
    let msg_jsv = JSValue::from_bits(message.get_nanbox_u64());
    if !msg_jsv.is_undefined() {
        if !msg_jsv.is_any_string() {
            let coerced = crate::builtins::js_string_coerce(message.get_nanbox_f64());
            message.set_nanbox_f64(js_nanbox_string(coerced as i64));
        }
        set_nonenum("message", &message);
    }
    // Link the instance to `SuppressedError.prototype` so `name`/`message`
    // defaults and `instanceof SuppressedError` resolve through the chain.
    //
    // The NaN-box of the result is built LAST, after every allocating call. The
    // pre-#7341 shape built it before the prototype lookup and returned that
    // copy, which is a stale address by the same argument as everything above —
    // `js_nanbox_pointer` freezes an address into a return value the collector
    // cannot rewrite.
    let (proto, obj) = obj_handle.across_mut::<crate::object::ObjectHeader, _>(|| {
        crate::object::builtin_prototype_value("SuppressedError")
    });
    let ((), obj) = obj_handle.across_mut::<crate::object::ObjectHeader, _>(|| {
        if proto.to_bits() != TAG_UNDEFINED && js_nanbox_get_pointer(proto) != 0 {
            crate::object::prototype_chain::object_set_static_prototype(
                obj as usize,
                proto.to_bits(),
            );
        }
    });
    js_nanbox_pointer(obj as i64)
}

// ---------------------------------------------------------------------------
// Keepalive anchors — these `#[unsafe(no_mangle)]` fns are only ever called from
// generated code (the codegen `new` arm + the native-module dispatch table),
// so the whole-program-LLVM auto-optimize bitcode rebuild would otherwise
// dead-strip them (see project_auto_optimize_keepalive_3320). `#[used]`
// survives the bitcode pipeline.
// ---------------------------------------------------------------------------

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_DISPOSABLE_STACK_NEW: extern "C" fn() -> *mut ObjectHeader = js_disposable_stack_new;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ASYNC_DISPOSABLE_STACK_NEW: extern "C" fn() -> *mut ObjectHeader =
    js_async_disposable_stack_new;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_DISPOSABLE_STACK_DISPOSED: extern "C" fn(*mut ObjectHeader) -> f64 =
    js_disposable_stack_disposed;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_DISPOSABLE_STACK_DEFER: extern "C" fn(*mut ObjectHeader, f64) -> f64 =
    js_disposable_stack_defer;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_DISPOSABLE_STACK_USE: extern "C" fn(*mut ObjectHeader, f64) -> f64 =
    js_disposable_stack_use;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ASYNC_DISPOSABLE_STACK_USE: extern "C" fn(*mut ObjectHeader, f64) -> f64 =
    js_async_disposable_stack_use;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_DISPOSABLE_STACK_ADOPT: extern "C" fn(*mut ObjectHeader, f64, f64) -> f64 =
    js_disposable_stack_adopt;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_DISPOSABLE_STACK_DISPOSE: extern "C" fn(*mut ObjectHeader) -> f64 =
    js_disposable_stack_dispose;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_DISPOSABLE_STACK_SYMBOL_DISPOSE: extern "C" fn(*mut ObjectHeader) -> f64 =
    js_disposable_stack_symbol_dispose;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_DISPOSABLE_STACK_MOVE: extern "C" fn(*mut ObjectHeader) -> f64 =
    js_disposable_stack_move;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ASYNC_DISPOSABLE_STACK_DISPOSE_ASYNC: extern "C" fn(*mut ObjectHeader) -> f64 =
    js_async_disposable_stack_dispose_async;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ASYNC_DISPOSABLE_STACK_SYMBOL_ASYNC_DISPOSE: extern "C" fn(*mut ObjectHeader) -> f64 =
    js_async_disposable_stack_symbol_async_dispose;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_SUPPRESSED_ERROR_NEW: extern "C" fn(f64, f64, f64) -> f64 = js_suppressed_error_new;

#[cfg(test)]
mod tests {
    use super::*;

    /// A stack born by the runtime (`new`, an aliased constructor, `move()`)
    /// inherits the realm prototype, so `instanceof`, `stack.use` read as a
    /// value and `Object.prototype.toString` see what node sees (#12629).
    #[test]
    fn a_new_stack_inherits_its_intrinsic_prototype() {
        let births: [(extern "C" fn() -> *mut ObjectHeader, &str); 2] = [
            (js_disposable_stack_new, "DisposableStack"),
            (js_async_disposable_stack_new, "AsyncDisposableStack"),
        ];
        for (birth, name) in births {
            let want = crate::object::builtin_prototype_value(name);
            assert_ne!(want.to_bits(), TAG_UNDEFINED, "{name}.prototype exists");
            let stack = birth();
            let proto = crate::object::js_object_get_prototype_of(js_nanbox_pointer(stack as i64));
            assert_eq!(proto.to_bits(), want.to_bits(), "new {name}()");
            let moved = js_disposable_stack_move(stack);
            let proto = crate::object::js_object_get_prototype_of(moved);
            assert_eq!(proto.to_bits(), want.to_bits(), "{name}.prototype.move()");
        }
    }

    static RAN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    extern "C" fn count_disposal(_: *const ClosureHeader, _: JsThis) -> f64 {
        RAN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        undefined()
    }

    fn json(value: f64) -> String {
        // SAFETY: a value of a live test object.
        let text = unsafe { crate::json::js_json_stringify(value, 0) };
        crate::validators::received::read_js_string_pub(js_nanbox_string(text as i64))
    }

    fn own_names(stack: *mut ObjectHeader) -> String {
        json(crate::object::js_object_get_own_property_names(
            js_nanbox_pointer(stack as i64),
        ))
    }

    fn set_named(stack: *mut ObjectHeader, name: &str, value: f64) {
        let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(stack, key, value);
    }

    /// The disposers and the disposed flag are internal slots (ECMA-262
    /// 27.3.3 [[DisposeCapability]] / [[DisposableState]]): a stack owns no
    /// property, and program properties added before and after `defer` take
    /// their own slots, so `dispose()` still runs every disposer and `move()`
    /// hands them over (they used to land in field 0 and replace the
    /// disposers).
    #[test]
    fn program_properties_leave_the_stack_slots_intact() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _ = crate::state::state();
        let births: [extern "C" fn() -> *mut ObjectHeader; 2] =
            [js_disposable_stack_new, js_async_disposable_stack_new];
        for birth in births {
            RAN.store(0, std::sync::atomic::Ordering::SeqCst);
            let scope = crate::gc::RuntimeHandleScope::new();
            let stack = scope.root_raw_mut_ptr(birth());
            let ptr = || stack.get_raw_mut_ptr::<ObjectHeader>();
            assert_eq!(own_names(ptr()), "[]");
            assert_eq!(json(js_nanbox_pointer(ptr() as i64)), "{}");

            set_named(ptr(), "x", 1.0);
            let disposer = scope.root_nanbox_f64(js_nanbox_pointer(js_closure_alloc(
                crate::fn_info!(count_disposal, 0),
                0,
            ) as i64));
            js_disposable_stack_defer(ptr(), disposer.get_nanbox_f64());
            // Enough program keys to leave the inline slots behind.
            for i in 0..40 {
                set_named(ptr(), &format!("k{i}"), i as f64);
            }
            js_disposable_stack_defer(ptr(), disposer.get_nanbox_f64());
            assert!(own_names(ptr()).starts_with("[\"x\",\"k0\","));
            assert!(json(js_nanbox_pointer(ptr() as i64)).starts_with("{\"x\":1,\"k0\":0,"));
            assert_eq!(js_disposable_stack_disposed(ptr()).to_bits(), TAG_FALSE);

            // move() hands both disposers to a fresh stack with its own slots.
            let moved = scope.root_nanbox_f64(js_disposable_stack_move(ptr()));
            let moved_ptr = || js_nanbox_get_pointer(moved.get_nanbox_f64()) as *mut ObjectHeader;
            assert_eq!(js_disposable_stack_disposed(ptr()).to_bits(), TAG_TRUE);
            assert_eq!(own_names(moved_ptr()), "[]");
            set_named(moved_ptr(), "y", 2.0);
            js_disposable_stack_dispose(moved_ptr());
            assert_eq!(RAN.load(std::sync::atomic::Ordering::SeqCst), 2);
            assert_eq!(
                js_disposable_stack_disposed(moved_ptr()).to_bits(),
                TAG_TRUE
            );
            assert_eq!(own_names(moved_ptr()), "[\"y\"]");
            // The program values stayed where the program put them.
            let x = js_string_from_bytes(b"x".as_ptr(), 1);
            assert_eq!(
                crate::object::js_object_get_field_by_name(ptr(), x).to_number(),
                1.0
            );
        }
    }
}
