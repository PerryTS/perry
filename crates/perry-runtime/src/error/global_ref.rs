//! Compile-time-unresolved global references: read / optional read / update /
//! assign-existing against `globalThis`, throwing the spec ReferenceError when
//! the global does not exist. Split out of `error.rs` to keep it under the
//! 2,000-line cap (#10750); pure relocation.

use super::*;

/// Keepalive anchor for the auto-optimize whole-program build (generated-code
///-only callee; see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GLOBAL_GET_OR_THROW_UNRESOLVED: extern "C-unwind" fn(f64) -> f64 =
    js_global_get_or_throw_unresolved;

/// Read a compile-time-unresolved identifier off `globalThis` (a global the
/// program created dynamically — `Function("this.y = 2")()` — exists only at
/// runtime), throwing the spec ReferenceError when no such global property
/// exists.
///
/// `C-unwind` is required because the missing-global path raises a Perry
/// exception through the system unwinder to generated code's landing pad. A
/// plain `extern "C"` boundary aborts before a surrounding JavaScript `catch`
/// can run when the debug runtime is linked.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_global_get_or_throw_unresolved(name_value: f64) -> f64 {
    // `js_get_global_this` lazily builds the realm on first use and can collect
    // while doing so. Generated code may pass a nursery string here from a
    // registered module-root slot, but this argument is only a copied NaN-box:
    // the collector rewrites the slot, not this Rust local. Root it before the
    // first allocation and reload it at every later GC-capable boundary.
    let scope = crate::gc::RuntimeHandleScope::new();
    let name_handle = scope.root_nanbox_f64(name_value);
    let g = crate::object::js_get_global_binding_object();
    let gj = crate::value::JSValue::from_bits(g.to_bits());
    if gj.is_pointer() {
        // #6943: `js_string_coerce` allocates for every non-heap-string name,
        // so it can trigger a GC that **evacuates**. The global object's header
        // was extracted into a raw Rust local *before* the coercion and
        // dereferenced by `js_object_get_field_by_name` after it. Root the
        // receiver and re-derive the header from the refreshed value.
        let g_handle = scope.root_nanbox_u64(g.to_bits());
        let key = crate::builtins::js_string_coerce(name_handle.get_nanbox_f64());
        let g = f64::from_bits(g_handle.get_nanbox_u64());
        let gptr = (g.to_bits() & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader;
        if !gptr.is_null() && !key.is_null() {
            let v = crate::object::js_object_get_field_by_name(gptr, key);
            if !v.is_undefined() {
                return f64::from_bits(v.bits());
            }
            // A global binding initialized to `undefined` (a sloppy global var
            // created by `f = undefined`, or B.3.3.3 CreateGlobalVarBinding from
            // eval'd function hoisting) is *resolvable* — reading it yields
            // `undefined`, not a ReferenceError. `js_object_get_field_by_name`
            // can't tell "absent" from "present, value undefined", so confirm
            // the property actually exists (as an OWN property — a global var
            // binding always is) before falling through to the throw.
            let has = crate::object::js_object_has_own(
                f64::from_bits(g_handle.get_nanbox_u64()),
                name_handle.get_nanbox_f64(),
            );
            if crate::value::js_is_truthy(has) != 0 {
                return f64::from_bits(crate::value::JSValue::undefined().bits());
            }
        }
    }
    throw_missing_global(name_handle.get_nanbox_f64())
}

fn throw_missing_global(name_value: f64) -> ! {
    let name = value_to_lossy_string(name_value);
    let msg = format!("{} is not defined", name);
    let msg_str = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::reference_error(msg_str))
}

const _: extern "C-unwind" fn(f64) -> f64 = js_global_get_or_throw_unresolved;

/// Keepalive anchor for the auto-optimize whole-program build (generated-code
///-only callee; see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GLOBAL_GET_OPTIONAL: extern "C" fn(f64) -> f64 = js_global_get_optional;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GLOBAL_UPDATE: extern "C" fn(f64, f64, f64) -> f64 = js_global_update;

