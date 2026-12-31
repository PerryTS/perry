//! Host-runtime bridging for the #6559 interpreter.
//!
//! Everything the interpreter does to real values routes through the SAME
//! generic helpers compiled code uses for dynamic (unknown-shape) receivers:
//! `js_dyn_index_get/set` for member access,
//! `js_native_call_method` for `obj.m(...)` (builtin prototypes, host
//! closures stored as fields — with `this` bound to the receiver — plus
//! `call`/`apply`/`bind`), `js_native_call_value` for plain calls, and
//! `js_new_function_construct` for `new` on host constructors. That is what
//! makes the bridging bidirectional for free: an interpreted closure IS a
//! runtime closure, so host code dispatches into it through the exact same
//! towers.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::fast_hash::FastKeyHasher;

use super::{root_get, root_push, roots_truncate};

thread_local! {
    /// Property name → its canonical INTERNED `StringHeader`. A key that is
    /// not interned makes the object getter's inline-cache fast lane bail to the full slow
    /// scan (the lane gates on `GC_FLAG_INTERNED`). For property-heavy codegen
    /// (TypeBox's `value.providers` / `value.name` / … millions of reads) that
    /// is the dominant `get_field_by_name` cost (#6693). Interning each name
    /// once (in the longlived arena, then registered canonical) lets repeated
    /// reads hit the read-plan IC. Rooted by `scan_member_key_cache_mut`.
    static MEMBER_KEY_CACHE: RefCell<HashMap<Box<str>, *const crate::string::StringHeader, FastKeyHasher>> =
        const { RefCell::new(HashMap::with_hasher(FastKeyHasher)) };
}

fn cached_member_key(name: &str) -> Option<*const crate::string::StringHeader> {
    MEMBER_KEY_CACHE.with(|c| c.borrow().get(name).copied())
}

/// Canonical interned key for `name` (cached). First use allocates it in the
/// longlived arena and interns it; the canonical pointer is reused thereafter.
fn interned_member_key(name: &str) -> *const crate::string::StringHeader {
    if let Some(ptr) = cached_member_key(name) {
        return ptr;
    }
    let ll = crate::string::js_string_from_bytes_longlived(name.as_ptr(), name.len() as u32);
    let hash = crate::object::key_content_hash(ll);
    let canonical = crate::string::js_string_intern(ll, hash);
    MEMBER_KEY_CACHE.with(|c| {
        c.borrow_mut().insert(name.into(), canonical);
    });
    canonical
}

/// Mark + rewrite the cached interned member keys (they may be canonicals in a
/// moving arena, unlike the always-longlived env keys, so the rewrite matters).
pub(super) fn scan_member_key_cache_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    MEMBER_KEY_CACHE.with(|c| {
        for ptr in c.borrow_mut().values_mut() {
            visitor.visit_tagged_raw_const_ptr_slot(ptr, crate::value::STRING_TAG);
        }
    });
}

/// `base.name` of a plain heap object whose `name` was read before: the getter
/// the generic read ends in, without the dispatch on the receiver. `None` for
/// every other receiver, and for a new name: interning it allocates.
fn plain_object_get(base: f64, name: &str) -> Option<f64> {
    let jv = crate::value::JSValue::from_bits(base.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let addr = crate::value::js_nanbox_get_pointer(base) as usize;
    if crate::value::addr_class::is_handle_band(addr) {
        return None;
    }
    let h = unsafe { crate::value::addr_class::try_read_gc_header(addr) }?;
    if crate::gc_type_is_not_object!(h.obj_type) {
        return None;
    }
    let key = cached_member_key(name)?;
    Some(crate::object::js_object_get_field_by_name_f64(
        addr as *const crate::object::ObjectHeader,
        key,
    ))
}

pub(crate) fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) fn null() -> f64 {
    f64::from_bits(crate::value::TAG_NULL)
}

pub(crate) fn boolean(b: bool) -> f64 {
    f64::from_bits(crate::value::JSValue::bool(b).bits())
}

pub(crate) fn is_undefined(v: f64) -> bool {
    crate::value::JSValue::from_bits(v.to_bits()).is_undefined()
}

