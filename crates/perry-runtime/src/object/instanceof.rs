//! `instanceof` evaluation: `js_instanceof` and the dynamic
//! (runtime-class-ref) form `js_instanceof_dynamic`.
//!
//! Split out of `object.rs` (issue #1103). Pure relocation.

use super::*;

// Keep in sync with perry-codegen/src/expr/instance_misc1.rs.
const CLASS_ID_EVENT_EMITTER: u32 = 0xFFFF0076;
const CLASS_ID_EVENT_EMITTER_ASYNC_RESOURCE: u32 = 0xFFFF0077;
const CLASS_ID_ASYNC_LOCAL_STORAGE: u32 = 0xFFFF0078;
const CLASS_ID_ASYNC_RESOURCE: u32 = 0xFFFF0079;
const CLASS_ID_PROMISE: u32 = 0xFFFF0027;
const CLASS_ID_NET_SOCKET: u32 = 0xFFFF00B4;
const CLASS_ID_CRYPTO: u32 = 0xFFFF00C0;
const CLASS_ID_SUBTLE_CRYPTO: u32 = 0xFFFF00C1;
const CLASS_ID_CRYPTO_KEY: u32 = 0xFFFF00C2;
/// `value instanceof Function` reserved id (see `js_instanceof`).
const CLASS_ID_FUNCTION: u32 = 0xFFFF00F0;
const CLASS_ID_URL: u32 = 0xFFFF0063;

#[cfg(test)]
mod builtin_prototype_tests;
mod dynamic_dispatch;
mod proxy_lhs;
mod proxy_rhs;
pub(crate) mod shape_ancestry;
mod static_dispatch;

pub use dynamic_dispatch::js_instanceof_dynamic;
pub use static_dispatch::js_instanceof;

/// Whether `value` is callable — the predicate behind `x instanceof Function`
/// and `Function[Symbol.hasInstance]`. Covers every Perry function
/// representation: heap closures (declarations / expressions / arrows /
/// methods / bound functions / built-in constructors, all carrying
/// `CLOSURE_MAGIC`) and small native function handles.
#[inline]
pub(crate) fn value_is_callable(value: f64) -> bool {
    if crate::value::is_js_handle(value) && crate::value::js_handle_is_function(value) {
        return true;
    }
    // Constructor function objects carry a callable header. Non-pointer
    // class-reference dispatch admits only flagged prototype references;
    // an INT32 numeric word is never a constructor.
    let jv = crate::JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return class_ref_id(value).is_some();
    }
    crate::value::addr_class::pointer_value_header(jv.bits())
        .is_some_and(|header| perry_abi::gc_header_word_is_callable(header.kind_facts_word()))
}

fn small_native_handle_id(value: f64) -> Option<i64> {
    use crate::value::addr_class;
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) == crate::value::HANDLE_TAG {
        let raw = (bits & crate::value::POINTER_MASK) as i64;
        if addr_class::is_small_handle(raw as usize) {
            return Some(raw);
        }
    }
    None
}

/// OrdinaryHasInstance step 3 (ECMA-262 7.3.21) for the `instanceof` entry
/// points: "If Type(O) is not Object, return false." Checked AFTER a
/// user-defined `@@hasInstance` has had its turn (that hook may legitimately
/// answer `true` for a primitive) and BEFORE any native brand probe.
///
/// #11261: a plain number must never reach a native probe, which would decode it as a
/// handle id: `3 instanceof EventEmitter` would answer `true` whenever a live emitter holds
/// handle id 3 (the perry-stdlib-bundled emitter mints ids from 1, the shared FFI pool).
///
/// Decided from the tag alone, without dereferencing: `undefined`, `null`,
/// booleans, strings (heap and inline), bigints, INT32 numbers that are not
/// registered class references (a class ref is a callable constructor), and
/// IEEE doubles. The raw-bitcast band (top 16 bits zero, non-zero bits) is
/// deliberately NOT classified here: legacy raw heap pointers share it with
/// subnormal numbers, so downstream address probes verify ownership. Native
/// handles require POINTER_TAG and never decode subnormal numbers. Symbols are POINTER-tagged heap cells; classifying them needs a
/// registry lookup that would tax every object operand, and no native probe
/// matches a symbol cell, so they are left to the existing paths.
#[inline]
fn instanceof_lhs_is_primitive(value: f64) -> bool {
    let bits = value.to_bits();
    let jv = crate::JSValue::from_bits(bits);
    if jv.is_number() {
        return true;
    }
    jv.is_undefined()
        || jv.is_null()
        || jv.is_bool()
        || jv.is_any_string()
        || jv.is_bigint()
        // A runtime-internal word that names no class is no object: the walk
        // answers false for it and never reads it as an address.
        || (bits & crate::value::TAG_MASK == crate::value::INTERNAL_WORD_TAG
            && class_ref_id(value).is_none())
}

/// Candidate heap address of an `instanceof` operand; 0 for every primitive.
/// #10479: not every tag band `>= 0x7FF8` is a pointer: a 1-5 byte inline string (or an
/// INT32 class ref) would reach `object_static_prototype` as a garbage address.
#[inline]
fn value_addr(value: f64) -> usize {
    crate::value::addr_class::object_ref_addr(value)
}

fn recorded_prototype_instanceof_builtin(
    value: &crate::gc::RuntimeHandle<'_>,
    binding: Option<&'static str>,
    constructor: Option<&crate::gc::RuntimeHandle<'_>>,
) -> Option<bool> {
    let addr = value_addr(value.get_nanbox_f64());
    if addr == 0 || !super::prototype_chain::has_recorded_prototype(addr) {
        return None;
    }
    prototype_instanceof_builtin(value, binding, constructor)
}

/// OrdinaryHasInstance(C, value) by C.prototype. The dynamic entry passes C
/// itself (`constructor`): it never reads a global binding, so an alias of a
/// builtin answers by that builtin even after `globalThis.<Name>` was replaced.
/// Only a static program site `x instanceof Name` (compiled to a class id)
/// names the global `binding`; that read is the program site's.
fn prototype_instanceof_builtin(
    value: &crate::gc::RuntimeHandle<'_>,
    binding: Option<&'static str>,
    constructor: Option<&crate::gc::RuntimeHandle<'_>>,
) -> Option<bool> {
    if let Some(constructor) = constructor {
        return Some(ordinary_has_instance_prototype_walk_rooted(
            value,
            constructor,
        ));
    }
    let name = binding?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(crate::object::js_get_global_this_builtin_value(
        name.as_ptr(),
        name.len(),
    ));
    if !value_is_callable(constructor.get_nanbox_f64()) {
        return None;
    }
    Some(ordinary_has_instance_prototype_walk_rooted(
        value,
        &constructor,
    ))
}