/// `++x` / `x++` / `--x` / `x--` where `x` resolves to no lexical binding —
/// i.e. a (sloppy) global property reference. Read globalThis[name] (throwing
/// the spec ReferenceError when the property is absent — a genuinely
/// unresolvable reference, e.g. `++neverDeclared`), ToNumeric, step by 1 of
/// its own type, write the result back to globalThis, and return the
/// post-step value for a prefix op or the pre-step ToNumeric value for a
/// postfix op (#3575: `for (i = 0; i < n; i++)` with an undeclared `i`).
/// The boolean flags arrive NaN-boxed (codegen passes HIR `Bool` literals).
#[unsafe(no_mangle)]
pub extern "C" fn js_global_update(name_value: f64, is_increment: f64, is_prefix: f64) -> f64 {
    let is_increment = crate::value::js_is_truthy(is_increment);
    let is_prefix = crate::value::js_is_truthy(is_prefix) != 0;
    let scope = crate::gc::RuntimeHandleScope::new();
    let name_handle = scope.root_nanbox_f64(name_value);
    let g = crate::object::js_get_global_binding_object();
    let gj = crate::value::JSValue::from_bits(g.to_bits());
    // #6943: `js_string_coerce` allocates for every non-heap-string name, and
    // the read-modify-write below adds `js_object_get_field_by_name`,
    // `js_object_has_own`, `js_to_numeric` and `js_numeric_step` — every one of
    // them GC-capable. The global object (`g`, and the `gptr` header derived
    // from the pre-coercion `gj`) and the coerced key string were raw Rust
    // locals across all of it, and `gptr` is the receiver of the WRITE-BACK at
    // the end. Root both and re-derive the header at each use.
    let g_handle = scope.root_nanbox_u64(g.to_bits());
    let key = crate::builtins::js_string_coerce(name_handle.get_nanbox_f64());
    let key_handle = scope.root_string_ptr(key);
    let mut present = false;
    let old = if gj.is_pointer() && !key.is_null() {
        let g = f64::from_bits(g_handle.get_nanbox_u64());
        let gptr = (g.to_bits() & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader;
        if !gptr.is_null() {
            let v = crate::object::js_object_get_field_by_name(
                gptr,
                key_handle.get_raw_const_ptr::<crate::string::StringHeader>(),
            );
            if !v.is_undefined()
                || crate::object::js_object_has_own(
                    f64::from_bits(g_handle.get_nanbox_u64()),
                    name_handle.get_nanbox_f64(),
                )
                .to_bits()
                    == crate::value::TAG_TRUE
            {
                present = true;
            }
            f64::from_bits(v.bits())
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    };
    if !present {
        let name = value_to_lossy_string(name_handle.get_nanbox_f64());
        let msg = format!("{} is not defined", name);
        let msg_str = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::reference_error(msg_str));
    }
    let old_handle = scope.root_nanbox_f64(old);
    let numeric = unsafe { crate::value::js_to_numeric(old_handle.get_nanbox_f64()) };
    let numeric_handle = scope.root_nanbox_f64(numeric);
    let stepped =
        unsafe { crate::value::js_numeric_step(numeric_handle.get_nanbox_f64(), is_increment) };
    let stepped_handle = scope.root_nanbox_f64(stepped);
    let g = f64::from_bits(g_handle.get_nanbox_u64());
    let gptr = (g.to_bits() & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader;
    crate::object::js_object_set_field_by_name(
        gptr,
        key_handle.get_raw_const_ptr::<crate::string::StringHeader>(),
        stepped_handle.get_nanbox_f64(),
    );
    let numeric = numeric_handle.get_nanbox_f64();
    let stepped = stepped_handle.get_nanbox_f64();
    if is_prefix { stepped } else { numeric }
}

/// Keepalive anchor for the auto-optimize whole-program build (generated-code
///-only callee; see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GLOBAL_ASSIGN_EXISTING_OR_THROW: extern "C" fn(f64, f64) -> f64 =
    js_global_assign_existing_or_throw;

/// Strict-mode assignment to an identifier with no lexical binding
/// (#5989). Per spec (PutValue on an unresolvable-in-strict reference),
/// the name must first resolve against the global object: an EXISTING
/// global property is a normal property write — Next.js 16's
/// `cacheComponents` node-environment extensions do exactly this
/// (`Date = createDate(Date)` in strict CJS to install the dynamic-IO
/// clock interceptor, likewise `crypto`/`Math.random` wrappers) — and
/// only a genuinely absent binding throws the ReferenceError. The old
/// lowering threw unconditionally, so the extension install failed at
/// boot ("Failed to install `Date` class extension") and the dynamic
/// prerender-abort chain never armed. Presence probing + write-back
/// mirror `js_global_update` (the `++x`-on-global sibling). Sloppy mode
/// never reaches this helper — it lowers to a globalThis property set
/// that may CREATE the binding.
#[unsafe(no_mangle)]
pub extern "C" fn js_global_assign_existing_or_throw(name_value: f64, value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let name_handle = scope.root_nanbox_f64(name_value);
    let value_handle = scope.root_nanbox_f64(value);
    let g = crate::object::js_get_global_binding_object();
    let gj = crate::value::JSValue::from_bits(g.to_bits());
    // #6943: the textbook shape of this family — a receiver AND the value being
    // stored into it, both raw across a GC-capable `js_string_coerce`. The
    // presence probe (`js_object_get_field_by_name`, `js_object_has_own`) and
    // the not-defined path (`js_string_from_bytes`, `js_referenceerror_new`)
    // allocate on top of that, and `gptr` is the receiver of the final write.
    // Root the global, the coerced key and `value` for the whole helper.
    let g_handle = scope.root_nanbox_u64(g.to_bits());
    let key = crate::builtins::js_string_coerce(name_handle.get_nanbox_f64());
    let key_handle = scope.root_string_ptr(key);
    let mut present = false;
    if gj.is_pointer() && !key.is_null() {
        let g = f64::from_bits(g_handle.get_nanbox_u64());
        let gptr = (g.to_bits() & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader;
        if !gptr.is_null() {
            let v = crate::object::js_object_get_field_by_name(
                gptr,
                key_handle.get_raw_const_ptr::<crate::string::StringHeader>(),
            );
            if !v.is_undefined()
                || crate::object::js_object_has_own(
                    f64::from_bits(g_handle.get_nanbox_u64()),
                    name_handle.get_nanbox_f64(),
                )
                .to_bits()
                    == crate::value::TAG_TRUE
            {
                present = true;
            }
        }
    }
    if !present {
        let name = value_to_lossy_string(name_handle.get_nanbox_f64());
        let msg = format!("{} is not defined", name);
        let msg_str = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::reference_error(msg_str));
    }
    let g = f64::from_bits(g_handle.get_nanbox_u64());
    let gptr = (g.to_bits() & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader;
    crate::object::js_object_set_field_by_name(
        gptr,
        key_handle.get_raw_const_ptr::<crate::string::StringHeader>(),
        value_handle.get_nanbox_f64(),
    );
    // An assignment expression evaluates to its RHS.
    value_handle.get_nanbox_f64()
}

/// Non-throwing variant of [`js_global_get_or_throw_unresolved`] for
/// `typeof <unresolved ident>`: the spec's GetValue-skips-on-typeof rule means
/// a missing global yields `undefined` rather than a ReferenceError, but a
/// global created at RUNTIME (sloppy `foo = 1` lowers to a globalThis
/// property set — #3575) must still be observed.
#[unsafe(no_mangle)]
pub extern "C" fn js_global_get_optional(name_value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let name_handle = scope.root_nanbox_f64(name_value);
    let g = crate::object::js_get_global_binding_object();
    let gj = crate::value::JSValue::from_bits(g.to_bits());
    if gj.is_pointer() {
        // #6943: root the global across the GC-capable coercion and re-derive
        // its header afterwards — see `js_global_get_or_throw_unresolved`.
        let g_handle = scope.root_nanbox_u64(g.to_bits());
        let key = crate::builtins::js_string_coerce(name_handle.get_nanbox_f64());
        let g = f64::from_bits(g_handle.get_nanbox_u64());
        let gptr = (g.to_bits() & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader;
        if !gptr.is_null() && !key.is_null() {
            let v = crate::object::js_object_get_field_by_name(gptr, key);
            return f64::from_bits(v.bits());
        }
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Environment-record adapter for an ordinary read-site miss. Resolve
/// HasBinding before Get: an undefined-returning getter runs once, including
/// one that deletes its own global property while it runs.
fn global_binding_scope<'scope>(
    scope: &'scope crate::gc::RuntimeHandleScope,
    obj: f64,
    key: *const crate::StringHeader,
) -> (
    crate::gc::RuntimeHandle<'scope>,
    crate::gc::RuntimeHandle<'scope>,
) {
    let receiver = scope.root_nanbox_f64(obj);
    let name = scope.root_string_ptr(key);
    let present = name.with_const_ptr(|key: *const crate::StringHeader| {
        crate::object::js_object_has_property(
            receiver.get_nanbox_f64(),
            crate::value::js_nanbox_string(key as i64),
        )
    });
    if crate::value::js_is_truthy(present) == 0 {
        name.with_const_ptr(|key: *const crate::StringHeader| {
            throw_missing_global(crate::value::js_nanbox_string(key as i64));
        });
    }
    (receiver, name)
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_global_get_field_slow(
    obj_handle: i64,
    key: *const crate::StringHeader,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (receiver, name) =
        global_binding_scope(&scope, crate::value::js_nanbox_pointer(obj_handle), key);
    name.with_const_ptr(|key| {
        crate::object::field_get_set::js_object_get_field_slow(
            crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64()),
            key,
        )
    })
}

/// A compiled static read of a declared accessor global
/// (`perry_abi::realm_accessor_global`: `performance`, `navigator`, `crypto`,
/// `localStorage`, `sessionStorage`; LAZY3E): the value of the getter the
/// global's slot holds, called with the global as `this`, or `TAG_HOLE` (a
/// decline: the caller takes the ordinary read) when the global's current
/// shape does not hold an accessor under `key_bits`.
///
/// The receiver is the realm's core: phase A binds every accessor slot, so
/// the read never completes the realm, and only the accessor's own getter
/// runs (and births what it returns). `memo` is the site's (ShapeId, slot)
/// word, validated on every use: the global's layout stamp
/// (`object_shape_stamp`, which every key, attribute or overflow change of
/// the object changes) names the layout whose key at the slot is this
/// accessor, and the slot's CURRENT pair is loaded and its getter called, so
/// a redefinition is the next read's answer. No callable is remembered. A
/// user getter exists only after the program held the global as a value,
/// which completes the realm first, so no program code receives a core-only
/// global as `this`. Nothing is held across the getter call.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_global_accessor_get(
    pos: u32,
    key_bits: u64,
    memo: *const std::sync::atomic::AtomicU64,
) -> f64 {
    let declined = f64::from_bits(crate::value::TAG_HOLE);
    #[cfg(feature = "native-host-objects")]
    if crate::object::host_global::current().is_some() {
        return declined;
    }
    match accessor_global_slot(pos, key_bits, memo) {
        AccessorGlobal::Untouched(value) => value,
        AccessorGlobal::Pair(obj, pair) => unsafe {
            match crate::object::accessor_pair::pair_of_value(pair) {
                Some(acc) => crate::object::field_get_set::call_getter(
                    crate::value::js_nanbox_pointer(obj as i64),
                    acc,
                )
                .unwrap_or(declined),
                None => declined,
            }
        },
        AccessorGlobal::Declined => declined,
    }
}

/// Where [`js_global_accessor_get`] finds a declared accessor global.
enum AccessorGlobal {
    /// The realm global is not materialized and the key is one whose value
    /// the runtime answers untouched ([`untouched_accessor_global_value`]).
    Untouched(f64),
    /// The global object and the pair word its slot holds now.
    Pair(*const crate::object::ObjectHeader, u64),
    /// No accessor under the key (the ordinary read answers).
    Declined,
}

/// The accessor slot of the declared accessor global `key_bits` (at its
/// declared position `pos`), validated through the site's memo word.
fn accessor_global_slot(
    pos: u32,
    key_bits: u64,
    memo: *const std::sync::atomic::AtomicU64,
) -> AccessorGlobal {
    // The realm global as the agent names it once phase A (or the one-pass
    // population) has bound it; the core entry on this thread's first touch.
    let mut obj = crate::agent_ptrs::read(crate::agent_ptrs::AGENT_PTR_GLOBAL_CORE);
    if obj.is_null() {
        obj = crate::agent_ptrs::read(crate::agent_ptrs::AGENT_PTR_GLOBAL_WHOLE);
    }
    let obj = if obj.is_null() {
        if !crate::object::global_this_is_materialized()
            && let Some(value) = untouched_accessor_global_value(key_bits)
        {
            return AccessorGlobal::Untouched(value);
        }
        let global = crate::object::global_this::js_get_global_core();
        crate::value::js_nanbox_get_pointer(global) as *const crate::object::ObjectHeader
    } else {
        obj as *const crate::object::ObjectHeader
    };
    if obj.is_null() || memo.is_null() {
        return AccessorGlobal::Declined;
    }
    unsafe {
        let stamp = crate::object::shapes::object_shape_stamp(obj).0 as u64;
        let word = (*memo).load(std::sync::atomic::Ordering::Relaxed);
        let pair = if stamp != 0 && word >> 32 == stamp {
            // The layout proves the key at this inline slot is the accessor.
            let slot = (word & 0xFFFF_FFFF) as usize - 1;
            let fields = (obj as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>())
                as *const u64;
            *fields.add(slot)
        } else {
            match global_own_accessor_slot(obj, pos, key_bits) {
                Some((slot, live, pair)) => {
                    if stamp != 0 && slot < live && crate::object::overflow::table(obj).is_null() {
                        (*memo).store(
                            stamp << 32 | (slot as u64 + 1),
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    }
                    pair
                }
                None => return AccessorGlobal::Declined,
            }
        };
        AccessorGlobal::Pair(obj, pair)
    }
}

/// R-PERF-NOW-UNBORN: a compiled `performance.now()` whose `performance` is
/// the unshadowed declared accessor global (the site [`js_global_accessor_get`]
/// reads; owner 12-11 accessor-global read rule). The value of
/// `performance.now()` without reading `performance` or its `now` when both
/// reads are proven from structure, else `TAG_HOLE` (a decline: the caller
/// takes the ordinary read and call).
///
/// - `performance`: the global's slot still holds the declared pair, whose
///   getter is the realm's `get performance` that no `set performance` has
///   redirected (or the global is untouched): `[[Get]]` answers the
///   performance object.
/// - `now`: that object's `[[Get]](now)` is the builtin
///   (`perf_hooks::performance_now_is_builtin`: unborn and nothing wrote its
///   prototype, or born and its chain's shapes answer the builtin).
///
/// The builtin `now` on the performance object is `performance_now_ms`; the
/// call births nothing, allocates nothing and runs no code.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_performance_now_site(
    pos: u32,
    key_bits: u64,
    memo: *const std::sync::atomic::AtomicU64,
) -> f64 {
    let declined = f64::from_bits(crate::value::TAG_HOLE);
    #[cfg(feature = "native-host-objects")]
    if crate::object::host_global::current().is_some() {
        return declined;
    }
    let declared = match accessor_global_slot_untouched_free(pos, key_bits, memo) {
        AccessorGlobal::Untouched(_) => true,
        AccessorGlobal::Pair(_, pair) => unsafe {
            crate::object::global_this::performance_getter_is_declared(pair)
        },
        AccessorGlobal::Declined => false,
    };
    if !declared || !crate::perf_hook_slots::performance_now_is_builtin() {
        return declined;
    }
    crate::date::js_performance_now()
}

/// [`accessor_global_slot`] that answers an unmaterialized global's untouched
/// key without its value (a read of `performance` there would birth it).
fn accessor_global_slot_untouched_free(
    pos: u32,
    key_bits: u64,
    memo: *const std::sync::atomic::AtomicU64,
) -> AccessorGlobal {
    let core = crate::agent_ptrs::read(crate::agent_ptrs::AGENT_PTR_GLOBAL_CORE);
    let whole = crate::agent_ptrs::read(crate::agent_ptrs::AGENT_PTR_GLOBAL_WHOLE);
    if core.is_null()
        && whole.is_null()
        && !crate::object::global_this_is_materialized()
        && untouched_accessor_global_key(key_bits)
    {
        return AccessorGlobal::Untouched(f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    accessor_global_slot(pos, key_bits, memo)
}

/// A compiled static read of the declared core data global at position
/// `pos` (`perry_abi::realm_core_global`) whose binding slot missed: before
/// this thread's realm global exists, the binding's value without building
/// it, or `TAG_HOLE` (a decline: the caller takes the ordinary read through
/// the core entry, which builds realm phase A).
///
/// The value is what phase A would bind at that position, from the declared
/// realm table: a family with its own birth point answers its constructor,
/// bound as phase A binds it (`bind_without_realm_global`; the rest of the
/// family is born at its first prototype ask), and a namespace the realm
/// builds itself answers that object (`namespace_without_realm_global`).
/// Every other name declines. Before the global exists no program code has
/// held it, so no define, delete or [[Set]] has touched the binding; when
/// the global is built, its population adopts the same constructor or
/// namespace, so a later `globalThis.X` is the identical object. Once the
/// global exists the read declines at once: its slot is the binding.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_global_unbuilt_get(pos: u32) -> f64 {
    let declined = f64::from_bits(crate::value::TAG_HOLE);
    #[cfg(feature = "native-host-objects")]
    if crate::object::host_global::current().is_some() {
        return declined;
    }
    if crate::object::global_this_is_materialized() {
        return declined;
    }
    let Some(name) = perry_abi::REALM_GLOBAL_KEYS.get(pos as usize).copied() else {
        return declined;
    };
    let addr = match crate::object::BuiltinConstructorIdentity::for_name(name) {
        Some(identity) => crate::object::bind_without_realm_global(identity),
        None => crate::object::namespace_without_realm_global(name),
    };
    if addr == 0 {
        return declined;
    }
    crate::value::js_nanbox_pointer(addr as i64)
}

/// The value a read of the accessor global `key_bits` answers while this
/// thread's realm global does not exist yet, without birthing it: what the
/// global's getter returns on its first call, or `None` (the caller births
/// the core and calls the getter) for a getter whose answer lives in its own
/// closure state (`navigator` keeps the object it built in a capture).
///
/// Before the global exists no program code has held it, so no define,
/// delete or [[Set]] has touched the key: the slot would hold the declared
/// pair in its initial state. The getters named here answer a per-thread
/// object their getter thunk births the same way (`get performance` with
/// its setter not yet run: the realm's one `performance` object;
/// `get crypto`: the `crypto.webcrypto` namespace; `get localStorage` and
/// `get sessionStorage`: the thread's storage object), so the later read
/// through the born global's pair answers the same object.
/// Is `key_bits` a key [`untouched_accessor_global_value`] answers?
fn untouched_accessor_global_key(key_bits: u64) -> bool {
    let mut key_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // SAFETY: the key word is a compiled property-key constant.
    let key = unsafe {
        crate::string::js_string_key_bytes(crate::JSValue::from_bits(key_bits), &mut key_buf)
    };
    matches!(
        key,
        Some(b"performance" | b"crypto" | b"localStorage" | b"sessionStorage")
    )
}

fn untouched_accessor_global_value(key_bits: u64) -> Option<f64> {
    let mut key_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // SAFETY: the key word is a compiled property-key constant.
    let key = unsafe {
        crate::string::js_string_key_bytes(crate::JSValue::from_bits(key_bits), &mut key_buf)
    }?;
    match key {
        b"performance" => Some(crate::perf_hook_slots::performance_namespace()),
        b"crypto" => Some(crate::object::native_module::webcrypto_namespace()),
        b"localStorage" => Some(crate::web_storage::local_storage_global_value()),
        b"sessionStorage" => Some(crate::web_storage::session_storage_global_value()),
        _ => None,
    }
}

/// The global `obj`'s accessor under the key `key_bits` from its current
/// shape, found at its declared position `pos` (or by name when the key list
/// moved it): its storage slot, the layout's live inline bound and the pair
/// word the slot holds. `None` when that key is absent or data, or the keys
/// live in the object's ordered table (the ordinary read serves those).
///
/// # Safety
/// `obj` is the live realm global.
unsafe fn global_own_accessor_slot(
    obj: *const crate::object::ObjectHeader,
    pos: u32,
    key_bits: u64,
) -> Option<(u32, u32, u64)> {
    if !crate::object::overflow::table(obj).is_null() {
        return None;
    }
    let record = crate::object::shapes::object_shape_record(obj)?;
    let keys = crate::object::object_keys_from_shape_record(obj, record);
    if keys.is_null() {
        return None;
    }
    let count = keys.count();
    let mut key_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let key =
        crate::string::js_string_key_bytes(crate::JSValue::from_bits(key_bits), &mut key_buf)?;
    // The declared position first: the key word itself, else its text.
    let at_pos = pos < count && {
        let (slots, len) = crate::object::keys_array_dense_slots(keys.arr());
        !slots.is_null() && (pos as usize) < len && {
            let word = (*slots.add(pos as usize)).to_bits();
            let mut word_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            word == key_bits
                || crate::string::js_string_key_bytes(
                    crate::JSValue::from_bits(word),
                    &mut word_buf,
                ) == Some(key)
        }
    };
    let pos = if at_pos {
        pos
    } else {
        crate::object::keys_find_slot_by_bytes(keys, count, key)?
    };
    if !crate::object::key_attrs::key_is_accessor_at(keys.arr(), pos) {
        return None;
    }
    let slot = crate::object::key_attrs::key_storage_slot(keys.arr(), pos);
    let live = record.live_inline_slot_count();
    let value = crate::object::field_get_set::object_field_at_with_live(obj, slot, live);
    Some((slot, live, value.bits()))
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GLOBAL_UNBUILT_GET: extern "C-unwind" fn(u32) -> f64 = js_global_unbuilt_get;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GLOBAL_ACCESSOR_GET: extern "C-unwind" fn(
    u32,
    u64,
    *const std::sync::atomic::AtomicU64,
) -> f64 = js_global_accessor_get;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_GLOBAL_GET_FIELD_SLOW: extern "C-unwind" fn(i64, *const crate::StringHeader) -> f64 =
    js_global_get_field_slow;
