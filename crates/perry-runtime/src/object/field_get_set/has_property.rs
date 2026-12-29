//! has_property + wide-key index + native-module own-field probe.
//! Pure relocation out of field_get_set.rs (issue #1103 split).

use super::*;

pub(crate) mod shape_presence;

/// Presence of a Symbol-keyed STATIC member on a class ref, for `sym in Class`
/// Includes own descriptors on each actual constructor and the immutable
/// well-known-symbol dispatch inputs:
///   * `static [Symbol.hasInstance]` → the lifted per-class has-instance hook;
///   * `static [Symbol.iterator]` / `[Symbol.asyncIterator]` → the synthetic
///     `@@iterator` / `@@asyncIterator` static-method names the HIR renames them
///     to.
/// Presence-only — never invokes a getter or method (`in` is [[HasProperty]]).
/// `Symbol.toStringTag` is deliberately excluded: its getter lives on the
/// prototype (instance side), so `Symbol.toStringTag in Class` is false in Node.
unsafe fn class_ref_has_symbol_member(class_id: u32, sym_f64: f64) -> bool {
    let sym_key = crate::symbol::sym_key_from_f64(sym_f64);
    if sym_key == 0 {
        return false;
    }
    if crate::object::class_registry::class_has_symbol_member_in_chain(class_id, sym_key, true) {
        return true;
    }
    let wk_key = |name: &str| -> usize {
        let s = crate::symbol::well_known_symbol(name);
        if s.is_null() {
            0
        } else {
            crate::symbol::sym_key_from_f64(f64::from_bits(
                crate::value::JSValue::pointer(s as *const u8).bits(),
            ))
        }
    };
    let hi = wk_key("hasInstance");
    if hi != 0 && sym_key == hi && crate::object::lookup_has_instance_hook(class_id).is_some() {
        return true;
    }
    for (wk, name) in [
        ("iterator", "@@iterator"),
        ("asyncIterator", "@@asyncIterator"),
    ] {
        let k = wk_key(wk);
        if k != 0
            && sym_key == k
            && crate::object::class_registry::lookup_static_method_in_chain(class_id, name)
                .is_some()
        {
            return true;
        }
    }
    false
}

/// Is `name` a CanonicalNumericIndexString (ECMA-262 §7.1.21)? True for `"-0"`
/// and any string that round-trips through `ToString(ToNumber(s))` — `"0"`,
/// `"100"`, `"-1"`, `"1.5"`, `"NaN"`, `"Infinity"` — but NOT `"00"`, `"1e3"`,
/// `"0x1"`, `"+1"`, or whitespace-padded forms (`ToNumber` of those does not
/// stringify back to the original). The typed-array/Buffer `in` path uses this
/// to short-circuit a canonical numeric index to the IntegerIndexed
/// [[HasProperty]] result without ever consulting the prototype chain.
fn is_canonical_numeric_index_string(name: &str) -> bool {
    if name == "-0" {
        return true;
    }
    match name.parse::<f64>() {
        Ok(n) => crate::string::js_format_f64(n) == name,
        Err(_) => false,
    }
}

/// Render a value the way V8 does inside the `in`-operator TypeError message.
/// Only the primitive RHS shapes that reach `throw_in_operator_non_object` need
/// handling: `null`/`undefined` render literally, a Symbol as `Symbol(desc)`,
/// and every other primitive via its natural string coercion. We must special-
/// case Symbols because `js_jsvalue_to_string` on a Symbol itself throws.
pub(super) unsafe fn describe_in_operand(value: f64) -> String {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_undefined() {
        return "undefined".to_string();
    }
    if jv.is_null() {
        return "null".to_string();
    }
    if crate::symbol::js_is_symbol(value) != 0 {
        let desc = crate::symbol::js_symbol_description(value);
        let dv = JSValue::from_bits(desc.to_bits());
        if dv.is_undefined() {
            return "Symbol()".to_string();
        }
        return format!(
            "Symbol({})",
            string_header_to_rust(crate::value::js_jsvalue_to_string(desc))
        );
    }
    string_header_to_rust(crate::value::js_jsvalue_to_string(value))
}

/// Materialize a `*mut StringHeader` into an owned Rust `String` (empty on
/// null). Mirrors the inline conversion in `descriptor_helpers.rs`.
unsafe fn string_header_to_rust(s: *mut crate::string::StringHeader) -> String {
    if s.is_null() {
        return String::new();
    }
    let len = (*s).byte_len as usize;
    let data = (s as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    std::str::from_utf8(bytes).unwrap_or("").to_string()
}

/// Throw `TypeError: Cannot use 'in' operator to search for '<key>' in <rhs>`,
/// the ECMA-262 13.10.1 step-5 rejection when the right operand of `in` is not
/// an Object. Matches V8's wording; test262 negative cases only assert the
/// error type, but the message keeps parity with Node.
#[cold]
fn throw_in_operator_non_object(obj: f64, key: f64) -> ! {
    let (key_str, rhs_str) = unsafe { (describe_in_operand(key), describe_in_operand(obj)) };
    let msg = format!("Cannot use 'in' operator to search for '{key_str}' in {rhs_str}");
    let msg_val = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_val))
}

/// Does the right operand of `in` count as an Object (ECMA-262 13.10.1 step 5)?
/// Mirrors every object-like representation `js_object_has_property` already
/// understands, so the throwing guard in `js_in_operator` never rejects a value
/// that the lookup below would have handled:
///
///   * heap `POINTER_TAG` values — plain objects, arrays, functions/closures,
///     proxies, and every handle-band registry id (Headers/Request/streams/…) —
///     **except** Symbols, which are pointer-tagged but are primitives;
///   * INT32-tagged *registered* class refs (a class used as a value is its
///     constructor object — `"prototype" in SomeClass`).
///
/// Everything else (number, boolean, string, BigInt, null, undefined, Symbol,
/// and any unregistered INT32) is a primitive and makes `in` throw.
pub(super) fn in_rhs_is_object(obj: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(obj)
        || crate::object::class_ref_id(obj).is_some()
}

/// Presence-only counterpart of the inherited static DATA-field read in
/// `js_object_get_field_by_name`'s ClassRef arm.
///
/// A dynamically-computed string key takes the generic `in` path, so it cannot
/// benefit from codegen's declared-class static lookup.  Class declarations
/// inherit static data in two runtime representations:
///
/// * ordinary declared parents store fields in `CLASS_DYNAMIC_PROPS` along the
///   registered parent-class-id chain;
/// * a class-expression parent (`class D extends make() {}`) is a real heap
///   class object pinned in `CLASS_PROTOTYPE_OBJECTS`, with per-evaluation
///   statics in its own keys array.
///
/// `in` must test presence without reading a value: an explicitly-undefined
/// field is still present, and an accessor must not run.  `ordinary_has_property`
/// provides exactly that operation for a pinned class object.
unsafe fn class_ref_has_inherited_static_data(
    class_id: u32,
    key: *const crate::StringHeader,
    name: &str,
) -> bool {
    let mut child = class_id;
    let mut depth = 0usize;
    while depth < 32 {
        // The constructor's own `[[Prototype]]` (`Object.setPrototypeOf(Ctor,
        // obj)`) provides statics for presence purposes exactly like a pinned
        // class-expression parent does.
        let static_proto = super::super::class_registry::class_static_prototype(child);
        if !static_proto.is_null()
            && ordinary_has_property(static_proto as *const ObjectHeader, key)
        {
            return true;
        }
        let proto = super::super::class_registry::class_prototype_object(child);
        if !proto.is_null() {
            // The pinned parent is the actual class OBJECT this class extends
            // (one evaluation of a class-expression parent). Its own chain is
            // the whole answer: the parent class ID below names the
            // declaration, whose dynamic statics are those of every class
            // object it produced, not of this parent.
            return ordinary_has_property(proto as *const ObjectHeader, key);
        }

        let parent = match super::super::class_registry::get_parent_class_id(child) {
            Some(parent) if parent != 0 && parent != child => parent,
            _ => break,
        };
        if !super::super::class_registry::class_static_key_deleted(parent, name)
            && super::super::class_registry::class_has_own_dynamic_prop(parent, name)
        {
            return true;
        }
        child = parent;
        depth += 1;
    }
    false
}

/// The `in` operator: `key in obj`. ECMA-262 13.10.1 (RelationalExpression `in`)
/// step 5 requires the right operand to be an Object, throwing a `TypeError`
/// otherwise. This is the dedicated codegen entry point for the source-level
/// `in` operator; it performs that spec check and then delegates the actual
/// property lookup to `js_object_has_property`.
///
/// The guard lives here rather than in `js_object_has_property` because that
/// helper is also called internally (Reflect.has, proxy traps, `with`
/// environments, rest-destructuring exclusion, descriptor validation) with
/// receivers that are always objects — routing those through the throwing check
/// would be pointless and risks over-throwing on an internal edge. Only the
/// user-visible `in` operator can legitimately be handed a primitive RHS.
///
/// test262: `language/expressions/in/*` primitive-RHS cases (`"x" in 5`,
/// `... in null`, `... in Symbol()`, `... in ""`, `... in true`, `... in 1n`
/// ⇒ TypeError).
#[unsafe(no_mangle)]
pub extern "C" fn js_in_operator(obj: f64, key: f64) -> f64 {
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if let Some(present) = crate::web_ffi::members::has(obj, key) {
        return present;
    }
    // The probe's own-slot answer is a leaf (no frame); everything else is
    // one tail call.
    use crate::object::layout_probe::InLeaf;
    match unsafe { crate::object::layout_probe::in_keyed_leaf(obj.to_bits(), key.to_bits()) } {
        InLeaf::Present => f64::from_bits(JSValue::bool(true).bits()),
        InLeaf::NoRecord(k, h) => in_no_record(obj, key, k, h),
        InLeaf::Miss(k, h) => in_operator_miss(obj, key, k, h),
    }
}