fn is_native_module_namespace_value(value: f64, expected: &str) -> bool {
    let jv = crate::JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let obj = jv.as_pointer::<ObjectHeader>();
    // #10556: a native `new EventEmitter()` is a POINTER_TAG registry handle
    // (`0x38000`), and `x instanceof EventEmitter` asks this probe first — the
    // null check alone let it read `class_id` out of unmapped low memory.
    let is_object = unsafe { crate::value::addr_class::try_read_gc_header(obj as usize) }
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type));
    if !is_object {
        return false;
    }
    unsafe {
        (*obj).class_id == crate::object::native_module::NATIVE_MODULE_CLASS_ID
            && crate::object::native_module::read_native_module_name(obj)
                .is_some_and(|name| name == expected)
    }
}

/// Runtime class id for a globalThis built-in constructor *name*.
///
/// Reference-type global constructors used as runtime values (e.g.
/// `Function.prototype[Symbol.hasInstance].call(Map, m)`, or a dynamic
/// `x instanceof ctorVar`). These mirror the synthetic ids the compile-time
/// `instanceof` operator emits — see perry-codegen/src/expr/instance_misc1.rs
/// — which `js_instanceof` resolves via the per-type registries (#3662).
/// `Array`/`Object`/`Date` carry their own coercion thunks rather than the
/// shared noop thunk; #4102 added those thunks to the
/// `identify_global_builtin_constructor` allow-list so the dynamic /
/// reflective path resolves them just like the literal-RHS operator does at
/// compile time. Also consulted by `js_register_class_parent_dynamic` so a
/// user `class X extends Event` registers the `X → Event` chain edge.
/// Returns 0 for names without a runtime class id.
pub(crate) fn global_builtin_constructor_class_id(name: &str) -> u32 {
    match name {
        // Shared-body declaration identities use this same mapping; the
        // separate writable-name/global-object recovery ladder is gone.
        "ReadableStream" => 0xFFFF0060,
        "WritableStream" => 0xFFFF0061,
        "TransformStream" => 0xFFFF0062,
        "Response" => 0xFFFF0028,
        "Request" => 0xFFFF0029,
        "Headers" => 0xFFFF002A,
        "Blob" => 0xFFFF0026,
        "File" => 0xFFFF002F,
        "Map" => 0xFFFF0022,
        "Set" => 0xFFFF0023,
        // #5834: kept in sync with the reserved ids in
        // perry-codegen/src/expr/instance_misc1.rs so a dynamic
        // `x instanceof ctorVar` (ctorVar holding WeakMap/WeakSet) resolves
        // through the same runtime probe as the compile-time-literal form.
        "WeakMap" => 0xFFFF002C,
        "WeakSet" => 0xFFFF002D,
        "WeakRef" => crate::weakref::CLASS_ID_WEAKREF,
        "FinalizationRegistry" => crate::weakref::CLASS_ID_FINALIZATION_REGISTRY,
        "RegExp" => 0xFFFF0021,
        "ArrayBuffer" => 0xFFFF0025,
        "SharedArrayBuffer" => 0xFFFF002E,
        "DataView" => 0xFFFF002B,
        "Array" => 0xFFFF0024,
        "Object" => 0xFFFF0050,
        "Function" => CLASS_ID_FUNCTION,
        "Number" => 0xFFFF00D0,
        "String" => 0xFFFF00D1,
        "Boolean" => 0xFFFF00D2,
        "BigInt" => 0xFFFF00D3,
        "Symbol" => 0xFFFF00D4,
        "Date" => 0xFFFF0020,
        "URL" => CLASS_ID_URL,
        "Error" => crate::error::CLASS_ID_ERROR,
        "TypeError" => crate::error::CLASS_ID_TYPE_ERROR,
        "RangeError" => crate::error::CLASS_ID_RANGE_ERROR,
        "ReferenceError" => crate::error::CLASS_ID_REFERENCE_ERROR,
        "SyntaxError" => crate::error::CLASS_ID_SYNTAX_ERROR,
        "EvalError" => crate::error::CLASS_ID_EVAL_ERROR,
        "URIError" => crate::error::CLASS_ID_URI_ERROR,
        "AggregateError" => crate::error::CLASS_ID_AGGREGATE_ERROR,
        "Promise" => CLASS_ID_PROMISE,
        "Navigator" => crate::navigator::NAVIGATOR_CLASS_ID,
        "TextEncoderStream" => crate::object::CLASS_ID_TEXT_ENCODER_STREAM,
        "TextDecoderStream" => crate::object::CLASS_ID_TEXT_DECODER_STREAM,
        "CompressionStream" => crate::object::CLASS_ID_COMPRESSION_STREAM,
        "DecompressionStream" => crate::object::CLASS_ID_DECOMPRESSION_STREAM,
        "Event" => crate::event_target::CLASS_ID_EVENT,
        "CustomEvent" => crate::event_target::CLASS_ID_CUSTOM_EVENT,
        "DOMException" => crate::event_target::CLASS_ID_DOM_EXCEPTION,
        // #6301: the `X → EventTarget` edge is what makes a user
        // `class Bus extends EventTarget {}` instance resolve the inherited
        // `addEventListener`/`removeEventListener`/`dispatchEvent` surface
        // (see `event_target::class_chain_is_event_target`). Without an id
        // here `js_register_class_parent_dynamic` left the subclass
        // parentless and it inherited nothing.
        "EventTarget" => crate::event_target::CLASS_ID_EVENT_TARGET,
        // TypedArray constructors used as runtime *values* (a dynamic
        // `x instanceof TA` where `TA` is a variable — e.g. test262's
        // `testWithTypedArrayConstructors`). Mirrors the per-kind synthetic
        // ids the compile-time `instanceof Float64Array` operator resolves.
        "Int8Array" | "Uint8Array" | "Uint8ClampedArray" | "Int16Array" | "Uint16Array"
        | "Int32Array" | "Uint32Array" | "Float16Array" | "Float32Array" | "Float64Array"
        | "BigInt64Array" | "BigUint64Array" => crate::typedarray_hook_slots::kind_for_name(name)
            .map(crate::typedarray_hook_slots::class_id_for_kind)
            .unwrap_or(0),
        _ => 0,
    }
}