pub(crate) fn is_nullish(v: f64) -> bool {
    let jv = crate::value::JSValue::from_bits(v.to_bits());
    jv.is_undefined() || jv.is_null()
}

pub(crate) fn truthy(v: f64) -> bool {
    crate::value::js_is_truthy(v) != 0
}

pub(crate) fn make_string(s: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    crate::value::js_nanbox_string(ptr as i64)
}

/// Decode any runtime string (heap or SSO) into an owned Rust String.
pub(crate) fn read_string(v: f64) -> Option<String> {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    match crate::string::str_bytes_from_jsvalue(v, &mut scratch) {
        Some((ptr, len)) if !ptr.is_null() || len == 0 => {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
        _ => None,
    }
}

/// JS ToString (spec coercion, matches the runtime's own paths).
pub(crate) fn to_string_value(v: f64) -> f64 {
    let ptr = crate::value::js_jsvalue_to_string(v);
    crate::value::js_nanbox_string(ptr as i64)
}

pub(crate) fn to_rust_string(v: f64) -> String {
    let v_idx = root_push(v);
    let s = to_string_value(root_get(v_idx));
    roots_truncate(v_idx);
    read_string(s).unwrap_or_default()
}

// ── throws ─────────────────────────────────────────────────────────────────

fn throw_error_kind(kind: u32, message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let err = crate::error::CoreError::kind(kind, msg);
    crate::exception::throw_core(err)
}

pub(crate) fn throw_type_error(message: &str) -> ! {
    throw_error_kind(crate::error::ERROR_KIND_TYPE_ERROR, message)
}

pub(crate) fn throw_reference_error(message: &str) -> ! {
    throw_error_kind(crate::error::ERROR_KIND_REFERENCE_ERROR, message)
}

pub(crate) fn throw_range_error(message: &str) -> ! {
    throw_error_kind(crate::error::ERROR_KIND_RANGE_ERROR, message)
}

pub(crate) fn throw_syntax_error(message: &str) -> ! {
    throw_error_kind(crate::error::ERROR_KIND_SYNTAX_ERROR, message)
}

pub(crate) fn throw_eval_error(message: &str) -> ! {
    throw_error_kind(crate::error::ERROR_KIND_EVAL_ERROR, message)
}

fn wasm_codegen_error(api: &str) -> crate::error::CoreError {
    let message = format!("{api}(): Wasm code generation disallowed by embedder");
    let message = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::error::CoreError::named_bytes(b"CompileError", message)
}

pub(crate) fn wasm_codegen_rejection(api: &str) -> f64 {
    let promise = crate::promise::js_promise_rejected(wasm_codegen_error(api).value());
    crate::value::js_nanbox_pointer(promise as i64)
}

pub(crate) fn throw_wasm_codegen_error(api: &str) -> ! {
    crate::exception::throw_core(wasm_codegen_error(api))
}

/// The diagnostic contract of #6559: anything outside the interpreter subset
/// throws a TypeError that NAMES the construct, so gaps met in the wild show
/// up as actionable errors, never as silent miscomputation.
pub(crate) fn throw_unsupported(construct: &str) -> ! {
    throw_type_error(&format!(
        "perry runtime interpreter (new Function, #6559): unsupported construct: {construct}"
    ))
}

// ── property access ────────────────────────────────────────────────────────

/// `base.name` — generic named property read on any value.
pub(crate) fn get_member(base: f64, name: &str) -> f64 {
    if is_nullish(base) {
        throw_type_error(&format!(
            "Cannot read properties of {} (reading '{name}')",
            if is_undefined(base) {
                "undefined"
            } else {
                "null"
            }
        ));
    }
    // The two receivers whose length a loop reads again and again.
    if name == "length"
        && (crate::value::JSValue::from_bits(base.to_bits()).is_any_string()
            || is_array_value(base))
    {
        return crate::value::js_value_length_f64(base);
    }
    // A function's default `prototype` is born on first read, as codegen's `F.prototype`.
    if name == "prototype" && crate::object::is_callable_function_value(base) {
        let proto = crate::object::js_function_prototype_value_for_read(base);
        if !is_undefined(proto) {
            return proto;
        }
    }
    if let Some(value) = plain_object_get(base, name) {
        return value;
    }
    // `base["name"]`: one read for every receiver, primitives included.
    let base_idx = root_push(base);
    let key = crate::value::js_nanbox_string(interned_member_key(name) as i64);
    let value = crate::value::js_dyn_index_get(root_get(base_idx), key);
    roots_truncate(base_idx);
    value
}

/// `base[key]` — generic computed read (arrays, strings, objects, maps…).
pub(crate) fn get_index(base: f64, key: f64) -> f64 {
    crate::value::js_dyn_index_get(base, key)
}

/// `base[key] = value` (also used for `base.name = value` with a string key).
///
/// R-INTERP-NS: a write of a protected holder (`interp_protected_holder`)
/// runs as the interpreted write of that holder.
pub(crate) fn set_index(base: f64, key: f64, value: f64, strict: bool) {
    // SAFETY: a live operand.
    let holder = unsafe { crate::object::builtin_proto::interp_protected_holder(base) };
    crate::dyn_eval_hooks::interp_write_scope(holder, || {
        crate::proxy::js_put_value_set(base, key, value, base, strict as i32)
    });
}

/// `delete base[key]`, as [`set_index`] for R-INTERP-NS.
pub(crate) fn delete_index(base: f64, key: f64) -> bool {
    // SAFETY: a live operand.
    let holder = unsafe { crate::object::builtin_proto::interp_protected_holder(base) };
    crate::dyn_eval_hooks::interp_write_scope(holder, || {
        crate::object::js_object_delete_dynamic_value(base, key) != 0
    })
}

/// `super.x = value`: the setter or attributes come from `base`, the write goes
/// to `receiver`, which decides for R-INTERP-NS.
pub(crate) fn set_super(base: f64, key: f64, value: f64, receiver: f64) {
    // SAFETY: a live operand.
    let holder = unsafe { crate::object::builtin_proto::interp_protected_holder(receiver) };
    crate::dyn_eval_hooks::interp_write_scope(holder, || {
        crate::proxy::js_put_value_set(base, key, value, receiver, 1)
    });
}

/// DefinePropertyOrThrow, which never consults the prototype chain.
/// `descriptor` holds the fields the property gets; an accessor keeps the half
/// it does not name.
pub(crate) fn define_own(target: f64, key: f64, descriptor: &[(&str, f64)]) {
    let target_idx = root_push(target);
    let key_idx = root_push(key);
    let value_idxs: Vec<usize> = descriptor
        .iter()
        .map(|(_, value)| root_push(*value))
        .collect();
    let desc_idx = root_push(object_new());
    for ((name, _), value_idx) in descriptor.iter().zip(value_idxs) {
        set_member(root_get(desc_idx), name, root_get(value_idx));
    }
    // SAFETY: a live operand.
    let holder =
        unsafe { crate::object::builtin_proto::interp_protected_holder(root_get(target_idx)) };
    crate::dyn_eval_hooks::interp_write_scope(holder, || {
        crate::object::js_object_define_property(
            root_get(target_idx),
            root_get(key_idx),
            root_get(desc_idx),
        )
    });
    roots_truncate(target_idx);
}

/// A non-enumerable own data property: a method or `constructor` is writable
/// and configurable, a class's `prototype` is neither.
pub(crate) fn define_hidden(target: f64, key: f64, value: f64, writable_configurable: bool) {
    let open = boolean(writable_configurable);
    define_own(
        target,
        key,
        &[("value", value), ("writable", open), ("configurable", open)],
    );
}

/// CreateDataPropertyOrThrow.
pub(crate) fn define_data(target: f64, key: f64, value: f64) {
    let yes = boolean(true);
    define_own(
        target,
        key,
        &[
            ("value", value),
            ("writable", yes),
            ("enumerable", yes),
            ("configurable", yes),
        ],
    );
}

pub(crate) fn set_member(base: f64, name: &str, value: f64) {
    let base_idx = root_push(base);
    let value_idx = root_push(value);
    let key = make_string(name);
    set_index(root_get(base_idx), key, root_get(value_idx), false);
    roots_truncate(base_idx);
}

// ── calls ──────────────────────────────────────────────────────────────────

/// Plain call `f(args…)` with an explicit `this` (undefined for ordinary
/// calls). Mirrors the runtime's own `Function.prototype.call` plumbing:
/// pass the receiver explicitly and dispatch through the arity-aware
/// value-call tower.
///
/// R-INTERP-NS: the callee word names `callee` for the call, so a
/// write-acting built-in knows the interpreter called it directly.
pub(crate) fn call_function(callee: f64, this: f64, args: &[f64]) -> f64 {
    let (named, receiver) = named_callee(callee, this, args);
    let mode = match receiver {
        Some(_) => crate::dyn_eval_hooks::ADDS_ONLY,
        None => 0,
    };
    let call = || {
        crate::dyn_eval_hooks::with_interp_callee(named, mode, || unsafe {
            crate::closure::native_call_value_this(
                callee,
                crate::closure::JsThis::from_f64(this),
                args.as_ptr(),
                args.len(),
            )
        })
    };
    // A built-in handed its receiver explicitly may write to it
    // (`Array.prototype.push.call(o, v)`).
    match receiver {
        Some(receiver) if crate::builtin_write_guard::is_builtin_function(named) => {
            // SAFETY: an operand of the live call.
            let holder = unsafe { crate::object::builtin_proto::interp_protected_holder(receiver) };
            crate::dyn_eval_hooks::interp_write_scope(
                crate::dyn_eval_hooks::holder_in_mode(holder, mode),
                call,
            )
        }
        _ => call(),
    }
}

/// The function a call of `callee` calls for the interpreter, and the receiver
/// it is handed explicitly: `f` for `f.call(r, ..)`, `f.apply(r, ..)`,
/// `Reflect.apply(f, r, ..)` and `f.bind(r)(..)`, else `callee`.
fn named_callee(callee: f64, this: f64, args: &[f64]) -> (f64, Option<f64>) {
    let plain = (callee, None);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let bits = callee.to_bits();
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        return plain;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(addr) {
        return plain;
    }
    let closure = addr as *mut crate::closure::ClosureHeader;
    let Some(info) = crate::closure::closure_info(closure) else {
        return plain;
    };
    if crate::object::is_reflect_apply_code(info.code) {
        return (
            args.first().copied().unwrap_or(callee),
            Some(args.get(1).copied().unwrap_or(undefined)),
        );
    }
    if std::ptr::eq(info.code, crate::closure::BOUND_FUNCTION_FUNC_PTR) {
        // SAFETY: every bound layout starts with the target and the receiver.
        let slots = unsafe { crate::closure::closure_capture_slots_mut(closure) };
        let (target, receiver) = unsafe { (*slots, *slots.add(1)) };
        return (f64::from_bits(target), Some(f64::from_bits(receiver)));
    }
    match crate::object::function_prototype_intrinsic_of(info.code) {
        Some("call" | "apply") => (this, Some(args.first().copied().unwrap_or(undefined))),
        _ => plain,
    }
}

/// Method call `base.name(args…)` — the generic dispatch tower compiled code
/// uses (builtin prototype methods, host/interpreted closures stored as
/// fields with `this` bound to `base`, `call`/`apply`/`bind`, Map/Set/RegExp
/// methods, …).
pub(crate) fn call_method(base: f64, name: &str, args: &[f64]) -> f64 {
    unsafe {
        crate::object::js_native_call_method(
            base,
            name.as_ptr() as *const i8,
            name.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

/// Computed method call `base[key](args…)`.
pub(crate) fn call_method_value(base: f64, key: f64, args: &[f64]) -> f64 {
    unsafe { crate::object::js_native_call_method_value(base, key, args.as_ptr(), args.len()) }
}

/// `new callee(args…)` on a host value (find-my-way's `new NullObject()`
/// where `NullObject` arrives as a Function-constructor parameter).
pub(crate) fn construct(callee: f64, args: &[f64]) -> f64 {
    unsafe { crate::object::js_new_function_construct(callee, args.as_ptr(), args.len()) }
}

/// `super(args…)`: construct `parent` for `new_target`.
pub(crate) fn construct_for(parent: f64, args: &[f64], new_target: f64) -> f64 {
    unsafe {
        crate::object::js_new_function_construct_with_new_target(
            parent,
            args.as_ptr(),
            args.len(),
            new_target,
        )
    }
}

// ── globals ────────────────────────────────────────────────────────────────

/// Whether the selected global (including its prototype chain) binds `name`.
pub(crate) fn global_has_property(global: f64, name: &str) -> bool {
    let global = if crate::proxy_hooks::proxy_is_proxy(global) != 0 {
        crate::proxy_hooks::proxy_target(global)
    } else {
        global
    };
    let global_idx = root_push(global);
    let key = crate::value::js_nanbox_string(super::env::key_string(name) as i64);
    let present = crate::object::js_object_has_property(root_get(global_idx), key);
    roots_truncate(global_idx);
    truthy(present)
}

/// Look `name` up on the selected global receiver, then on the selected realm's
/// intrinsic-global backing. VM contexts pass distinct values; ordinary
/// dynamic Function calls pass the process global for both.
pub(crate) fn global_lookup(global_this: f64, intrinsics: f64, name: &str) -> f64 {
    let lookup_target = if crate::proxy_hooks::proxy_is_proxy(global_this) != 0 {
        crate::proxy_hooks::proxy_target(global_this)
    } else {
        global_this
    };
    if global_has_property(lookup_target, name) {
        return get_member(lookup_target, name);
    }
    let builtin = crate::object::is_global_this_builtin_constructor_name(name)
        || crate::object::GLOBAL_THIS_BUILTIN_NAMESPACES.contains(&name)
        || crate::object::GLOBAL_THIS_BUILTIN_FUNCTIONS.contains(&name);
    if builtin {
        get_member(intrinsics, name)
    } else {
        undefined()
    }
}

/// The selected realm's `<Constructor>.prototype` value.
pub(crate) fn intrinsic_prototype(intrinsics: f64, name: &str) -> f64 {
    let intrinsics_idx = root_push(intrinsics);
    let constructor = get_member(root_get(intrinsics_idx), name);
    let constructor_idx = root_push(constructor);
    let prototype = get_member(root_get(constructor_idx), "prototype");
    roots_truncate(intrinsics_idx);
    prototype
}

/// Is `intrinsics` the realm of this thread's compiled code? A value made there
/// already has the prototype of its realm, whatever the program assigned to the
/// name of the constructor.
pub(crate) fn is_base_realm(intrinsics: f64) -> bool {
    #[cfg(feature = "native-host-objects")]
    if crate::object::host_global::current().is_some() {
        return false;
    }
    intrinsics.to_bits() == crate::object::js_get_global_this().to_bits()
}

/// Does `name` still give the constructor the realm was born with, or nothing?
pub(crate) fn names_builtin(intrinsics: f64, name: &str) -> bool {
    if !is_base_realm(intrinsics) {
        return true;
    }
    let value = get_member(intrinsics, name);
    is_undefined(value)
        || value.to_bits() == crate::object::builtin_constructor_value(name).to_bits()
}

/// Link a freshly-created value to the actual prototype of its creation realm.
/// The value is returned through a handle because creating object metadata may
/// collect and move it.
///
/// **Recording the BASE realm's own default is skipped, and that is the point.**
/// `object_set_static_prototype` is the loud variant: besides storing the
/// prototype it bumps the prop-plan epoch, retires every outstanding
/// element-shape proof, and — for a real array target — latches the
/// process-wide `ARRAY_TARGET_PROTO_RECORDED` sticky flag that stands down
/// `plain_array_index_guard` for the remaining life of the process
/// (`object/prototype_chain.rs`). Most interpreted code is NOT a `node:vm`
/// realm at all: a plain `new Function(…)` / `eval(…)` body runs with
/// `intrinsics == globalThis`, so every `[…]` and `{…}` literal in it was
/// asking to record the prototype the value already resolves to. That is a
/// no-op on the observable chain and a permanent global de-optimisation
/// otherwise — one array literal anywhere in generated source was enough to
/// disarm the array-index fast path for the whole program.
///
/// So the record is made only when the creation realm's prototype actually
/// DIFFERS from the base-realm default (a real `vm` context with its own
/// populated realm), or when the value already carries a recorded prototype
/// and this call is genuinely resetting it. `js_object_get_prototype_of`
/// resolves an un-recorded object/array through exactly
/// `builtin_prototype_value`, so "equal to the base-realm default" and
/// "already the value's prototype" are the same statement here.
pub(crate) fn attach_intrinsic_prototype(value: f64, intrinsics: f64, name: &str) -> f64 {
    if is_base_realm(intrinsics) {
        return value;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    let prototype = intrinsic_prototype(intrinsics, name);
    let prototype_handle = scope.root_nanbox_f64(prototype);
    let prototype = prototype_handle.get_nanbox_f64();
    if !crate::value::JSValue::from_bits(prototype.to_bits()).is_pointer() {
        return value_handle.get_nanbox_f64();
    }
    let value = value_handle.get_nanbox_f64();
    let raw = crate::value::js_nanbox_get_pointer(value) as usize;
    if raw == 0 {
        return value_handle.get_nanbox_f64();
    }
    if prototype.to_bits() == crate::object::builtin_prototype_value(name).to_bits()
        && crate::object::prototype_chain::object_static_prototype(raw).is_none()
    {
        return value_handle.get_nanbox_f64();
    }
    crate::object::prototype_chain::object_set_static_prototype(raw, prototype.to_bits());
    value_handle.get_nanbox_f64()
}

// ── operators ──────────────────────────────────────────────────────────────

pub(crate) fn loose_equals(a: f64, b: f64) -> bool {
    crate::value::js_jsvalue_loose_equals(a, b) != 0
}

pub(crate) fn strict_equals(a: f64, b: f64) -> bool {
    crate::value::js_jsvalue_equals(a, b) != 0
}

/// Relational compare. `js_jsvalue_compare` returns -1/0/1, or 2 for
/// incomparable operands (undefined/null/NaN-ish) which makes every
/// relational operator false — matching the compiled lowering.
pub(crate) fn compare(a: f64, b: f64) -> i32 {
    // A NaN NUMBER operand must defeat `<=` / `>=` (compare returns 0 for
    // NaN vs NaN, which would make `NaN <= NaN` true).
    let a_jv = crate::value::JSValue::from_bits(a.to_bits());
    let b_jv = crate::value::JSValue::from_bits(b.to_bits());
    if (a_jv.is_number() && a.is_nan()) || (b_jv.is_number() && b.is_nan()) {
        return 2;
    }
    crate::value::js_jsvalue_compare(a, b)
}

pub(crate) fn typeof_value(v: f64) -> f64 {
    let ptr = crate::builtins::js_value_typeof(v);
    crate::value::js_nanbox_string(ptr as i64)
}

pub(crate) fn instanceof(value: f64, ctor: f64) -> bool {
    truthy(crate::object::js_instanceof_dynamic(value, ctor))
}

pub(crate) fn in_operator(key: f64, obj: f64) -> bool {
    truthy(crate::object::js_in_operator(obj, key))
}

/// JS ToNumber for unary `+` / `-` / numeric coercions the dynamic-arith
/// helpers don't already cover.
pub(crate) fn to_number(v: f64) -> f64 {
    let jv = crate::value::JSValue::from_bits(v.to_bits());
    if jv.is_number() {
        return v;
    }
    // `x * 1` runs the runtime's own ToNumber coercion for strings/bools/
    // null/undefined/objects without duplicating it here.
    unsafe { crate::value::js_dynamic_mul(v, 1.0_f64) }
}

pub(crate) fn make_number(n: f64) -> f64 {
    f64::from_bits(crate::value::JSValue::number(n).bits())
}

/// ToInt32 for bitwise ops.
pub(crate) fn to_int32(v: f64) -> i32 {
    let n = to_number(v);
    if !n.is_finite() {
        return 0;
    }
    n as i64 as i32
}

pub(crate) fn make_regex(pattern: &str, flags: &str) -> f64 {
    #[cfg(feature = "regex-engine")]
    {
        let pat = crate::string::js_string_from_bytes(pattern.as_ptr(), pattern.len() as u32);
        let pat_idx = root_push(crate::value::js_nanbox_string(pat as i64));
        let flg = crate::string::js_string_from_bytes(flags.as_ptr(), flags.len() as u32);
        let pat_value = root_get(pat_idx);
        let pat =
            crate::value::js_nanbox_get_pointer(pat_value) as *const crate::string::StringHeader;
        let re = crate::regex::js_regexp_new(pat, flg);
        roots_truncate(pat_idx);
        crate::value::js_nanbox_pointer(re as i64)
    }
    #[cfg(not(feature = "regex-engine"))]
    {
        let _ = (pattern, flags);
        throw_unsupported("regex literal (runtime built without the regex-engine feature)")
    }
}

/// `Array.isArray`-grade check used for spread/for-of fast paths.
pub(crate) fn is_array_value(v: f64) -> bool {
    let jv = crate::value::JSValue::from_bits(v.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let addr = crate::value::js_nanbox_get_pointer(v) as usize;
    if crate::value::addr_class::is_handle_band(addr) {
        return false;
    }
    match unsafe { crate::value::addr_class::try_read_gc_header(addr) } {
        Some(h) => {
            crate::gc_type_is_array!(h.obj_type) || h.obj_type == crate::gc::GC_TYPE_LAZY_ARRAY
        }
        None => false,
    }
}

// ── arrays ─────────────────────────────────────────────────────────────────

pub(crate) fn array_new() -> f64 {
    let arr = crate::array::js_array_alloc(4);
    crate::value::js_nanbox_pointer(arr as i64)
}

/// Append to a rooted array value (push may reallocate — the root slot is
/// updated with the returned header).
pub(crate) fn array_push_rooted(arr_idx: usize, value: f64) {
    let value_idx = root_push(value);
    let arr_ptr =
        crate::value::js_nanbox_get_pointer(root_get(arr_idx)) as *mut crate::array::ArrayHeader;
    let new_ptr = crate::array::js_array_push_f64(arr_ptr, root_get(value_idx));
    super::root_set(arr_idx, crate::value::js_nanbox_pointer(new_ptr as i64));
    roots_truncate(value_idx);
}

pub(crate) fn array_length(v: f64) -> u32 {
    let ptr = crate::value::js_nanbox_get_pointer(v) as *const crate::array::ArrayHeader;
    if ptr.is_null() {
        0
    } else {
        crate::array::js_array_length(ptr)
    }
}

pub(crate) fn array_get(v: f64, index: u32) -> f64 {
    let ptr = crate::value::js_nanbox_get_pointer(v) as *const crate::array::ArrayHeader;
    if ptr.is_null() {
        undefined()
    } else {
        crate::array::js_array_get_f64(ptr, index)
    }
}

// ── objects ────────────────────────────────────────────────────────────────

pub(crate) fn object_new() -> f64 {
    // Interpreted object literals and scope records are ordinary objects.
    // Publish that fact at birth, as compiled literals already do.
    let obj = crate::object::object_alloc_plain(0);
    crate::value::js_nanbox_pointer(obj as i64)
}

/// An object literal of the base realm born with all its properties, whose
/// names are distinct and neither array indices nor `__proto__`.
pub(crate) fn object_born(entries: &[(&str, f64)]) -> f64 {
    let birth = crate::gc::GcSuppressScope::new();
    // SAFETY: collection is suppressed, so the values stay valid until they
    // are stored, and the names are distinct.
    let obj = unsafe { crate::object::alloc::object_alloc_literal(entries) };
    let obj_idx = root_push(crate::value::js_nanbox_pointer(obj as i64));
    // Runs a collection the allocations above owed.
    drop(birth);
    let object = root_get(obj_idx);
    roots_truncate(obj_idx);
    object
}

/// Own enumerable keys of any object-ish value, as a runtime array value.
pub(crate) fn own_keys(v: f64) -> f64 {
    let ptr = crate::value::js_nanbox_get_pointer(v);
    let arr = unsafe { crate::value::js_dynamic_object_keys(ptr) };
    crate::value::js_nanbox_pointer(arr as i64)
}

/// `for (… in obj)` key list (proto-chain enumerable string keys, matching
/// the runtime's compiled for-in lowering).
pub(crate) fn for_in_keys(v: f64) -> f64 {
    let arr = crate::object::js_for_in_keys_value(v);
    crate::value::js_nanbox_pointer(arr as i64)
}