/// [`js_in_operator`] on a receiver with no ordinary record. A function
/// object on its own family word: a key its family record lists is present;
/// a key it proves absent continues on the chain from the record's
/// [[Prototype]] (`layout_probe::family_in_chain`: an own-absent key is not
/// absent on the chain); a record that cannot say, or a chain the walk
/// cannot answer, goes on to [`in_operator_miss`]. A function object off
/// its family word (a store, a built-in, a class): its store's walk
/// ([`in_store`]). Any other receiver: the presence walk answers nothing at
/// its first hop, so [`in_operator_unanswered`].
#[inline(never)]
extern "C" fn in_no_record(obj: f64, key: f64, k: u64, h: u64) -> f64 {
    use crate::object::layout_probe::{NoRecord, Presence};
    match unsafe { crate::object::layout_probe::in_no_record_presence(obj.to_bits(), k, h) } {
        NoRecord::Family(Presence::Present) => f64::from_bits(JSValue::bool(true).bits()),
        NoRecord::Family(Presence::Absent) => in_family_chain(obj, key, k, h),
        NoRecord::Family(Presence::Unknown) => in_operator_miss(obj, key, k, h),
        NoRecord::Store => in_store(obj, key, k, h),
        NoRecord::Other => in_operator_unanswered(obj, key),
    }
}

/// [`in_no_record`] for a function object off its family word: its store's
/// walk on the chain, else [`in_operator_unanswered`].
#[cold]
#[inline(never)]
extern "C" fn in_store(obj: f64, key: f64, k: u64, h: u64) -> f64 {
    match unsafe { crate::object::layout_probe::in_store_has(obj.to_bits(), k, h) } {
        1 => f64::from_bits(JSValue::bool(true).bits()),
        0 => f64::from_bits(JSValue::bool(false).bits()),
        _ => in_operator_unanswered(obj, key),
    }
}

/// [`in_family`] past the own absence: the chain walk's answer, else
/// [`in_operator_miss`].
#[cold]
#[inline(never)]
extern "C" fn in_family_chain(obj: f64, key: f64, k: u64, h: u64) -> f64 {
    match unsafe { crate::object::layout_probe::family_in_chain(obj.to_bits(), k, h) } {
        1 => f64::from_bits(JSValue::bool(true).bits()),
        0 => f64::from_bits(JSValue::bool(false).bits()),
        _ => in_operator_miss(obj, key, k, h),
    }
}

/// [`js_in_operator`] past the own-slot answer: the probe's presence walk
/// with the key the leaf resolved (`layout_probe::in_keyed_miss`, the answers
/// of `probe_has`; it declines a deferred namespace at every hop), then the
/// namespace arm and the complete operation for what it cannot answer.
#[inline(never)]
extern "C" fn in_operator_miss(obj: f64, key: f64, k: u64, h: u64) -> f64 {
    match unsafe { crate::object::layout_probe::in_keyed_miss(obj.to_bits(), key.to_bits(), k, h) }
    {
        1 => return f64::from_bits(JSValue::bool(true).bits()),
        0 => return f64::from_bits(JSValue::bool(false).bits()),
        _ => {}
    }
    in_operator_unanswered(obj, key)
}

/// What the probe's presence walk cannot answer: the namespace arm, then
/// the complete operation.
#[cold]
#[inline(never)]
fn in_operator_unanswered(obj: f64, key: f64) -> f64 {
    if let Some(result) =
        super::super::deferred_namespace::with_key_target(obj, key, object_has_property_generic)
    {
        return result;
    }
    in_operator_generic(obj, key)
}

pub(crate) fn in_operator_generic(obj: f64, key: f64) -> f64 {
    if !in_rhs_is_object(obj) {
        throw_in_operator_non_object(obj, key);
    }
    object_has_property_generic(obj, key)
}

/// Check if a property exists in an object by its string key name
/// Returns NaN-boxed true if the property exists, NaN-boxed false otherwise
/// This implements the JavaScript 'in' operator: "key" in obj
#[unsafe(no_mangle)]
pub extern "C" fn js_object_has_property(obj: f64, key: f64) -> f64 {
    if let Some(result) =
        super::super::deferred_namespace::with_key_target(obj, key, object_has_property_generic)
    {
        return result;
    }
    match unsafe { crate::object::layout_probe::probe_has(obj.to_bits(), key.to_bits(), false) } {
        1 => return f64::from_bits(JSValue::bool(true).bits()),
        0 => return f64::from_bits(JSValue::bool(false).bits()),
        _ => {}
    }
    object_has_property_generic(obj, key)
}

/// Whether a native handle has its own property `key`, whatever its value.
fn own_expando_named(handle: i64, key: f64) -> bool {
    crate::builtins::jsvalue_string_content(key)
        .is_some_and(|name| super::super::handle_expando::handle_expando_has(handle, &name))
}

/// [[HasProperty]] of a Symbol `key` from `prototype` on, without reading a
/// value: a proxy answers with its `has` trap, a handle or class ref with its
/// own lookup. `None` when the chain ends without the key.
fn symbol_in_prototype_chain(prototype: f64, key: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    let mut prototype = scope.root_nanbox_f64(prototype);
    loop {
        let value = prototype.get_nanbox_f64();
        if JSValue::from_bits(value.to_bits()).is_handle()
            || crate::object::class_ref_id(value).is_some()
        {
            return Some(js_object_has_property(value, key.get_nanbox_f64()));
        }
        if !JSValue::from_bits(value.to_bits()).is_pointer() {
            return None;
        }
        if crate::proxy_hooks::proxy_is_proxy(value) != 0 {
            let r = crate::proxy_hooks::proxy_has(value, key.get_nanbox_f64());
            return Some(f64::from_bits(
                JSValue::bool(crate::value::js_is_truthy(r) != 0).bits(),
            ));
        }
        if unsafe { crate::symbol::has_own_symbol_property(value, key.get_nanbox_f64()) } {
            return Some(f64::from_bits(JSValue::bool(true).bits()));
        }
        prototype = scope.root_nanbox_f64(super::super::object_ops::get_prototype_of_resolved(
            prototype.get_nanbox_f64(),
        ));
    }
}

/// Whether the prototype of a registry handle has a `constructor`.
fn handle_inherits_constructor(handle: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = super::super::object_ops::get_prototype_of_resolved(handle);
    let proto = scope.root_nanbox_f64(proto);
    let key = crate::string::canonical_key(b"constructor");
    // SAFETY: the rooted prototype is a value and the key a live string.
    unsafe { prototype_value_has_property(proto.get_nanbox_u64(), key) }
}