#[inline]
fn js_instanceof_dynamic_tail<const OPERATOR: bool>(value: f64, type_ref: f64) -> f64 {
    use crate::value::TAG_FALSE;
    if is_callable_function_value(type_ref) {
        return f64::from_bits(if ordinary_has_instance_prototype_walk(value, type_ref) {
            crate::value::TAG_TRUE
        } else {
            TAG_FALSE
        });
    }
    // #2909: nothing recognized the RHS as a constructor/class. Per the
    // ECMAScript `InstanceofOperator`, the right operand must be an object
    // (and ultimately callable / have a `Symbol.hasInstance`); a primitive
    // or non-callable RHS is a `TypeError`, not a silent `false`. Match
    // Node's two distinct messages:
    //   - primitive RHS (number/string/bool/null/undefined/bigint/symbol):
    //       "Right-hand side of 'instanceof' is not an object"
    //   - object-but-non-callable RHS ({}, [], Map, …):
    //       "Right-hand side of 'instanceof' is not callable"
    // (Callable RHS values never reach here — they resolve to a synthetic
    // class id above — so we don't need to model the arrow-`.prototype`
    // case at this site.)
    //
    // #3662: `OrdinaryHasInstance` (the `@@hasInstance` reflective path) wants
    // `false` here, not a `TypeError`. Only the operator throws.
    if !OPERATOR {
        return f64::from_bits(TAG_FALSE);
    }
    throw_invalid_instanceof_rhs(type_ref)
}

/// Spec `OrdinaryHasInstance(C, O)` prototype-chain walk (ECMA-262 7.3.20 steps
/// 4-7): `P = Get(C, "prototype")`; walk `O`'s `[[Prototype]]` chain and return
/// `true` iff some link is identical to `P`. Used as a fallback for the
/// synthetic class-id shortcut, which is stamped at construction and misses a
/// prototype installed via `Fn.prototype = Object.create(Base.prototype)`.
pub(crate) fn ordinary_has_instance_prototype_walk(value: f64, type_ref: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let type_ref = scope.root_nanbox_f64(type_ref);
    ordinary_has_instance_prototype_walk_rooted(&value, &type_ref)
}

fn ordinary_has_instance_prototype_walk_rooted(
    value: &crate::gc::RuntimeHandle<'_>,
    type_ref: &crate::gc::RuntimeHandle<'_>,
) -> bool {
    // OrdinaryHasInstance(C, O) step 3 (ECMA-262 7.3.21): "If Type(O) is not
    // Object, return false." A primitive left operand is never `instanceof`
    // anything, so guard it here BEFORE the `js_object_get_prototype_of(value)`
    // walk below. Routing a primitive into that walk is wrong two ways:
    //   * `null`/`undefined` THROW `TypeError: Cannot convert undefined or null
    //     to object` (#6587: find-my-way@9's `FindMyWay(opts)` is called without
    //     `new`, so its `Router` body evaluates `this instanceof Router` with
    //     `this === undefined` — a function-value RHS routes through
    //     `js_instanceof_dynamic`'s synthetic-class-id tail into this walk, and
    //     the unguarded getPrototypeOf aborted module init before any route was
    //     registered);
    //   * a heap-allocated string/bigint/symbol gets ToObject-wrapped by
    //     getPrototypeOf, so the walk climbs the wrapper chain and can spuriously
    //     match (`Symbol() instanceof Object` wrongly returned `true`).
    // Every tag below is checked without dereferencing. Real f64 numbers share
    // tag-space with legacy raw heap pointers (a bare `is_number()` would
    // misclassify a raw-bitcast object), so a number is only rejected when it
    // does not decode as an object address. They are NOT all answered by
    // earlier fast paths: a dynamic `1.5 instanceof Number` / `instanceof
    // Object` reached this walk, ToObject-wrapped the number and matched.
    let scope = crate::gc::RuntimeHandleScope::new();
    if is_primitive_operand(value.get_nanbox_f64()) {
        return false;
    }
    let target = constructor_prototype(&scope, type_ref);
    prototype_chain_has(value, &target)
}

/// OrdinaryHasInstance steps 4-5: `C.prototype`, a TypeError unless an Object.
#[inline(always)]
fn constructor_prototype<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    type_ref: &crate::gc::RuntimeHandle<'_>,
) -> crate::gc::RuntimeHandle<'s> {
    let target = read_constructor_prototype(scope, type_ref);
    if proto_identity_addr(target.get_nanbox_f64()) == 0 {
        // OrdinaryHasInstance step 5: "If P is not an Object, throw a
        // TypeError" (the left operand is an object here, step 3 above).
        throw_non_object_prototype(target.get_nanbox_f64());
    }
    target
}

/// OrdinaryHasInstance step 4: `C.prototype`, whatever it is.
#[inline(always)]
fn read_constructor_prototype<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    type_ref: &crate::gc::RuntimeHandle<'_>,
) -> crate::gc::RuntimeHandle<'s> {
    // P = type_ref.prototype (the constructor's `.prototype` data property).
    let proto = unsafe {
        crate::value::js_dynamic_object_get_property(
            type_ref.get_nanbox_f64(),
            b"prototype".as_ptr() as *const i8,
            9,
        )
    };
    let target = scope.root_nanbox_f64(proto);
    if proto_identity_addr(target.get_nanbox_f64()) == 0 {
        // A function whose `.prototype` was never materialized (a fresh
        // `function F(){}` that has not been constructed or read through the
        // materializing path) answers undefined to the dynamic read; its real
        // `.prototype` is the object the materializing read creates.
        let materialized =
            crate::object::js_function_prototype_value_for_read(type_ref.get_nanbox_f64());
        if proto_identity_addr(materialized) != 0 {
            target.set_nanbox_f64(materialized);
        }
    }
    target
}

/// Whether `value` is a primitive, or a runtime-internal word: neither has a
/// prototype chain to walk. Reads tags and one header; nothing collects.
fn is_primitive_operand(value: f64) -> bool {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    jv.is_null()
        || jv.is_undefined()
        || jv.is_bool()
        || jv.is_any_string()
        || jv.is_bigint()
        || value.to_bits() & crate::value::TAG_MASK == crate::value::INTERNAL_WORD_TAG
        || (jv.is_number() && value_addr(value) == 0)
        || unsafe { crate::symbol::js_is_symbol(value) != 0 }
}

/// `Object.prototype.isPrototypeOf` (ECMA-262 20.1.3.3): whether `prototype`
/// is a link of `value`'s `[[Prototype]]` chain. A Proxy on the chain runs its
/// `getPrototypeOf` trap.
pub(crate) fn js_object_is_prototype_of_value(prototype: f64, value: f64) -> bool {
    if is_primitive_operand(value) || is_primitive_operand(prototype) {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_f64(prototype);
    let value = scope.root_nanbox_f64(value);
    prototype_chain_has(&value, &prototype)
}

/// Whether the object `target` is a link of the object `value`'s
/// `[[Prototype]]` chain, `value` itself excluded.
fn prototype_chain_has(
    value: &crate::gc::RuntimeHandle<'_>,
    target: &crate::gc::RuntimeHandle<'_>,
) -> bool {
    unsafe extern "C" {
        fn js_object_get_prototype_of(obj_value: f64) -> f64;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    // A live shape's terminal link is already the complete chain. Read the
    // actual RHS prototype first, then compare DEFAULT against the realm's
    // immutable Object.prototype; NULL has no links. Physical/class links
    // still use the collecting walk below.
    if let Some(matches) =
        terminal_prototype_matches(value.get_nanbox_f64(), target.get_nanbox_f64())
    {
        return matches;
    }
    // Walk `value`'s real [[Prototype]] chain looking for identity with P.
    let cur = scope.root_nanbox_f64(unsafe { js_object_get_prototype_of(value.get_nanbox_f64()) });
    // `js_object_get_prototype_of` answers the receiver itself for a value it
    // cannot place on a chain (a native stream wrapper, a registry-backed
    // object): a self link, which a real chain never has. Following it spun
    // to the depth cap on every check -- 100k prototype lookups, ~100 ms per
    // `stream instanceof Error`. A self link, or any cycle, ends the chain.
    // Brent's cycle test keeps one rooted "tortoise" that is re-seated at
    // each power of two; comparing identities (not addresses held across a
    // call) stays correct when a collection moves the objects.
    // A Proxy's trap can answer otherwise the next time, so a link through one
    // closes no cycle: the test starts again there, and as in V8 an endless
    // chain of them throws.
    const MAX_PROXIES: usize = 100 * 1024;
    let mut proxies = 0usize;
    let tortoise = scope.root_nanbox_f64(value.get_nanbox_f64());
    let mut power = 1usize;
    let mut lap = 0usize;
    let mut depth = 0usize;
    while depth < 100_000 {
        // Identity/tag tests do not collect. These snapshots end at the
        // getPrototypeOf call below; the next iteration refreshes both roots.
        let current = cur.get_nanbox_f64();
        if crate::value::JSValue::from_bits(current.to_bits()).is_null() {
            return false;
        }
        let cur_addr = proto_identity_addr(current);
        if cur_addr == 0 {
            return false;
        }
        let target_value = target.get_nanbox_f64();
        if cur_addr == proto_identity_addr(target_value) {
            return true;
        }
        if let Some(matches) = terminal_prototype_matches(current, target_value) {
            return matches;
        }
        let through_proxy = crate::proxy_hooks::proxy_is_proxy(current) != 0;
        if through_proxy {
            proxies += 1;
            if proxies >= MAX_PROXIES {
                let message = "Maximum call stack size exceeded";
                let message =
                    crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
                crate::exception::throw_core(crate::error::CoreError::range_error(message));
            }
            tortoise.set_nanbox_f64(f64::from_bits(crate::value::TAG_NULL));
            (power, lap, depth) = (1, 0, 0);
        }
        // Revisiting the tortoise closes a cycle (its first stop is `value`
        // itself, so a self link is caught on the first hop).
        else if cur_addr == proto_identity_addr(tortoise.get_nanbox_f64()) {
            return false;
        }
        if lap == power {
            tortoise.set_nanbox_f64(current);
            power <<= 1;
            lap = 0;
        }
        let next = unsafe { js_object_get_prototype_of(current) };
        lap += 1;
        // `current` may have moved during the call; the roots are current.
        if !through_proxy && proto_identity_addr(next) == proto_identity_addr(cur.get_nanbox_f64())
        {
            return false;
        }
        cur.set_nanbox_f64(next);
        depth += 1;
    }
    false
}

/// Complete, callback-free answers from a terminal live shape. The target is
/// the evaluated RHS prototype, never recovered from a writable global name.
#[inline]
fn terminal_prototype_matches(value: f64, target: f64) -> Option<bool> {
    terminal_prototype_matches_id(terminal_prototype_id(value)?, target, value)
}

/// The same comparison when the caller already proved the terminal identity
/// and nothing since that proof can allocate or run JavaScript.
#[inline]
fn terminal_prototype_matches_id(identity: u64, target: f64, value: f64) -> Option<bool> {
    match identity {
        crate::object::shapes::PROTO_ID_NULL => Some(false),
        crate::object::shapes::PROTO_ID_DEFAULT => {
            let object_prototype = crate::object::prototype_chain::realm_default_prototype_addr(
                proto_identity_addr(value),
            );
            (object_prototype != 0).then(|| proto_identity_addr(target) == object_prototype)
        }
        _ => unreachable!(),
    }
}

/// The live ordinary shape's complete terminal link. Exotic receivers and
/// class/native namespace objects still need their representation's dispatch.
#[inline]
fn terminal_prototype_id(value: f64) -> Option<u64> {
    let addr = value_addr(value);
    if !unsafe { crate::value::addr_class::try_read_gc_header(addr) }
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
    {
        return None;
    }
    let record =
        unsafe { crate::object::shapes::object_shape_record(addr as *const ObjectHeader) }?;
    use crate::object::shapes::{PROTO_ID_DEFAULT, PROTO_ID_NULL, ShapeObjectKind};
    let proto_id = record.proto_id();
    if !matches!(proto_id, PROTO_ID_DEFAULT | PROTO_ID_NULL) {
        return None;
    }
    if !matches!(
        record.object_kind(),
        ShapeObjectKind::Ordinary | ShapeObjectKind::OrdinaryUnmarked
    ) || record.weak_collection_brand().is_some()
    {
        return None;
    }
    Some(proto_id)
}

/// Whether `value` is an ordinary object without the property `key`, its own or
/// inherited from Object.prototype. `false` decides nothing.
pub(crate) fn plain_object_lacks(value: f64, key: &[u8]) -> bool {
    let lacks = |addr: usize| unsafe {
        let keys = crate::object::object_keys(addr as *const ObjectHeader);
        keys.arr().is_null()
            || crate::object::keys_find_property_slot_by_bytes(keys, keys.count(), key).is_none()
    };
    let Some(proto_id) = terminal_prototype_id(value) else {
        return false;
    };
    let addr = value_addr(value);
    if !lacks(addr) || super::native_this_alias::alias_handle_for_object(value).is_some() {
        return false;
    }
    if proto_id == crate::object::shapes::PROTO_ID_NULL {
        return true;
    }
    let object_prototype = crate::object::prototype_chain::realm_default_prototype_addr(addr);
    object_prototype != 0 && lacks(object_prototype)
}

/// Normalize a value to its heap-pointer address for prototype identity
/// comparison — a NaN-boxed `POINTER_TAG` value or a raw heap pointer both
/// resolve to their address; any non-pointer yields 0.
fn proto_identity_addr(v: f64) -> usize {
    let bits = v.to_bits();
    let top16 = bits >> 48;
    if top16 == 0x7FFD {
        (bits & crate::value::POINTER_MASK) as usize
    } else {
        0
    }
}

/// OrdinaryHasInstance step 5, with V8's message:
/// `Function has non-object prototype '<P>' in instanceof check`.
#[cold]
fn throw_non_object_prototype(proto: f64) -> ! {
    let jv = crate::JSValue::from_bits(proto.to_bits());
    let shown = if jv.is_undefined() {
        "undefined".to_string()
    } else if jv.is_null() {
        "null".to_string()
    } else if jv.is_bool() {
        (proto.to_bits() == crate::value::TAG_TRUE).to_string()
    } else if jv.is_number() {
        if proto.is_nan() {
            "NaN".to_string()
        } else if proto.is_infinite() {
            if proto > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
        } else {
            proto.to_string()
        }
    } else {
        // A string, bigint or symbol: the TypeError is what the spec requires;
        // the message names the kind instead of quoting it.
        "[primitive]".to_string()
    };
    let message = format!("Function has non-object prototype '{shown}' in instanceof check");
    throw_type_error(message.as_bytes())
}

#[cold]
fn throw_invalid_instanceof_rhs(type_ref: f64) -> ! {
    if rhs_is_object_value(type_ref) {
        throw_type_error(b"Right-hand side of 'instanceof' is not callable");
    }
    throw_type_error(b"Right-hand side of 'instanceof' is not an object");
}

/// `%Function.prototype% [ @@hasInstance ]` (#3662). Spec: return
/// `OrdinaryHasInstance(this, V)`. Unlike the `instanceof` *operator* — which
/// throws a `TypeError` on a non-callable right-hand side — `OrdinaryHasInstance`
/// returns `false` when `this` is not callable, so `Function.prototype[Symbol
/// .hasInstance].call(undefined, {})` is `false` (not a throw). Installed on
/// `Function.prototype` under the `@@hasInstance` key; the receiver flows in
/// as the `this` argument supplied by the `.call`/member dispatch.
pub(crate) extern "C" fn function_prototype_has_instance_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let constructor = f64::from_bits(this.bits());
    let result = ordinary_has_instance(constructor, value);
    f64::from_bits(if result {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}

/// `OrdinaryHasInstance(C, O)` without the throwing semantics of the operator:
/// a non-callable `C` (or one whose constructor identity Perry cannot resolve)
/// yields `false` rather than a `TypeError`. Delegates to the operator's full
/// constructor-resolution path (`instanceof_dynamic`), which asks no
/// `@@hasInstance` of `C` in this form and does not throw for an unresolved
/// RHS, so every constructor shape the
/// operator understands (class objects, bound natives like `Array`/`Map`,
/// INT32 class-refs, synthetic function class ids, …) resolves identically.
fn ordinary_has_instance(constructor: f64, value: f64) -> bool {
    // The inherited Function.prototype hook must perform OrdinaryHasInstance
    // on the proxy itself, without consulting @@hasInstance a second time.
    if crate::proxy_hooks::proxy_is_proxy(constructor) != 0 {
        return proxy_rhs::ordinary_proxy_has_instance(constructor, value);
    }
    ordinary_dispatch(value, constructor).to_bits() == crate::value::TAG_TRUE
}

/// OrdinaryHasInstance of a constructor that is no Proxy: the operator's own
/// dispatch with no `@@hasInstance` asked.
#[inline(never)]
fn ordinary_dispatch(value: f64, constructor: f64) -> f64 {
    dynamic_dispatch::instanceof_dynamic::<false>(value, constructor)
}

/// Whether `value` is a (non-callable) object for the purposes of the
/// `instanceof` RHS check: any heap pointer (plain object, array, Map, Set,
/// Date, RegExp, Buffer/typed-array, etc.). Primitives — including `null`,
/// `undefined`, numbers, strings, booleans, bigints — are not objects.
fn rhs_is_object_value(value: f64) -> bool {
    let bits = value.to_bits();
    let jsval = crate::JSValue::from_bits(bits);

    if jsval.is_null()
        || jsval.is_undefined()
        || jsval.is_bool()
        || jsval.is_any_string()
        || jsval.is_bigint()
    {
        return false;
    }
    if jsval.is_reference() {
        let ptr = jsval.reference_payload();
        // Symbols are primitives; small registry handles aren't real objects
        // here either, but they're still object-typed in JS (`typeof` is
        // "object"), so a "not callable" message is the right one for them.
        if crate::value::addr_class::is_above_handle_band(ptr)
            && crate::symbol::is_registered_symbol(ptr)
        {
            return false;
        }
        return true;
    }
    // A word whose top 16 bits are clear is a Number (a denormal, or +0),
    // not a raw object pointer.
    false
}

#[cold]
fn throw_type_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// Outcome of consulting an own `@@hasInstance` on the `instanceof` RHS.
enum HasInstanceOutcome {
    /// The own `@@hasInstance` was callable; this is the NaN-boxed boolean it
    /// produced (already `ToBoolean`-normalized).
    Result(f64),
    /// No usable own `@@hasInstance` — the property held `undefined`/`null`, so
    /// fall through to the ordinary `instanceof` algorithm.
    Fallthrough,
}

/// C's `@@hasInstance`: the value already resolved by the caller, or read
/// here from C with the given `@@hasInstance` key.
#[derive(Clone, Copy)]
enum OwnHook {
    Value(f64),
    Read(f64),
}

/// Spec `InstanceofOperator` / `GetMethod(C, @@hasInstance)`: a `null`/`undefined`
/// value means "no hook" (→ ordinary `instanceof`), but a present **non-callable**
/// value is a `TypeError` rather than a silent fall-through. `hook` is the
/// `@@hasInstance` value of `target` (C), or the key to read it with; a read
/// runs a getter that can collect, so both operands are rooted across it and
/// written back refreshed. A callable hook runs as `Call(cb, C, « value »)`:
/// C is its receiver.
///
/// `Function.prototype[@@hasInstance]` (the intrinsic default, reached through
/// a linked chain or copied onto C) answers `OrdinaryHasInstance(C, value)`,
/// which is the ordinary dispatch the caller continues with, so it falls
/// through. It is recognized by its code, the function's identity: comparing
/// value bits against a fresh read of `Function.prototype`'s slot misses it
/// whenever that read allocates and the collector moves `cb` first, and the
/// thunk run with C would re-enter this same dispatch.
///
/// Out of line and cold: a hook is the rare case, and its handle scope and
/// calls stay out of the ordinary dispatch's frame.
#[cold]
#[inline(never)]
fn dispatch_own_has_instance(
    hook: OwnHook,
    target: &mut f64,
    value: &mut f64,
) -> HasInstanceOutcome {
    let cb = match hook {
        OwnHook::Value(cb) => cb,
        OwnHook::Read(key) => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let lhs = scope.root_nanbox_f64(*value);
            let rhs = scope.root_nanbox_f64(*target);
            let cb =
                unsafe { crate::symbol::js_object_get_symbol_property(rhs.get_nanbox_f64(), key) };
            *value = lhs.get_nanbox_f64();
            *target = rhs.get_nanbox_f64();
            cb
        }
    };
    let (target, value) = (*target, *value);
    let jv = crate::JSValue::from_bits(cb.to_bits());
    if jv.is_undefined() || jv.is_null() {
        return HasInstanceOutcome::Fallthrough;
    }
    if !value_is_callable(cb) {
        throw_type_error(b"Symbol(Symbol.hasInstance) is not a function");
    }
    if is_intrinsic_has_instance(cb) {
        return HasInstanceOutcome::Fallthrough;
    }
    let args = [value];
    let r = unsafe {
        crate::closure::js_native_call_value(
            cb,
            crate::closure::JsThis::from_f64(target),
            args.as_ptr(),
            1,
        )
    };
    HasInstanceOutcome::Result(if crate::value::js_is_truthy(r) != 0 {
        f64::from_bits(crate::value::TAG_TRUE)
    } else {
        f64::from_bits(crate::value::TAG_FALSE)
    })
}

/// Is `cb` the intrinsic `Function.prototype[@@hasInstance]`? Its code is
/// [`function_prototype_has_instance_thunk`]; only the runtime mints a
/// function with that code.
fn is_intrinsic_has_instance(cb: f64) -> bool {
    let jv = crate::JSValue::from_bits(cb.to_bits());
    if !jv.is_reference() {
        return false;
    }
    let addr = jv.as_pointer::<u8>() as usize;
    crate::closure::is_closure_ptr(addr)
        && unsafe { (*(addr as *const crate::closure::ClosureHeader)).code() }
            == function_prototype_has_instance_thunk as *const u8
}

fn is_event_emitter_instance_value(value: f64) -> bool {
    if is_native_module_namespace_value(value, "cluster.default")
        || crate::cluster::is_worker_instance_value(value)
    {
        return true;
    }
    // An emitter is an ordinary object (#10508); no registry id is one.
    if small_native_handle_id(value).is_some() {
        return false;
    }

    if crate::stream_hooks::is_classic_stream_instance_value(value) {
        return true;
    }
    let constructor = crate::object::bound_native_callable_export_value("events", "EventEmitter");
    ordinary_has_instance_prototype_walk(value, constructor)
}

fn is_event_emitter_async_resource_instance_value(value: f64) -> bool {
    if small_native_handle_id(value).is_some() {
        return false;
    }
    let constructor =
        crate::object::bound_native_callable_export_value("events", "EventEmitterAsyncResource");
    ordinary_has_instance_prototype_walk(value, constructor)
}

/// `x instanceof <non-constructor built-in>` — the RHS (e.g. `Math`, `JSON`,
/// `Reflect`, `Atomics`) is a namespace object with no `[[Call]]`/`[[Construct]]`,
/// so `InstanceofOperator` throws a `TypeError` ("Right-hand side ... is not
/// callable") regardless of the LHS. The codegen recognizes these statically
/// (they never map to a real class id) and calls this instead of the
/// `js_instanceof(_, 0)` fold, which would wrongly return `false`.
#[unsafe(no_mangle)]
pub extern "C" fn js_instanceof_noncallable_rhs() -> f64 {
    throw_type_error(b"Right-hand side of 'instanceof' is not callable");
}

/// Does the class-id chain starting at `start` reach `want`?
///
/// Walks two edges at every step, both bounded by the same depth budget:
///
/// * the **parent** edge (`CLASS_REGISTRY`), i.e. `extends`; and
/// * the **generic-origin** edge (#7575), i.e. "this class is
///   `monomorph`'s `Gen$num`, written by the user as `Gen`".
///
/// The second one exists because Perry monomorphizes generic classes. `new
/// Gen<number>()` stamps the instance with `Gen$num`'s id, while `x instanceof
/// Gen` resolves the RHS to the GENERIC's id — an id that is in no parent chain,
/// so the walk answered `false` for the class the user actually wrote. It is
/// checked at each hop rather than only at the start because a specialization's
/// ancestors can be specializations too.
///
/// The origin edge is NOT a parent edge: `CLASS_REGISTRY`'s chain also resolves
/// `super()` construction, static-method lookup and vtable dispatch, and
/// splicing `Gen` in between `Gen$num` and its real base would re-run the wrong
/// constructor. See `object/class_meta_registry.rs`.
#[cfg(test)]
pub(crate) fn class_chain_reaches(start: u32, want: u32) -> bool {
    if start == 0 || want == 0 {
        return false;
    }
    let mut cur = start;
    let mut depth = 0;
    loop {
        if cur == want {
            return true;
        }
        if depth > 64 {
            return false;
        }
        if let Some(gid) = crate::object::class_generic_origin(cur)
            && (gid == want || class_chain_reaches_parents_only(gid, want, depth + 1))
        {
            return true;
        }
        match get_parent_class_id(cur) {
            Some(pid) if pid != 0 && pid != cur => cur = pid,
            _ => return false,
        }
        depth += 1;
    }
}

/// The parent-only half of [`class_chain_reaches`], used to continue a walk that
/// has already stepped onto a generic origin. Separate so the two edges cannot
/// recurse into each other without bound.
#[cfg(test)]
fn class_chain_reaches_parents_only(start: u32, want: u32, depth0: usize) -> bool {
    let mut cur = start;
    let mut depth = depth0;
    while depth <= 64 {
        if cur == want {
            return true;
        }
        match get_parent_class_id(cur) {
            Some(pid) if pid != 0 && pid != cur => cur = pid,
            _ => return false,
        }
        depth += 1;
    }
    false
}

/// Ordinary subclass instances use the live shape chain before the native
/// builtin brand probes. Non-object native cells keep their brand dispatch.
fn subclass_of_builtin_reaches(value: f64, class_id: u32) -> bool {
    let jv = crate::JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let obj = jv.as_pointer::<ObjectHeader>();
    if !crate::value::addr_class::is_above_handle_band(obj as usize) {
        return false;
    }
    let gc_header =
        unsafe { (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader };
    if crate::gc_type_is_not_object!(unsafe { (*gc_header).obj_type }) {
        return false;
    }
    // Builtin native brands below still answer cells with no physical chain.
    unsafe { shape_ancestry::class_shape_reaches(obj, class_id, true) }
}

/// Check if a value is an instance of a class with the given class_id
/// Walks the inheritance chain to check parent classes
/// Returns NaN-boxed TAG_TRUE / TAG_FALSE so the result identifies as a boolean.
#[cfg(test)]
mod null_lhs_tests {
    use super::*;

    /// `OrdinaryHasInstance` with a primitive left operand must answer `false`,
    /// never throw or spuriously match. The guard is purely tag-based and
    /// short-circuits before any prototype access, so the RHS is irrelevant and
    /// no arena/runtime state is touched.
    ///
    /// * `null`/`undefined` — #6587: must not throw `Cannot convert undefined
    ///   or null to object` (find-my-way@9's `FindMyWay(opts)` called without
    ///   `new` evaluates `this instanceof Router` with `this === undefined`).
    /// * boolean / int32 / string / bigint — a primitive is never `instanceof`
    ///   anything; a string's ToObject wrapper chain must not spuriously match.
    ///
    /// (Symbols are also guarded, but constructing one needs the runtime arena,
    /// so that arm is covered by the behavioral e2e/compiled tests instead.)
    #[test]
    fn ordinary_has_instance_walk_is_false_for_primitive_lhs() {
        let cases = [
            f64::from_bits(crate::value::TAG_UNDEFINED),
            f64::from_bits(crate::value::TAG_NULL),
            f64::from_bits(crate::value::TAG_TRUE),
            f64::from_bits(crate::value::INTERNAL_WORD_TAG | 5), // an internal word
            f64::from_bits(crate::value::STRING_TAG | 0x1000),   // string tag (addr never deref'd)
            f64::from_bits(crate::value::BIGINT_TAG | 0x1000),   // bigint tag (addr never deref'd)
            // #10479: inline SSO strings ("uri", "a") and a synthetic class ref.
            f64::from_bits(crate::value::SHORT_STRING_TAG | 0x0300_0069_7275),
            f64::from_bits(crate::value::SHORT_STRING_TAG | 0x0100_0000_0061),
            f64::from_bits(crate::value::INTERNAL_WORD_TAG | 0x8000_0000),
            // Ordinary numbers: a dynamic `1.5 instanceof Number` reached the
            // walk and matched through the ToObject wrapper.
            1.5,
            -0.0,
            f64::NAN,
        ];
        for lhs in cases {
            // A dummy non-object RHS is never consulted for a non-object LHS.
            assert!(
                !ordinary_has_instance_prototype_walk(lhs, 0.0),
                "primitive LHS {:#018x} must not be instanceof anything",
                lhs.to_bits()
            );
        }
    }
}

/// A class's lifted `static [Symbol.hasInstance]` gets the left operand itself:
/// a Proxy arrives as the Proxy, through both entries.
#[cfg(test)]
mod lifted_hook_operand_tests {
    use super::*;
    use std::cell::Cell;

    const HOOKED: u32 = 61_796;

    thread_local! {
        static SEEN: Cell<u64> = const { Cell::new(0) };
    }

    extern "C" fn record_operand(value: f64) -> f64 {
        SEEN.with(|seen| seen.set(value.to_bits()));
        f64::from_bits(crate::value::TAG_TRUE)
    }

    #[test]
    fn a_lifted_hook_is_handed_the_proxy() {
        let _live = crate::gc::GcSuppressScope::new();
        crate::object::class_registry::register_class(HOOKED, 0);
        unsafe {
            crate::object::js_register_class_has_instance(
                HOOKED,
                record_operand as *const () as i64,
            );
        }
        let object =
            || crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
        let proxy = crate::proxy::js_proxy_new(object(), object());
        assert_eq!(
            js_instanceof(proxy, HOOKED).to_bits(),
            crate::value::TAG_TRUE
        );
        assert_eq!(SEEN.with(Cell::get), proxy.to_bits());

        SEEN.with(|seen| seen.set(0));
        let class = crate::object::native_module::class_constructor_ref_value(HOOKED);
        assert_eq!(
            js_instanceof_dynamic(proxy, class).to_bits(),
            crate::value::TAG_TRUE
        );
        assert_eq!(SEEN.with(Cell::get), proxy.to_bits());
    }
}

/// #7575 — the generic-origin edge in [`class_chain_reaches`].
///
/// Perry monomorphizes generic classes, so `new Gen<number>()` stamps its
/// instance with `Gen$num`'s id while `x instanceof Gen` asks about the
/// GENERIC's id. These exercise the walk directly over synthetic ids: the
/// gap test proves the end-to-end behaviour, this proves the walk's shape,
/// including that the new edge does not make unrelated classes match.
#[cfg(test)]
mod generic_origin_chain_tests {
    use super::class_chain_reaches;
    use crate::object::{js_register_class_generic_origin, js_register_class_parent};

    // Ids well outside the reserved 0xFFFF00xx band and outside any range a
    // compiled module hands out in a test run.
    const BASE: u32 = 0x0757_5000;
    const GENERIC: u32 = 0x0757_5001;
    const SPECIALIZED: u32 = 0x0757_5002;
    const OTHER_SPECIALIZED: u32 = 0x0757_5003;
    const SUB_GENERIC: u32 = 0x0757_5004;
    const SUB_SPECIALIZED: u32 = 0x0757_5005;
    const UNRELATED: u32 = 0x0757_5006;

    fn wire() {
        // class Base {}
        // class Generic<T> extends Base {}        -> Specialized, OtherSpecialized
        // class SubGeneric<T> extends Generic<T> {} -> SubSpecialized
        js_register_class_parent(GENERIC, BASE);
        js_register_class_parent(SPECIALIZED, BASE);
        js_register_class_generic_origin(SPECIALIZED, GENERIC);
        js_register_class_parent(OTHER_SPECIALIZED, BASE);
        js_register_class_generic_origin(OTHER_SPECIALIZED, GENERIC);
        js_register_class_parent(SUB_GENERIC, GENERIC);
        js_register_class_parent(SUB_SPECIALIZED, GENERIC);
        js_register_class_generic_origin(SUB_SPECIALIZED, SUB_GENERIC);
    }

    #[test]
    fn a_specialization_is_an_instance_of_its_generic_and_of_the_real_base() {
        wire();
        // The bug: this was false, because GENERIC is in no parent chain.
        assert!(class_chain_reaches(SPECIALIZED, GENERIC));
        assert!(class_chain_reaches(SPECIALIZED, BASE));
        assert!(class_chain_reaches(SPECIALIZED, SPECIALIZED));
    }

    #[test]
    fn the_origin_edge_walks_the_generics_own_parents() {
        wire();
        // SubSpecialized -> (origin) SubGeneric -> (parent) Generic -> Base.
        assert!(class_chain_reaches(SUB_SPECIALIZED, SUB_GENERIC));
        assert!(class_chain_reaches(SUB_SPECIALIZED, GENERIC));
        assert!(class_chain_reaches(SUB_SPECIALIZED, BASE));
    }

    /// The edge must not make everything match everything: two specializations
    /// of the same generic are siblings, not ancestors of one another, and the
    /// generic is not an instance of its own specialization.
    #[test]
    fn the_origin_edge_stays_directional_and_does_not_widen_matches() {
        wire();
        assert!(!class_chain_reaches(SPECIALIZED, OTHER_SPECIALIZED));
        assert!(!class_chain_reaches(OTHER_SPECIALIZED, SPECIALIZED));
        assert!(!class_chain_reaches(GENERIC, SPECIALIZED));
        assert!(!class_chain_reaches(BASE, GENERIC));
        assert!(!class_chain_reaches(SPECIALIZED, UNRELATED));
        assert!(!class_chain_reaches(UNRELATED, GENERIC));
        assert!(!class_chain_reaches(SPECIALIZED, 0));
        assert!(!class_chain_reaches(0, GENERIC));
    }

    /// A self-edge or a cycle must terminate rather than hang: the walk is
    /// depth-bounded and refuses `cur -> cur`.
    #[test]
    fn a_self_referential_registration_terminates() {
        js_register_class_generic_origin(0x0757_50FF, 0x0757_50FF); // rejected
        js_register_class_parent(0x0757_50FE, 0x0757_50FE); // self parent
        assert!(!class_chain_reaches(0x0757_50FE, GENERIC));
        assert!(class_chain_reaches(0x0757_50FE, 0x0757_50FE));
    }
}

#[cfg(test)]
mod primitive_lhs_native_brand_tests_11261 {
    use super::*;

    /// A handle-band id no other runtime unit test mints.
    const PROBE_HANDLE: i64 = 0x3_1261;

    fn truthy(v: f64) -> bool {
        v.to_bits() == crate::value::TAG_TRUE
    }

    #[test]
    fn lhs_primitive_classification_is_tag_only() {
        let primitives = [
            f64::from_bits(crate::value::TAG_UNDEFINED),
            f64::from_bits(crate::value::TAG_NULL),
            f64::from_bits(crate::value::TAG_TRUE),
            f64::from_bits(crate::value::TAG_FALSE),
            f64::from_bits(crate::value::STRING_TAG | 0x1000),
            f64::from_bits(crate::value::SHORT_STRING_TAG | 0x0300_0069_7275),
            f64::from_bits(crate::value::BIGINT_TAG | 0x1000),
            // An internal word whose payload is no registered class id.
            f64::from_bits(crate::value::INTERNAL_WORD_TAG | 0x7654_3210),
            0.0,
            -0.0,
            3.0,
            PROBE_HANDLE as f64,
            1.5,
            -7.0,
            f64::NAN,
            f64::INFINITY,
            // A word with clear top 16 bits is a Number (a denormal), not a
            // raw pointer.
            f64::from_bits(PROBE_HANDLE as u64),
        ];
        for v in primitives {
            assert!(
                instanceof_lhs_is_primitive(v),
                "{:#018x} must classify as a primitive instanceof operand",
                v.to_bits()
            );
        }
        let not_primitive = [
            // A POINTER-tagged registry handle and a heap address.
            f64::from_bits(crate::value::HANDLE_TAG | PROBE_HANDLE as u64),
            f64::from_bits(crate::value::POINTER_TAG | 0x7F12_3456_7890),
        ];
        for v in not_primitive {
            assert!(
                !instanceof_lhs_is_primitive(v),
                "{:#018x} must not classify as a primitive",
                v.to_bits()
            );
        }
    }

    /// #11261: a plain number equal to an emitter handle id answered `true`
    /// for `n instanceof EventEmitter`. Emitters are ordinary objects now
    /// (#10508): the object is one, a number never is.
    #[test]
    fn a_number_is_never_an_emitter() {
        let emitter = crate::node_stream::js_event_emitter_object_new(f64::from_bits(
            crate::value::TAG_UNDEFINED,
        ));
        let witness = truthy(js_instanceof(emitter, CLASS_ID_EVENT_EMITTER));
        let number = truthy(js_instanceof(PROBE_HANDLE as f64, CLASS_ID_EVENT_EMITTER));
        assert!(witness, "a constructed emitter is instanceof EventEmitter");
        assert!(
            !number,
            "a number is never instanceof EventEmitter (#11261)"
        );
    }
}

#[cfg(test)]
mod tagged_native_handle_tests {
    use super::*;

    #[test]
    fn numbers_never_decode_as_native_handles() {
        let start = crate::value::addr_class::STREAM_ID_BAND_START as u64;
        let end = crate::value::addr_class::STREAM_ID_BAND_END as u64;
        for id in [
            1,
            start - 1,
            start,
            start + 1,
            (start + end) / 2,
            end - 1,
            end,
        ] {
            assert_eq!(small_native_handle_id(id as f64), None, "number {id}");
            assert_eq!(
                small_native_handle_id(f64::from_bits(id)),
                None,
                "subnormal bits {id}"
            );
            let tagged = f64::from_bits(crate::value::HANDLE_TAG | id);
            let expected =
                crate::value::addr_class::is_small_handle(id as usize).then_some(id as i64);
            assert_eq!(small_native_handle_id(tagged), expected);
        }
    }

    #[test]
    fn subnormal_numbers_are_never_sockets() {
        unsafe extern "C" fn socket_probe(id: i64) -> bool {
            id == 1
        }
        unsafe extern "C" fn no_socket(_: i64) -> bool {
            false
        }
        let old = crate::object::net_socket_handle_probe();
        unsafe {
            crate::object::js_register_net_socket_handle_probe(socket_probe);
        }
        assert_eq!(
            js_instanceof(
                f64::from_bits(crate::value::HANDLE_TAG | 1),
                CLASS_ID_NET_SOCKET
            )
            .to_bits(),
            crate::value::TAG_TRUE
        );
        let result = js_instanceof(f64::from_bits(1), CLASS_ID_NET_SOCKET);
        unsafe {
            crate::object::js_register_net_socket_handle_probe(old.unwrap_or(no_socket));
        }
        assert_eq!(result.to_bits(), crate::value::TAG_FALSE);
    }
}