#[inline(never)]
fn object_has_property_generic(obj: f64, key: f64) -> f64 {
    // A host object answers its own [[HasProperty]]. The probe declines a
    // NativeHost record by its kind (its probe word), so `in`, Reflect.has
    // and the `with` lookup all reach the host here, past that declination.
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_mutation::has(obj, key) {
        return value;
    }
    let nanbox_false = f64::from_bits(0x7FFC_0000_0000_0003u64); // TAG_FALSE
    let nanbox_true = f64::from_bits(0x7FFC_0000_0000_0004u64); // TAG_TRUE

    let obj_val = JSValue::from_bits(obj.to_bits());

    // `in` runs ToPropertyKey on the key for EVERY key type: per spec,
    // `RelationalExpression in ShiftExpression` is `ToPropertyKey(lval)`, so an
    // object key must have its `Symbol.toPrimitive` / `toString` / `valueOf`
    // invoked — exactly once, and even when the property is absent, because the
    // coercion is observable (#6944). Only strings (heap or SSO) and symbols
    // are already property keys; for them the coercion is identity and
    // allocates nothing, so it is skipped. Everything else goes through
    // `js_to_property_key` before the lookup: numbers (`307 in {307: …}` is
    // `"307" in {…}` — Next.js's `isRedirectError` does `Number(digest.at(-2))
    // in RedirectStatusCode`), booleans, null, undefined, BigInt, and objects.
    // (A proxy/handle receiver is handled below with the coerced key.)
    //
    // #6935: that coercion ALLOCATES the stringified key, and for an object key
    // it also runs user JS, so it can trigger a GC that evacuates the receiver
    // — and `obj` / `obj_val` are raw locals captured above. Root the receiver
    // across the coercion and read it back through the handle, mirroring
    // `js_object_get_property_key` / `js_object_set_property_key`.
    let (obj, obj_val, key) = {
        let kv = JSValue::from_bits(key.to_bits());
        if kv.is_any_string() || unsafe { crate::symbol::js_is_symbol(key) } != 0 {
            (obj, obj_val, key)
        } else {
            let scope = crate::gc::RuntimeHandleScope::new();
            let obj_handle = scope.root_nanbox_u64(obj.to_bits());
            let key = unsafe { crate::object::js_to_property_key(key) };
            let obj = f64::from_bits(obj_handle.get_nanbox_u64());
            // Coercion can replace the key and mutate/move the receiver.
            // Consume the resulting shape before the exotic dispatch walk.
            match unsafe {
                crate::object::layout_probe::probe_has(obj.to_bits(), key.to_bits(), false)
            } {
                1 => return f64::from_bits(JSValue::bool(true).bits()),
                0 => return f64::from_bits(JSValue::bool(false).bits()),
                _ => {}
            }
            (obj, JSValue::from_bits(obj.to_bits()), key)
        }
    };
    let key_val = JSValue::from_bits(key.to_bits());
    if let Some(view) = crate::array::subclass_elements::own_elements_value(obj) {
        if let Some(elements_key) =
            crate::array::subclass_elements::key_of_value(key).filter(|k| view.admits(*k))
        {
            if unsafe { crate::array::subclass_elements::has_own_key(view, elements_key) } {
                return nanbox_true;
            }
            // Absent index: not own — the ordinary walk continues to the
            // prototype chain (the shape carries no index keys).
        }
    }

    // ── #6748 fast path: ordinary heap object + string key ────────────────
    // One GC-header read classifies the receiver. A `GC_TYPE_OBJECT` cannot
    // be a proxy or handle-band id (non-heap addresses, rejected by
    // `try_read_gc_header`), a typed array / buffer / Map / Set / promise /
    // error / date / temporal cell (each has its own GC type), a closure
    // (`GC_TYPE_CLOSURE`), or an INT32 class ref (not a pointer). So the
    // per-registry probe gauntlet below — each arm a TLS access + HashMap
    // lookup, together the dominant cost of `in` on plain objects — is
    // skipped wholesale. The three object-relevant arms are preserved in
    // `object_string_key_has_property`.
    if key_val.is_any_string() {
        let addr = (obj_val.bits() & crate::value::POINTER_MASK) as usize;
        if let Some(h) = crate::value::addr_class::pointer_value_header(obj_val.bits()) {
            // RegExp cells (unlike Date/Error/Map/Set/…, which carry their own
            // GC types) are OBJECT-typed allocations registered in the exotic
            // expando registry — they must keep routing through the exotic arm
            // below (`"lastIndex" in re`), so one registry probe stays in the
            // fast path. Everything else OBJECT-typed is an ordinary object.
            if crate::gc_type_is_object!(h.obj_type)
                && super::super::exotic_expando::exotic_expando_kind(addr).is_none()
            {
                let present = unsafe {
                    object_string_key_has_property(addr as *const ObjectHeader, key, key_val)
                };
                // A class object owns `prototype` without storing it. Only a
                // miss on that one 9-byte key looks at the receiver's kind.
                if present.to_bits() == nanbox_false.to_bits() {
                    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                    if unsafe { crate::string::js_string_key_bytes(key_val, &mut sso) }
                        .is_some_and(super::class_object_has_prototype_property)
                        && super::super::class_registry::is_class_object_ptr(addr as *const u8)
                    {
                        return nanbox_true;
                    }
                }
                return present;
            }
        }
    }

    // A Proxy is a small registered id (POINTER_TAG with a tiny pointer), not a
    // heap object. Falling through to the symbol/class/pointer paths below would
    // deref the fake pointer (or call symbol helpers that do) and segfault. Route
    // `key in proxy` through the proxy `has` trap and ToBoolean-coerce, matching
    // `Reflect.has`.
    if crate::proxy_hooks::proxy_is_proxy(obj) != 0 {
        let r = crate::proxy_hooks::proxy_has(obj, key);
        return if crate::value::js_is_truthy(r) != 0 {
            nanbox_true
        } else {
            nanbox_false
        };
    }

    // Every native HANDLE_TAG value is a registry id, not a heap pointer.
    // Dispatch common/small handles (including crypto) here too: they fail the
    // heap-only is_pointer guard below and cannot reach its legacy handle-band
    // path. Use the same string-property dispatcher as reads, so numeric zero
    // is present and an undefined result is absent. Symbol presence walks
    // property holders without reading values or invoking getters.
    if obj_val.is_handle() {
        let addr = obj_val.as_handle();
        if key_val.is_any_string() {
            if own_expando_named(addr as i64, key) {
                return nanbox_true;
            }
            let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            let is_constructor = unsafe { crate::string::js_string_key_bytes(key_val, &mut sso) }
                == Some(b"constructor");
            if let Some(dispatch) = super::super::class_registry::handle_property_dispatch() {
                unsafe {
                    let key_ptr = crate::value::js_get_string_pointer_unified(key)
                        as *const crate::StringHeader;
                    if !key_ptr.is_null() {
                        let name_ptr =
                            (key_ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                        let name_len = (*key_ptr).byte_len as usize;
                        let result = dispatch(addr as i64, name_ptr, name_len);
                        if result.to_bits() != crate::value::TAG_UNDEFINED {
                            return nanbox_true;
                        }
                    }
                }
            }
            // The one inherited name a read of a handle takes from its prototype
            // (`http_handle_prototype::constructor_or_stub`).
            if is_constructor && handle_inherits_constructor(obj) {
                return nanbox_true;
            }
        } else if crate::value::addr_class::is_small_handle(addr as usize)
            && unsafe { crate::symbol::js_is_symbol(key) } != 0
        {
            if unsafe { crate::symbol::has_own_symbol_property(obj, key) } {
                return nanbox_true;
            }
            let prototype = super::super::prototype_chain::object_static_prototype(addr as usize)
                .map(f64::from_bits)
                .unwrap_or_else(|| super::super::object_ops::get_prototype_of_resolved(obj));
            if let Some(present) = symbol_in_prototype_chain(prototype, key) {
                return present;
            }
        }
        return nanbox_false;
    }

    // #6160: `Symbol in Class` where the member is a Symbol-keyed STATIC member
    // that registers through a scheme the generic symbol resolver below
    // (`js_object_get_symbol_property`) does not consult — it only sees the
    // data-valued class static symbols. `class_ref_has_symbol_member`
    // presence-checks the method/accessor and well-known static registrations,
    // so `sym in Class` matches Node even though those members dispatch through
    // dedicated call paths. Presence-only: `in` is [[HasProperty]], never [[Get]].
    if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
        if let Some(class_id) = crate::object::class_ref_id(obj) {
            if unsafe { class_ref_has_symbol_member(class_id, key) } {
                return nanbox_true;
            }
        }
    }

    // #1758: a SYMBOL key. The class-ref path below + the keys_array scan
    // (string keys only) can't see a class-object's static `[Sym]` props nor
    // ones inherited from a class-expression parent. Delegate to the symbol
    // resolver (handles INT32 class refs, POINTER class-objects, own +
    // prototype-chain), mirroring the string-key "present-and-not-undefined"
    // semantics. Fixes effect's `Predicate.hasProperty(classObj, TypeId)`
    // (`isSchema` → `dual` → `transformOrFail`) and `Sym in obj` generally.
    if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
        // Presence must not call a symbol getter or confuse an existing
        // undefined-valued property with an absent one.
        if unsafe {
            crate::symbol::has_own_symbol_property(obj, key)
                || crate::symbol::has_declared_prototype_symbol_property(obj, key)
        } {
            return nanbox_true;
        }
        if JSValue::from_bits(obj.to_bits()).is_pointer() {
            let prototype = super::super::object_ops::get_prototype_of_resolved(obj);
            if let Some(present) = symbol_in_prototype_chain(prototype, key) {
                return present;
            }
        }
        // Class statics the own-symbol tables do not hold.
        let v = unsafe { crate::symbol::js_object_get_symbol_property(obj, key) };
        return if v.to_bits() != crate::value::TAG_UNDEFINED {
            nanbox_true
        } else {
            nanbox_false
        };
    }

    // Refs #420 / #618: `Symbol in ClassRef` — drizzle's `entityKind in cls`.
    // Class refs are INT32-tagged. Check the class's static symbols for symbol
    // keys and CLASS_DYNAMIC_PROPS for string keys.
    {
        let bits = obj.to_bits();
        if let Some(class_id) = crate::object::class_value::class_ref_word(bits) {
            // Symbol key path.
            if crate::symbol::class_static_symbol_lookup_in_chain(class_id, key).is_some() {
                return nanbox_true;
            }
            // #6149: string key on a class ref (`"prototype" in C`,
            // `"staticField" in C`, `"staticMethod" in C`). Check the
            // constructor's own static members WITHOUT reading them, so a static
            // getter is never invoked (`in` is [[HasProperty]], not [[Get]]).
            // Inherited `Function.prototype` methods (`"call" in C`) and
            // inherited static *data* fields are not covered — the latter mirror
            // the get-by-name gap for the same shape. `constructor` is the one
            // `Function.prototype` member that IS covered: #9467 made the
            // class-ref read answer `C.constructor === Function` (inherited,
            // never own), and `in` must agree with `[[Get]]` on that key.
            if key_val.is_any_string() {
                let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                if let Some(name) = unsafe { crate::string::js_string_key_bytes(key_val, &mut sso) }
                    .and_then(|b| std::str::from_utf8(b).ok())
                {
                    let inherited_data = !matches!(name, "name" | "length")
                        && unsafe {
                            class_ref_has_inherited_static_data(
                                class_id,
                                crate::value::js_get_string_pointer_unified(key)
                                    as *const crate::StringHeader,
                                name,
                            )
                        };
                    let present = matches!(name, "prototype" | "name" | "length" | "constructor")
                        || (!super::super::class_registry::class_static_key_deleted(
                            class_id, name,
                        ) && (super::super::class_registry::class_has_own_dynamic_prop(
                            class_id, name,
                        )
                            || super::super::class_registry::lookup_static_method_in_chain(
                                class_id, name,
                            )
                            .is_some()
                            || super::super::class_registry::static_accessor_in_chain(
                                class_id, name,
                            )
                            || inherited_data));
                    if present {
                        return nanbox_true;
                    }
                    // #11492: the rest of the answer is the constructor's
                    // actual [[Prototype]]: %Function.prototype% for an
                    // unchanged base class (its members, the `caller` /
                    // `arguments` accessors included, are `in` every class, as
                    // `C.myHelper` reads them), `null` or another object after
                    // `Object.setPrototypeOf(C, …)`.
                    let proto = crate::object::js_object_get_prototype_of(obj);
                    if JSValue::from_bits(proto.to_bits()).is_null() {
                        return nanbox_false;
                    }
                    return js_object_has_property(proto, key);
                }
            }
            // Fallback: emit false for class refs that aren't in either table.
            return nanbox_false;
        }
    }

    if !obj_val.is_pointer() {
        return nanbox_false;
    }

    let obj_addr = obj_val.bits() & 0x0000_FFFF_FFFF_FFFF;

    // A COMMON/small handle-band id (crypto `Hash`, `Blob`, …) that fell through
    // the fetch-band arm above (`addr >= COMMON_HANDLE_BAND_END`) is a registry
    // id, NOT a heap object. The probes just below (`fetch_subclass_handle_id`,
    // `exotic_expando_kind`) and the generic own-property scan dereference
    // `obj_addr` as an `ObjectHeader`; on Linux a common-band id passes the low
    // `is_valid_obj_ptr` floor and reads unmapped memory (SIGSEGV) — macOS masks
    // it behind its 2 TB heap floor. Mirror the fetch-band arm: route a string
    // key through the same handle property dispatcher reads use (present iff it
    // resolves to a non-undefined value), and otherwise report absent — never
    // fall through to a heap deref. (Regression from #6434, which narrowed the
    // blanket handle-band guard to the fetch band; node-suite/zlib/handle-band-object-ops
    // `"__nope" in Blob/Hash`.)
    if crate::value::addr_class::is_handle_band(obj_addr as usize) {
        if key_val.is_any_string() {
            if own_expando_named(obj_addr as i64, key) {
                return nanbox_true;
            }
            if let Some(dispatch) = super::super::class_registry::handle_property_dispatch() {
                unsafe {
                    let key_ptr = crate::value::js_get_string_pointer_unified(key)
                        as *const crate::StringHeader;
                    if !key_ptr.is_null() {
                        let name_ptr =
                            (key_ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                        let name_len = (*key_ptr).byte_len as usize;
                        let result = dispatch(obj_addr as i64, name_ptr, name_len);
                        if result.to_bits() != crate::value::TAG_UNDEFINED {
                            return nanbox_true;
                        }
                    }
                }
            }
        }
        return nanbox_false;
    }

    // A `class X extends Request/Response` instance is a heap object whose native
    // members (`body`/`method`/`url`/`headers`/…) live on an underlying fetch
    // handle, not the JS prototype chain — property *reads* forward through the
    // stashed `__perry_fetch_handle__`. The `in` operator must forward too, or
    // `"body" in <Request subclass>` is `false`. Next.js's `NextRequest` extends
    // `Request`, and Auth.js gates request-body parsing on `"body" in request`
    // (`if(!("body" in e) || …) return`), so without this the credentials POST
    // body was never parsed and every login failed with `MissingCSRF`. Only a
    // STRING key forwards (native members are string-keyed); a miss falls through
    // to the generic own-property scan below so real expandos still resolve.
    if key_val.is_any_string() {
        if let Some(handle_id) = unsafe { super::fetch_subclass_handle_id(obj_addr as usize) } {
            if let Some(dispatch) = super::super::class_registry::handle_property_dispatch() {
                unsafe {
                    let key_ptr = crate::value::js_get_string_pointer_unified(key)
                        as *const crate::StringHeader;
                    if !key_ptr.is_null() {
                        let name_ptr =
                            (key_ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                        let name_len = (*key_ptr).byte_len as usize;
                        let result = dispatch(handle_id, name_ptr, name_len);
                        if result.to_bits() != crate::value::TAG_UNDEFINED {
                            return nanbox_true;
                        }
                    }
                }
            }
        }
    }

    // Date / RegExp / Error exotic instances: own expando props + builtin
    // slots + prototype methods. The generic pointer path below would
    // bit-cast the cell as an `ObjectHeader`.
    if let Some(kind) = super::super::exotic_expando::exotic_expando_kind(obj_addr as usize) {
        use super::super::exotic_expando::ExoticKind;
        let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let Some(kb) = (unsafe { crate::string::js_string_key_bytes(key_val, &mut sso) }) else {
            return nanbox_false;
        };
        let Ok(name) = std::str::from_utf8(kb) else {
            return nanbox_false;
        };
        if super::super::exotic_expando::exotic_has_own_property(kind, obj_addr as usize, name) {
            return nanbox_true;
        }
        let builtin_own = match kind {
            // HasProperty checks the key, not the value: the cell's flags say
            // which builtin slots are own, `undefined`-valued ones included.
            ExoticKind::Error => unsafe {
                crate::error::js_error_has_builtin_own_property(
                    obj_addr as *mut crate::error::ErrorHeader,
                    name,
                )
            },
            // Temporal built-in fields (year/month/calendar/…) are prototype
            // getters, not own data properties (like Date). Promise's
            // then/catch/finally are prototype methods, not own props.
            // Map/Set entries are internal slots; `size` and methods are
            // prototype members, not own props.
            ExoticKind::Date
            | ExoticKind::Temporal
            | ExoticKind::Promise
            | ExoticKind::Map
            | ExoticKind::Set => false,
        };
        if builtin_own {
            return nanbox_true;
        }
        // An Error whose [[Prototype]] is a Proxy: HasProperty asks the
        // proxy's `has` trap and reads no value (the value read below would
        // run its `get` trap instead).
        if matches!(kind, ExoticKind::Error) {
            let proto = crate::object::js_object_get_prototype_of(obj);
            if crate::proxy_hooks::proxy_is_proxy(proto) != 0 {
                let present = crate::proxy_hooks::proxy_has(proto, key);
                return if crate::value::js_is_truthy(present) != 0 {
                    nanbox_true
                } else {
                    nanbox_false
                };
            }
        }
        // Inherited prototype members (`"getTime" in date`, `"exec" in re`,
        // `"name" in err`, `"toString" in any`): the per-kind get arms in
        // `js_object_get_field_by_name` already resolve prototype methods,
        // so reuse them via a value-level read.
        let key_hdr =
            crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
        if !key_hdr.is_null() {
            let v = js_object_get_field_by_name(obj_addr as *const ObjectHeader, key_hdr);
            if !v.is_undefined() {
                return nanbox_true;
            }
        }
        return nanbox_false;
    }
    if obj_addr >= 0x10000 {
        if crate::typedarray_hook_slots::lookup_typed_array_kind(obj_addr as usize).is_some() {
            let ta = obj_addr as *const crate::typedarray_hook_slots::TypedArrayHeader;
            if key_val.is_any_string() {
                let key_str =
                    crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
                // `in` is [[HasProperty]], not [[HasOwnProperty]] — ordinary
                // keys consult the prototype chain (`"subarray" in ta`,
                // inherited `Object.prototype` expandos), while canonical
                // numeric indices stay bounds-only.
                let present =
                    unsafe { crate::typedarray_props::typed_array_has_property(ta, key_str) };
                return if present { nanbox_true } else { nanbox_false };
            }
            if key_val.is_number() {
                let f = f64::from_bits(key_val.bits());
                let present = unsafe {
                    f.is_finite()
                        && f >= 0.0
                        && f.fract() == 0.0
                        && f <= i32::MAX as f64
                        && (f as usize) < crate::buffer::store::length(ta as usize)
                };
                return if present { nanbox_true } else { nanbox_false };
            }
            return nanbox_false;
        }
        // #6148: `Uint8Array` / `Buffer` are `BufferHeader` cells (a buffer-family
        // GC type, not `GC_TYPE_TYPED_ARRAY`), so the typed-array arm above misses
        // them. A Buffer is a `Uint8Array`, so `in` consults numeric indices
        // (bounds) and the own/inherited members property-get can resolve.
        // #8149: an `ArrayBuffer` / `SharedArrayBuffer` / `DataView` is a
        // registered buffer with NO integer-indexed own properties, and no
        // `length` / `BYTES_PER_ELEMENT` slot either — node's `0 in dv` and
        // `"length" in dv` are both `false`. Asked ABOVE the byte-bounds arm,
        // which answers `true` for every in-range index unconditionally. An
        // index STORE does create an ordinary own property, so consult the
        // expando table before answering `false`.
        if crate::buffer::is_registered_buffer(obj_addr as usize)
            && crate::buffer::is_non_indexed_buffer_view(obj_addr as usize)
        {
            if let Some(name) = crate::buffer::canonical_index_key(f64::from_bits(key_val.bits())) {
                return if crate::buffer::buffer_has_own_prop(obj_addr as usize, &name)
                    || crate::buffer::buffer_inherited_has(obj_addr as usize, &name)
                {
                    nanbox_true
                } else {
                    nanbox_false
                };
            }
            if key_val.is_any_string() {
                let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                if let Some(name) = unsafe { crate::string::js_string_key_bytes(key_val, &mut sso) }
                    .and_then(|b| std::str::from_utf8(b).ok())
                {
                    if matches!(name, "length" | "BYTES_PER_ELEMENT") {
                        return nanbox_false;
                    }
                    if is_canonical_numeric_index_string(name) {
                        return if crate::buffer::buffer_has_own_prop(obj_addr as usize, name) {
                            nanbox_true
                        } else {
                            nanbox_false
                        };
                    }
                    // #BUFNS: an ordinary object: own, else its [[Prototype]]
                    // chain (node's members are on the intrinsic), never the
                    // Buffer method table.
                    if crate::buffer::buffer_has_own_prop(obj_addr as usize, name)
                        || crate::object::get_accessor_descriptor(obj_addr as usize, name).is_some()
                    {
                        return nanbox_true;
                    }
                }
            }
            if key_val.is_any_string() || unsafe { crate::symbol::js_is_symbol(key) } != 0 {
                let proto = crate::object::view_prototype_bits(obj_addr as usize);
                if proto == crate::value::TAG_NULL {
                    return nanbox_false;
                }
                return js_object_has_property(f64::from_bits(proto), key);
            }
        }
        if crate::buffer::is_registered_buffer(obj_addr as usize) {
            let buf = obj_addr as *const crate::buffer::BufferHeader;
            let len = crate::buffer::js_buffer_length(buf);
            if key_val.is_number() {
                let f = f64::from_bits(key_val.bits());
                let present = f.is_finite()
                    && f >= 0.0
                    && f.fract() == 0.0
                    && f <= i32::MAX as f64
                    && (f as i32) < len;
                return if present { nanbox_true } else { nanbox_false };
            }
            if key_val.is_any_string() {
                let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                if let Some(name) = unsafe { crate::string::js_string_key_bytes(key_val, &mut sso) }
                    .and_then(|b| std::str::from_utf8(b).ok())
                {
                    // The builtin members answer by name while the receiver
                    // has its original prototype; the walk below answers
                    // for a replaced one.
                    let original_prototype = || {
                        use crate::buffer::store::{PROTOTYPE_KEY, bag_get};
                        unsafe { bag_get(obj_addr as usize, PROTOTYPE_KEY) }.is_none()
                    };
                    if matches!(
                        name,
                        "length" | "byteLength" | "byteOffset" | "BYTES_PER_ELEMENT" | "buffer"
                    ) && original_prototype()
                    {
                        return nanbox_true;
                    }
                    // The name list also holds the accessors of DataView
                    // (`getInt8`, `setInt8`), which no Buffer inherits.
                    if crate::object::buffer_dispatch::is_buffer_method_name(name)
                        && !name.starts_with("get")
                        && !name.starts_with("set")
                        && crate::object::builtin_proto::prototype_unwritten(
                            crate::object::builtin_proto::BuiltinProto::Buffer,
                        )
                        && original_prototype()
                    {
                        return nanbox_true;
                    }
                    // A CanonicalNumericIndexString (`"0"`, `"100"`, `"-1"`,
                    // `"1.5"`, `"-0"`, `"NaN"`) is resolved ENTIRELY by the
                    // IntegerIndexed [[HasProperty]] (ECMA-262 §10.4.9.2): present
                    // iff it is a valid in-bounds integer index, absent otherwise,
                    // and it NEVER consults the prototype. So an out-of-bounds
                    // (`"100"` on a length-5 view), negative, or fractional
                    // canonical index short-circuits to false here rather than
                    // falling through to the prototype scan below. Non-canonical
                    // forms (`"00"`, `"1e3"`, `"0x1"`) stay ordinary string keys.
                    if is_canonical_numeric_index_string(name) {
                        if let Ok(idx) = name.parse::<u32>() {
                            if idx.to_string() == name && idx < len as u32 {
                                return nanbox_true;
                            }
                        }
                        return nanbox_false;
                    }
                    // Named keys use the same shaped bag for every byte brand.
                    let key_str = crate::value::js_get_string_pointer_unified(key)
                        as *const crate::StringHeader;
                    if unsafe {
                        crate::typedarray_props::typed_array_has_own_property(
                            obj_addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
                            key_str,
                        )
                    } {
                        return nanbox_true;
                    }
                    if crate::buffer::buffer_get_own_prop(obj_addr as usize, name).is_some() {
                        return nanbox_true;
                    }
                }
            }
            // Every other member is on the actual prototype chain.
            if key_val.is_any_string() || unsafe { crate::symbol::js_is_symbol(key) } != 0 {
                let scope = crate::gc::RuntimeHandleScope::new();
                let key = scope.root_nanbox_f64(key);
                let proto = crate::object::js_object_get_prototype_of(obj);
                if proto.to_bits() != crate::value::TAG_NULL {
                    return js_object_has_property(proto, key.get_nanbox_f64());
                }
            }
            return nanbox_false;
        }
        let obj_ptr = obj_addr as *mut ObjectHeader;
        unsafe {
            if !obj_ptr.is_null() && (*obj_ptr).class_id == NATIVE_MODULE_CLASS_ID {
                let key_ptr =
                    crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
                let present = native_module_namespace_has_property(obj_ptr, key_ptr);
                return if present { nanbox_true } else { nanbox_false };
            }
        }
    }
    // Small handle receiver (`"prop" in crypto.createDiffieHellman(...)`,
    // Fastify handles, etc.). The generic object path below would treat the
    // handle id as an ObjectHeader pointer and can crash while reading
    // `keys_array`. Mirror the property-get IC miss path: ask the registered
    // handle property dispatcher whether the property resolves to a real
    // value.
    if crate::value::addr_class::is_small_handle(obj_addr as usize) {
        // #1781: accept inline SSO short keys (`"id" in handle`) — is_string()
        // is STRING_TAG-only, so a <=5-char key skipped the handle dispatcher
        // and `in` wrongly returned false. Materialize SSO bytes to a heap
        // header before reading name_ptr/name_len.
        if key_val.is_any_string() {
            unsafe {
                if let Some(dispatch) = super::super::class_registry::handle_property_dispatch() {
                    let key_ptr = crate::value::js_get_string_pointer_unified(key)
                        as *const crate::StringHeader;
                    let name_ptr =
                        (key_ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                    let name_len = (*key_ptr).byte_len as usize;
                    let result = dispatch(obj_addr as i64, name_ptr, name_len);
                    if result.to_bits() != crate::value::TAG_UNDEFINED {
                        return nanbox_true;
                    }
                }
            }
        }
        return nanbox_false;
    }

    let obj_ptr = obj_val.as_pointer::<ObjectHeader>();
    if obj_ptr.is_null() {
        return nanbox_false;
    }

    // Private names are never reflectable via `Reflect.has` / `in`: a
    // `#name`-prefixed string key on a class instance is a private element
    // stored in an internal slot, invisible to ordinary [[HasProperty]]. The
    // genuine private brand check (`#name in obj`) routes through
    // `js_private_brand_check`, not here. Mirrors `js_object_has_own`'s
    // `#`-hiding (gated on `class_id != 0`).
    // A private field (#11791) is an entry of the key list, not a property:
    // the own lookup of every hop (`ordinary_has_property`) reads its entry
    // where it finds the key.
    if unsafe { (*obj_ptr).class_id != 0 } && key_val.is_any_string() {
        let key_ptr =
            crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
        if let Some(k) = unsafe { super::super::has_own_helpers::str_from_string_header(key_ptr) } {
            if super::is_internal_runtime_key(k) {
                return nanbox_false;
            }
        }
    }

    if unsafe { (*obj_ptr).class_id == NATIVE_MODULE_CLASS_ID } {
        if !key_val.is_any_string() {
            return nanbox_false;
        }
        let key_str =
            crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
        if key_str.is_null() {
            return nanbox_false;
        }
        let present = unsafe { native_module_namespace_has_property(obj_ptr, key_str) };
        return if present { nanbox_true } else { nanbox_false };
    }

    // Issue #323: array fast path. `n in arr` with a numeric key was always
    // returning false because the receiver was treated as ObjectHeader and
    // the key-is-string guard below rejected the numeric key. Detect an
    // ArrayHeader by GC type byte; for numeric keys check `index < length`
    // and slot != TAG_HOLE (distinguishes a hole from an explicit
    // `arr[i] = undefined` write, the latter overwrites HOLE with UNDEFINED).
    if (obj_ptr as usize) >= crate::gc::GC_HEADER_SIZE + 0x1000 {
        unsafe {
            let gc_header =
                (obj_ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            if crate::gc_type_is_array!((*gc_header).obj_type) {
                // Issue #233: resolve a grow forwarding pointer so `index in arr`
                // / `arr.hasOwnProperty(i)` stay correct after `arr.length = N`.
                let arr = crate::array::clean_arr_ptr(obj_ptr as *const crate::array::ArrayHeader);
                // Named keys still need Proxy dispatch below. Indexed keys use
                // array_spec_has_index, which owns the complete prototype walk.
                let proxy_proto =
                    super::super::prototype_chain::object_static_prototype(obj_ptr as usize)
                        .filter(|&b| (b >> 48) == 0x7FFD)
                        .map(f64::from_bits)
                        .filter(|&v| crate::proxy_hooks::proxy_is_proxy(v) != 0);
                // Numeric key: extract the index. Accept both NaN-boxed i32
                // and plain f64 (e.g. literal `1`) provided it's a
                // non-negative integer in range.
                let idx: Option<u32> = if key_val.is_number() {
                    let f = f64::from_bits(key_val.bits());
                    if f >= 0.0 && f.fract() == 0.0 && f < u32::MAX as f64 {
                        Some(f as u32)
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(idx) = idx {
                    return if crate::array::array_spec_has_index(arr, idx) {
                        nanbox_true
                    } else {
                        nanbox_false
                    };
                }
                if key_val.is_any_string() {
                    let key_str = crate::value::js_get_string_pointer_unified(key)
                        as *const crate::StringHeader;
                    if !key_str.is_null() {
                        if let Some(key_name) =
                            super::super::has_own_helpers::str_from_string_header(key_str)
                        {
                            if super::super::has_own_helpers::array_own_key_present(arr, key_str) {
                                return nanbox_true;
                            }
                            if let Some(idx) = super::super::canonical_array_index(key_name) {
                                return if crate::array::array_spec_has_index(arr, idx) {
                                    nanbox_true
                                } else {
                                    nanbox_false
                                };
                            } else if super::accessors::array_prototype_property_value_key(
                                key_str,
                                obj_ptr as usize,
                            )
                            .is_some()
                            {
                                return nanbox_true;
                            }
                            if let Some(proxy) = proxy_proto {
                                return if crate::value::js_is_truthy(crate::proxy_hooks::proxy_has(
                                    proxy, key,
                                )) != 0
                                {
                                    nanbox_true
                                } else {
                                    nanbox_false
                                };
                            }
                        }
                    }
                }
                return nanbox_false;
            }
            // Functions have a different own-property layout. HasProperty
            // must inspect presence, not read a value or invoke a getter.
            if (*gc_header).obj_type == crate::gc::GC_TYPE_CLOSURE {
                return if function_has_property(obj, key) {
                    nanbox_true
                } else {
                    nanbox_false
                };
            }
        }
    }

    // #1781: accept inline SSO short keys here too — `"abc" in obj` for a
    // <=5-char key arrives as a SHORT_STRING_TAG value that is_string()
    // rejects, so `in` wrongly returned false. Materialize to a heap header
    // (stored keys in keys_array are always heap, so js_string_equals works).
    if !key_val.is_any_string() {
        return nanbox_false;
    }

    let key_str = crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;

    unsafe {
        if ordinary_has_property(obj_ptr, key_str) {
            nanbox_true
        } else {
            nanbox_false
        }
    }
}

/// #6748 fast-path tail for `js_object_has_property`: the receiver is a
/// verified `GC_TYPE_OBJECT` and the key is a string. Replicates exactly the
/// object-relevant arms of the full gauntlet — the fetch-subclass native
/// forward (gated on the process-global "ever stashed" flag), `#private`-name
/// hiding, native-module virtual keys — then the ordinary spec walk.
unsafe fn object_string_key_has_property(
    obj_ptr: *const ObjectHeader,
    key: f64,
    key_val: JSValue,
) -> f64 {
    let nanbox_false = f64::from_bits(0x7FFC_0000_0000_0003u64); // TAG_FALSE
    let nanbox_true = f64::from_bits(0x7FFC_0000_0000_0004u64); // TAG_TRUE

    let env_key = crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
    if let Some(present) = crate::process::process_env_has_field(obj_ptr, env_key) {
        if present {
            return nanbox_true;
        }
        // An absent environment key can still be inherited from
        // Object.prototype (`"toString" in process.env`), so only the positive
        // OS-backed result is terminal here.
    }

    // `class X extends Request/Response` instances forward native members
    // (`body`/`method`/…) through their stashed fetch handle. Gated: programs
    // that never construct a fetch subclass skip the per-call key alloc +
    // property read entirely.
    if crate::object::field_get_set::FETCH_SUBCLASS_EVER.load(std::sync::atomic::Ordering::Relaxed)
    {
        if let Some(handle_id) = super::fetch_subclass_handle_id(obj_ptr as usize) {
            if let Some(dispatch) = super::super::class_registry::handle_property_dispatch() {
                let key_ptr =
                    crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
                if !key_ptr.is_null() {
                    let name_ptr =
                        (key_ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                    let name_len = (*key_ptr).byte_len as usize;
                    let result = dispatch(handle_id, name_ptr, name_len);
                    if result.to_bits() != crate::value::TAG_UNDEFINED {
                        return nanbox_true;
                    }
                }
            }
        }
    }

    // Runtime-only keys of a class instance are invisible to ordinary
    // [[HasProperty]], while a public computed key such as `"#name"` is a
    // normal String property. A private field (#11791) is not a property
    // either: `ordinary_has_property` reads its entry where it finds the key.
    let class_id = (*obj_ptr).class_id;
    if class_id != 0 {
        let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        if let Some(b) = crate::string::js_string_key_bytes(key_val, &mut sso) {
            if super::is_internal_runtime_key_bytes(b) {
                return nanbox_false;
            }
        }
        // Native-module namespaces (console, fs, …) expose VIRTUAL keys —
        // dispatch tables, not keys_array entries.
        if class_id == NATIVE_MODULE_CLASS_ID {
            let key_str =
                crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
            if key_str.is_null() {
                return nanbox_false;
            }
            let present = native_module_namespace_has_property(obj_ptr, key_str);
            return if present { nanbox_true } else { nanbox_false };
        }
    }

    let key_str = crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
    if ordinary_has_property(obj_ptr, key_str) {
        nanbox_true
    } else {
        nanbox_false
    }
}

unsafe fn function_has_property(receiver: f64, key: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let current = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    for _ in 0..1024 {
        let key_ptr = crate::value::js_get_string_pointer_unified(key.get_nanbox_f64())
            as *const crate::StringHeader;
        let Some(name) = super::super::has_own_helpers::str_from_string_header(key_ptr) else {
            return false;
        };
        let addr = crate::value::js_nanbox_get_pointer(current.get_nanbox_f64()) as usize;
        // `caller` / `arguments` are accessors on %Function.prototype%
        // (ECMA-262 10.2.4 AddRestrictedFunctionProperties), never own keys of
        // a function, so they are found by the walk below exactly when the
        // actual [[Prototype]] chain still reaches %Function.prototype%.
        if super::super::has_own_helpers::closure_own_key_present(addr, name) {
            return true;
        }
        // This resolves explicit, generator and default Function prototypes.
        // Both inputs stay rooted across lazy prototype materialization.
        let proto = crate::object::js_object_get_prototype_of(current.get_nanbox_f64());
        if JSValue::from_bits(proto.to_bits()).is_null() {
            return false;
        }
        current.set_nanbox_f64(proto);
        let addr = crate::value::js_nanbox_get_pointer(proto) as usize;
        if !crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|hdr| hdr.obj_type == crate::gc::GC_TYPE_CLOSURE)
        {
            return crate::value::js_is_truthy(js_object_has_property(
                current.get_nanbox_f64(),
                key.get_nanbox_f64(),
            )) != 0;
        }
    }
    false
}

/// `OrdinaryHasProperty(O, P)` (ECMA-262 10.1.7.1) for ordinary heap objects:
/// true when `P` is an own property of `O` OR of any object in `O`'s
/// `[[Prototype]]` chain.
///
/// Pre-fix the `in`-operator tail only scanned the receiver's own `keys_array`
/// and, fatally, treated a present key whose stored value is `undefined` as
/// absent. That conflated three distinct cases: a deleted property (`delete`
/// actually removes the key from `keys_array`, so it never reaches here), an
/// explicit `obj.x = undefined` (own, present), and an own *accessor* whose
/// backing slot reads `undefined`. It also never walked the prototype chain, so
/// inherited data/accessor properties — and `ToPropertyDescriptor`'s
/// `HasProperty(desc, "value"/"get"/...)` reads on a descriptor whose fields are
/// inherited or accessor-backed — wrongly reported absent.
///
/// This implements the spec walk: at each level check own-key presence (a key in
/// `keys_array`, regardless of stored value) and the own-accessor side table,
/// then advance to the recorded `[[Prototype]]`. When the chain ends without an
/// explicit prototype, an inherited `Object.prototype` method still counts.
unsafe fn ordinary_has_property(
    obj_ptr: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> bool {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let key_name = super::super::has_own_helpers::str_from_string_header(key);
    // Wall 10 follow-up: if `Object.setPrototypeOf(instance, proto)` recorded an
    // explicit replacement `[[Prototype]]` for THIS instance, the class-vtable
    // fallback below must be skipped — the recorded chain (walked above) is now
    // authoritative, so a key that was deleted/replaced off the prototype must
    // not be resurrected from the original class vtable.
    // Asked at the class-vtable fallback below, which is the ONLY consumer and
    // is reached only after the whole chain walk has missed. Resolving it here
    // spent a shape/registry probe on every call, including the common one that
    // finds an own key on the first hop and returns from the loop. Nothing in
    // the walk can change the recorded prototype (it runs no user code), so
    // asking later is the same answer.
    let mut cur = obj_ptr;
    let mut last_valid = obj_ptr;
    // Bounded by the chain, not a hop count (#12698: `"k" in o` was false
    // past 1024 hops).
    let mut cycle = super::super::prototype_chain::ChainCycle::new();
    loop {
        if cur.is_null()
            || cycle.repeats(cur as usize)
            || !super::super::is_valid_obj_ptr(cur as *const u8)
            || !crate::value::addr_class::is_above_handle_band(cur as usize)
        {
            break;
        }
        if key_name != Some("then") {
            if let Some(result) = super::super::deferred_namespace::with_key_target(
                crate::value::js_nanbox_pointer(cur as i64),
                crate::value::js_nanbox_string(key as i64),
                |target, property_key| {
                    ordinary_has_property(
                        JSValue::from_bits(target.to_bits()).as_pointer::<ObjectHeader>(),
                        crate::value::js_get_string_pointer_unified(property_key)
                            as *const crate::StringHeader,
                    )
                },
            ) {
                return result;
            }
        }
        last_valid = cur;
        // A class object made at run time (`class X extends make(..) {}`, one
        // declaration evaluated many times) owns exactly the statics it was
        // given and inherits from the actual parent class OBJECT — what
        // `Object.hasOwn` and `getPrototypeOf` report and [[Get]] follows. The
        // shape and class-id walk below answers per declaration (every class
        // object of it at once), so a static given to one sibling read as
        // present on the others and on their subclasses.
        if super::super::class_registry::is_class_object_ptr(cur as *const u8) {
            let receiver = crate::value::js_nanbox_pointer(cur as i64);
            let key_value = crate::value::js_nanbox_string(key as i64);
            if crate::value::js_is_truthy(crate::object::js_object_has_own(receiver, key_value))
                != 0
            {
                return true;
            }
            let proto = crate::object::js_object_get_prototype_of(receiver);
            let proto_val = JSValue::from_bits(proto.to_bits());
            if proto_val.is_pointer() {
                let p = (proto.to_bits() & crate::value::POINTER_MASK) as *const ObjectHeader;
                if !p.is_null() && p != cur {
                    cur = p;
                    continue;
                }
            }
            if proto_val.is_null() {
                return false;
            }
        }
        // A prototype hop can land on a real Array (`Foo.prototype = [1,2,3]`,
        // test262 reduce/reduceRight `subclassed array` cases): its layout is
        // `ArrayHeader { length, capacity }` + inline elements, NOT the
        // `ObjectHeader.keys_array` shape `own_key_present` expects, so reading
        // `crate::object::object_keys_array(cur)` off an array node finds garbage (or nothing) and
        // every indexed/`"length"` lookup wrongly reports absent. Detect the
        // GC type and route to the array-aware own-key check instead.
        let cur_type =
            crate::value::addr_class::try_read_gc_header(cur as usize).map(|hdr| hdr.obj_type);
        if cur_type == Some(crate::gc::GC_TYPE_CLOSURE) {
            return function_has_property(
                crate::value::js_nanbox_pointer(cur as i64),
                crate::value::js_nanbox_string(key as i64),
            );
        }
        // An exotic cell on the chain (`Object.create(error)`, or of a Buffer)
        // is no `ObjectHeader`: its own arm answers for it and its prototypes.
        let is_byte_view = cur_type.is_some_and(|t| !crate::gc_type_is_object!(t))
            && (crate::typedarray_hook_slots::lookup_typed_array_kind(cur as usize).is_some()
                || crate::buffer::header::is_owned_byte_cell(cur as usize));
        if is_byte_view
            || cur_type
                .is_some_and(|t| super::super::exotic_expando::exotic_kind_of_gc_type(t).is_some())
                && crate::value::addr_class::try_read_tracked_gc_header(cur as usize).is_some()
        {
            return crate::value::js_is_truthy(js_object_has_property(
                crate::value::js_nanbox_pointer(cur as i64),
                crate::value::js_nanbox_string(key as i64),
            )) != 0;
        }
        let cur_is_array = cur_type == Some(crate::gc_array_type_pat!());
        if cur_is_array {
            if super::super::has_own_helpers::array_own_key_present(
                cur as *const crate::array::ArrayHeader,
                key,
            ) {
                return true;
            }
        } else {
            // A host object on the chain answers the rest of the walk: its
            // [[HasProperty]] is the host's (ECMA-262 10.1.7.1 step 5), so
            // its own list is not read. Its record's kind says so.
            #[cfg(feature = "native-host-objects")]
            if crate::object::shapes::object_shape_record(cur).is_some_and(|r| {
                r.object_kind() == crate::object::shapes::ShapeObjectKind::NativeHost
            }) && let Some(value) = crate::object::host_mutation::has(
                crate::value::js_nanbox_pointer(cur as i64),
                crate::value::js_nanbox_string(key as i64),
            ) {
                return crate::value::js_is_truthy(value) != 0;
            }
            // #6743: wide objects answer own-key presence via the O(1) sidecar
            // the [[Set]]/define append paths maintain — the linear
            // `own_key_present` scan made `k in wideObj` O(N) per MISS, which
            // turned webpack/Babel's re-export loop (`if (k in exports) …` per
            // key) quadratic. Narrow or non-indexable receivers keep the scan.
            let own = super::super::own_property_present_via_index(cur as *mut ObjectHeader, key)
                .unwrap_or_else(|| {
                    super::super::own_property_present(cur as *mut ObjectHeader, key)
                });
            if own {
                // Own data / overflow key present (value-agnostic: `delete`
                // removes the key, so a present key — even one holding
                // `undefined` — is an own property).
                return true;
            }
        }
        // Own accessor property (also mirrored into `keys_array`, but check the
        // side table directly so a get-only accessor is never missed).
        // Accessor membership comes from the holder shape.
        if let Some(name) = key_name {
            if crate::object::descriptor_state::object_has_descriptors(cur as usize)
                && get_accessor_descriptor(cur as usize, name).is_some()
            {
                return true;
            }
        }
        // Advance to the recorded `[[Prototype]]`.
        let cur_addr = cur as usize;
        match super::super::prototype_chain::object_static_prototype(cur_addr) {
            Some(b) if b == TAG_NULL => return false,
            Some(b) => {
                let top16 = b >> 48;
                // A Proxy prototype hop (ECMA-262 10.1.7.1 step 5: `Return ?
                // parent.[[HasProperty]](P)`) — the small registered proxy id is
                // NOT a real heap pointer, so continuing the raw-pointer walk
                // below would misread garbage (or crash). Dispatch through the
                // proxy's own `[[HasProperty]]` (trap, or its trap-less forward
                // through further proxy targets / the eventual real target) and
                // use its boolean result directly — that call already resolves
                // the rest of the chain.
                if top16 == 0x7FFD {
                    let proto_val = f64::from_bits(b);
                    if crate::proxy_hooks::proxy_is_proxy(proto_val) != 0 {
                        let key_val =
                            f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
                        let result = crate::proxy_hooks::proxy_has(proto_val, key_val);
                        return crate::value::js_is_truthy(result) != 0;
                    }
                }
                let p = if top16 == 0x7FFD {
                    (b & crate::value::POINTER_MASK) as usize
                } else if top16 == 0 && b > 0x10000 {
                    b as usize
                } else {
                    break;
                };
                if p == 0 || p == cur_addr {
                    break;
                }
                cur = p as *const ObjectHeader;
            }
            // No explicit static `[[Prototype]]` recorded. But `Object.create(proto)`
            // and `Function.prototype = obj` model the prototype link via a synthetic
            // class_id → prototype object (`CLASS_PROTOTYPE_OBJECTS`), which the
            // recorded-static-prototype walk above can't see. Without hopping it,
            // `key in Object.create({ key: … })` — and even inherited
            // `Object.prototype` members on such a receiver (its synthetic class_id
            // makes the `Object.prototype` tail below bail) — were wrongly reported
            // absent. Hop through that synthetic prototype object and continue; the
            // field-GET path resolves the same chain via `resolve_proto_chain_field`.
            None => {
                // A prototype hop can land on a real `ArrayHeader` (`Foo.prototype
                // = [1,2,3]`), whose layout has no `class_id` field — reading one
                // would misinterpret the array's `length`/`capacity` as a class id
                // and could spuriously hop. Arrays never model a synthetic
                // prototype, so skip the lookup for them.
                if !cur_is_array {
                    let cur_class_id = unsafe { (*cur).class_id };
                    // A DECLARED class instance (`class C {}; new C()`) records no
                    // static `[[Prototype]]`: its prototype is the reflective
                    // `C.prototype` object in the SEPARATE `CLASS_DECL_PROTOTYPE_OBJECTS`
                    // table, which the synthetic-proto lookup below cannot see.
                    // `js_object_get_prototype_of` already resolves it (that is why
                    // `Object.getPrototypeOf(inst) === C.prototype` holds), so without
                    // the same hop here `in` and `getPrototypeOf` disagreed about the
                    // very same chain: `"m" in new C()` was false for any member that
                    // is not a vtable method — notably a method added by ASSIGNMENT
                    // (`C.prototype.m = fn`, stored on the prototype itself), which the
                    // `class_instance_has_method` vtable fallback below does not cover.
                    // That divergence silently emptied `for…in` over an instance: the
                    // #6147 for-in desugar re-checks every snapshotted key with
                    // `key in obj` (so a key deleted mid-iteration is not visited), and
                    // this `false` filtered the inherited keys back out again.
                    //
                    // Resolve through the materializing accessor — the same one
                    // `js_object_get_prototype_of` uses — so the walk is
                    // order-independent, including a first read before any prototype
                    // assignment has materialized the decl-proto object.
                    let declared_proto = if crate::object::shapes::receiver_has_class_identity(cur)
                    {
                        crate::object::class_decl_prototype_value_for_instance_class(cur_class_id)
                    } else {
                        None
                    };
                    if let Some(decl_proto) = declared_proto {
                        let decl_ptr = (decl_proto.to_bits() & crate::value::POINTER_MASK)
                            as *const ObjectHeader;
                        // The decl-proto object is allocated WITH the class's own id
                        // (`js_object_alloc(class_id, 0)`), so re-resolving it from the
                        // proto itself yields the same pointer — hopping again would
                        // spin. Stop at the self-edge; the decl-proto records a real
                        // static `[[Prototype]]` to its parent, which the walk above
                        // follows on the next turn.
                        if !decl_ptr.is_null() && decl_ptr != cur {
                            cur = decl_ptr;
                            continue;
                        }
                    }
                    let synth_proto = crate::object::class_prototype_object(cur_class_id);
                    if !synth_proto.is_null() && synth_proto as *const ObjectHeader != cur {
                        cur = synth_proto as *const ObjectHeader;
                        continue;
                    }
                }
                break;
            }
        }
    }
    // A class's lazy holder may not have existed when the first walk started.
    // Materialize it and ask its actual shape chain for membership.
    if super::super::prototype_chain::object_static_prototype(obj_ptr as usize).is_none() {
        if let Some(name) = key_name {
            let class_id = unsafe { (*obj_ptr).class_id };
            if class_id != 0
                && crate::object::shapes::receiver_has_class_identity(obj_ptr)
                && super::super::native_module::class_instance_has_method(class_id, name)
            {
                return true;
            }
        }
    }
    // Inherited `Object.prototype` properties (`toString`, `hasOwnProperty`, …,
    // plus any user-assigned `Object.prototype` members).
    ordinary_object_prototype_property_value(last_valid, key).is_some()
}

/// #11542: `[[HasProperty]]` on a native-module namespace object. Its own
/// properties are its module's export surface (the set `hasOwnProperty` and
/// `Object.keys` report); on an own miss the answer continues at its
/// `[[Prototype]]`, exactly as for any ordinary object, so `"constructor" in
/// ns` holds.
///
/// # Safety
/// `obj` must point to a live `NATIVE_MODULE_CLASS_ID` object; `key` is a
/// string key or null.
unsafe fn native_module_namespace_has_property(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> bool {
    let Some(key_name) = super::super::has_own_helpers::str_from_string_header(key) else {
        return false;
    };
    let own = read_native_module_name(obj)
        .as_deref()
        .is_some_and(|module_name| {
            super::super::native_module::native_namespace_has_own(module_name, key_name)
        });
    if own {
        return true;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let key_h = scope.root_nanbox_f64(crate::value::nanbox_string_key(key));
    // May allocate (the default prototype is resolved lazily).
    let proto_bits = super::super::native_module::native_module_namespace_prototype_bits(obj);
    let key =
        crate::value::js_nanbox_get_pointer(key_h.get_nanbox_f64()) as *const crate::StringHeader;
    prototype_value_has_property(proto_bits, key)
}

/// #9192: ECMA-262 `[[HasProperty]]` on a value that is serving as some other
/// object's recorded `[[Prototype]]`.
///
/// The array index / named-key `in` arms need this: their receiver is an
/// `ArrayHeader`, so they cannot enter [`ordinary_has_property`]'s object walk
/// on the receiver itself, but the recorded prototype they must consult is an
/// ordinary object (or another array — the walk handles both). `TAG_NULL`
/// answers `false`: `Object.setPrototypeOf(arr, null)` inherits nothing.
pub(crate) unsafe fn prototype_value_has_property(
    proto_bits: u64,
    key: *const crate::StringHeader,
) -> bool {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    if proto_bits == TAG_NULL || key.is_null() {
        return false;
    }
    let proto_val = f64::from_bits(proto_bits);
    if crate::proxy_hooks::proxy_is_proxy(proto_val) != 0 {
        let key_val = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
        return crate::value::js_is_truthy(crate::proxy_hooks::proxy_has(proto_val, key_val)) != 0;
    }
    let top16 = proto_bits >> 48;
    let proto_ptr = if top16 == 0x7FFD {
        (proto_bits & crate::value::POINTER_MASK) as usize
    } else if top16 == 0 && crate::value::addr_class::is_above_handle_band(proto_bits as usize) {
        // The literal floor here was 0x10000, an order of magnitude BELOW
        // HANDLE_BAND_MAX (0x200000), so this raw-pointer branch admitted
        // handle-band values and handed them to a dereference.
        proto_bits as usize
    } else {
        return false;
    };
    // Band predicate before the validity check (#6279): a handle value is
    // below HANDLE_BAND_MAX and must not reach a dereference.
    if proto_ptr == 0
        || !crate::value::addr_class::is_above_handle_band(proto_ptr as usize)
        || !super::super::is_valid_obj_ptr(proto_ptr as *const u8)
    {
        return false;
    }
    ordinary_has_property(proto_ptr as *const ObjectHeader, key)
}

/// Get a field by its string key name
/// Returns the field value or undefined if the key is not found
/// A class function object read with the caller's own key header (no key
/// string is built): its class lookup. `None` for any other receiver — one
/// ShapeId-word pre-filter; the class shape is sticky and implies the class
/// code pointer.
#[inline]
pub(crate) unsafe fn class_closure_read_by_key(
    obj: usize,
    key: *const crate::StringHeader,
) -> Option<f64> {
    let class_id = crate::object::class_value::class_closure_id(obj)?;
    let value = super::get_field_by_name::class_value_get_field(
        obj as *const crate::object::ObjectHeader,
        key,
        obj as u64,
        class_id,
    );
    Some(f64::from_bits(value.bits()))
}

/// The function-miss read of `key` off the closure `*obj`. The Get can run an
/// inherited getter, or build a kind intrinsic, and so collect: `obj` and
/// `key` are rooted across it and written back reloaded, so the caller keeps
/// using them after a `None` (every `Some` is returned at once).
pub(crate) unsafe fn closure_dynamic_prop_by_key(
    obj: &mut usize,
    key: &mut *const crate::StringHeader,
) -> Option<f64> {
    if key.is_null() || !crate::closure::is_closure_ptr(*obj) {
        return None;
    }
    // A class lookup is the complete [[Get]], including an accessor whose
    // value is undefined. The slow entry must not retry it as a function miss.
    if let Some(value) = class_closure_read_by_key(*obj, *key) {
        return Some(value);
    }
    let name = crate::string::header_str_checked(*key)?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_root = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(*obj as i64));
    let key_root = scope.root_nanbox_f64(crate::value::js_nanbox_string(*key as i64));
    let val = crate::closure::closure_get_dynamic_prop_keyed(*obj, name, *key);
    *obj = (obj_root.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
    *key = (key_root.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::StringHeader;
    let obj = *obj;
    let name = crate::string::header_str_checked(*key)?;
    // Function methods were already resolved, including a getter or own
    // slot returning undefined. Do not repeat that read or synthesize a
    // fallback method over an explicit undefined value (#11175).
    if val.to_bits() != crate::value::TAG_UNDEFINED || matches!(name, "call" | "apply" | "bind") {
        return Some(val);
    }
    // #4533/#3716: reading an inherited Function/Object prototype method as a
    // value off a closure (`Error.isPrototypeOf`, `f.bind`) must yield a real
    // callable, not `undefined`, so `typeof Error.isPrototypeOf === "function"`.
    if let Some(method) = reified_function_method_name(name) {
        let receiver = f64::from_bits(crate::value::js_nanbox_pointer(obj as i64).to_bits());
        return Some(crate::closure::reify_function_method_value(
            receiver, method,
        ));
    }
    None
}

/// Whether [`closure_dynamic_prop_by_key`]'s miss on `obj` for `key` was the
/// whole `[[Get]]`, so its `undefined` is the answer: `obj` is a plain
/// (non-class) function and `key` is not a name the by-name tail
/// (`get_field_by_name_object_tail_with_kind`) synthesizes for functions
/// after running that same Get (the `caller`/`arguments` poison pill, the
/// lazy `prototype`, the inherited `constructor`, `length`, `name`). For
/// every other key the tail only repeats the Get: the own lookup, the
/// `%Function.prototype%` walk, and any own getter a second time.
///
/// # Safety
/// `key` is null or a live string header.
pub(crate) unsafe fn closure_get_is_complete(obj: usize, key: *const crate::StringHeader) -> bool {
    if key.is_null() || !crate::closure::is_closure_ptr(obj) {
        return false;
    }
    if crate::closure::shape::is_class_info((*(obj as *const crate::closure::ClosureHeader)).info) {
        return false;
    }
    let bytes = std::slice::from_raw_parts(
        (key as *const u8).add(std::mem::size_of::<crate::StringHeader>()),
        (*key).byte_len as usize,
    );
    !matches!(
        bytes,
        b"caller" | b"arguments" | b"prototype" | b"constructor" | b"length" | b"name"
    )
}

/// The inherited `%Function.prototype%` methods a read off a function value
/// resolves on its actual [[Prototype]] (`reify_function_method_value`).
/// Every other inherited member (`toString`, `isPrototypeOf`, ...) is the
/// prototype's own value, read like any property.
pub(crate) fn reified_function_method_name(name: &str) -> Option<&'static [u8]> {
    match name {
        "bind" => Some(b"bind"),
        "call" => Some(b"call"),
        "apply" => Some(b"apply"),
        _ => None,
    }
}

pub(crate) unsafe fn native_module_own_field_by_key(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<JSValue> {
    if key.is_null() {
        return None;
    }
    let key_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    let key_len = (*key).byte_len as usize;
    let target = std::slice::from_raw_parts(key_ptr, key_len);
    if target == b"__module__" {
        return None;
    }
    let keys_view = crate::object::object_keys(obj);
    let keys = keys_view.arr();
    if keys.is_null() {
        return None;
    }
    let key_count = keys_view.count();
    let (slots, slot_len) = keys_view.dense_slots();
    for i in 0..key_count.min(slot_len as u32) {
        let stored = crate::JSValue::from_bits((*slots.add(i as usize)).to_bits());
        let mut sso_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        if crate::string::js_string_key_bytes(stored, &mut sso_buf) == Some(target) {
            return Some(super::accessors::object_key_field_at_with_keys(
                obj,
                keys,
                i,
                crate::object::object_live_slot_count(obj),
            ));
        }
    }
    None
}

// ─── #5054: wide-object key index ─────────────────────────────────────────────
// A `{}`-born object grown to thousands of dynamic properties pays a linear
// keys_array scan per `obj[key]` read once the 1024-entry FIELD_CACHE can't
// hold its key set — O(N) per read, quadratic for read-everything loops. For
// keys arrays past this threshold, build a key→index map once and validate
// every hit against the actual slot (same trust model as FIELD_CACHE: a
// reused keys-array address or a mutated slot fails validation and drops the
// index). Misses still fall through to the linear scan — the index is an
// accelerator, never authoritative — and a scan hit back-fills the map so
// interleaved appends stay amortized O(1).
pub(crate) const WIDE_KEY_INDEX_MIN_KEYS: usize = 257;

// #6759 C1: the wide-object key index folded into the shape records
// (`object::shapes`, keyed on keys_array identity, unbounded — the old
// 4-entry LRU thrashed past 4 wide shapes). These shims keep the
// historical entry points.

/// Probe the shape record for `key_bytes`; slot is content-revalidated.
/// `None` falls back to the caller's linear scan (accelerator, never
/// authoritative).
pub(crate) unsafe fn wide_key_index_lookup(
    _keys_id: usize,
    key_bytes: &[u8],
    _key: *const crate::StringHeader,
    keys: crate::object::ObjectKeys,
    key_count: usize,
) -> Option<u32> {
    let h = crate::object::key_bytes_hash(key_bytes.as_ptr(), key_bytes.len());
    crate::object::shapes::shape_slot_lookup(keys, key_bytes, h, key_count as u32, true)
}

/// Back-fill a linear-scan hit into the shape record (no-op when the keys
/// array has no shape entry yet).
pub(crate) fn wide_key_index_note_hit(keys_id: usize, key_bytes: &[u8], index: u32) {
    let h = crate::object::key_bytes_hash(key_bytes.as_ptr(), key_bytes.len());
    crate::object::shapes::shape_note_hit(keys_id as *const crate::array::ArrayHeader, h, index);
}

#[cfg(test)]
mod evaluation_accessor_tests;

#[cfg(test)]
mod error_proxy_prototype_tests;

#[cfg(test)]
mod function_presence_tests;
