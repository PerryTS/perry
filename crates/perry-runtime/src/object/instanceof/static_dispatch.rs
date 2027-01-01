//! `js_instanceof` — the static (compile-time-known-class-id) form of
//! `instanceof`, and the per-built-in dispatch ladder behind it.
//!
//! Split out of `instanceof.rs` for the file-size cap. Pure relocation —
//! The generic entry shares this class dispatch after preparing its operands;
//! external static callers retain their own hook/proxy/primitive preparation.
use super::*;

/// Builtins whose heap objects and subclasses need a prototype walk before brand dispatch.
pub(super) fn heap_builtin_name(class_id: u32) -> Option<&'static str> {
    Some(match class_id {
        0xFFFF0060 => "ReadableStream",
        0xFFFF0061 => "WritableStream",
        0xFFFF0062 => "TransformStream",
        crate::native_class_ids::EVENT_TARGET => "EventTarget",
        crate::native_class_ids::EVENT => "Event",
        crate::native_class_ids::CUSTOM_EVENT => "CustomEvent",
        crate::native_class_ids::ABORT_CONTROLLER => "AbortController",
        crate::native_class_ids::ABORT_SIGNAL => "AbortSignal",
        crate::native_class_ids::DOM_EXCEPTION => "DOMException",
        crate::buffer::BUFFER_TYPE_ID => "Uint8Array",
        crate::buffer::NODE_BUFFER_CLASS_ID => "Buffer",
        0xFFFF0020 => "Date",
        0xFFFF0021 => "RegExp",
        0xFFFF0022 => "Map",
        0xFFFF0023 => "Set",
        0xFFFF0025 => "ArrayBuffer",
        0xFFFF002E => "SharedArrayBuffer",
        // Born linked to their realm prototype (`weakref.rs`), so
        // OrdinaryHasInstance against the binding answers.
        crate::weakref::CLASS_ID_WEAKREF => "WeakRef",
        crate::weakref::CLASS_ID_FINALIZATION_REGISTRY => "FinalizationRegistry",
        crate::error::CLASS_ID_ERROR => "Error",
        crate::error::CLASS_ID_TYPE_ERROR => "TypeError",
        crate::error::CLASS_ID_RANGE_ERROR => "RangeError",
        crate::error::CLASS_ID_REFERENCE_ERROR => "ReferenceError",
        crate::error::CLASS_ID_SYNTAX_ERROR => "SyntaxError",
        crate::error::CLASS_ID_EVAL_ERROR => "EvalError",
        crate::error::CLASS_ID_URI_ERROR => "URIError",
        crate::error::CLASS_ID_AGGREGATE_ERROR => "AggregateError",
        crate::typedarray_hook_slots::CLASS_ID_INT8_ARRAY
            ..=crate::typedarray_hook_slots::CLASS_ID_FLOAT16_ARRAY => {
            crate::typedarray_hook_slots::name_for_kind(
                (class_id - crate::typedarray_hook_slots::CLASS_ID_INT8_ARRAY) as u8,
            )
        }
        _ => return None,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_instanceof(value: f64, class_id: u32) -> f64 {
    instanceof_dispatch(
        value,
        class_id,
        None,
        global_binding_name(class_id),
        None,
        false,
        Hooks::Ask,
    )
}

/// Which `@@hasInstance` hooks of a class are still to be asked.
#[derive(Clone, Copy, PartialEq)]
enum Hooks {
    /// Every one.
    Ask,
    /// The symbol property is resolved; only the lifted `static
    /// [Symbol.hasInstance]` body is left.
    Lifted,
    /// None: this is OrdinaryHasInstance, which a hook itself may have asked for.
    Skip,
}

/// The global binding a static `x instanceof Name` site names: compiled code
/// picked `Name` (a bare identifier at the program's site), so reading it is
/// that site's read, never the runtime's.
fn global_binding_name(class_id: u32) -> Option<&'static str> {
    match class_id {
        CLASS_ID_FUNCTION => Some("Function"),
        CLASS_ID_OBJECT => Some("Object"),
        CLASS_ID_URL => Some("URL"),
        CLASS_ID_PROMISE => Some("Promise"),
        CLASS_ID_ARRAY => Some("Array"),
        CLASS_ID_WEAKMAP_RESERVED => Some("WeakMap"),
        CLASS_ID_WEAKSET_RESERVED => Some("WeakSet"),
        _ => heap_builtin_name(class_id),
    }
}

/// The codegen's reserved class id of `x instanceof Object`.
const CLASS_ID_OBJECT: u32 = 0xFFFF0050;
const CLASS_ID_ARRAY: u32 = 0xFFFF0024;
/// The codegen's ids (`instance_misc1.rs`), not those stamped on the cells.
const CLASS_ID_WEAKMAP_RESERVED: u32 = 0xFFFF002C;
const CLASS_ID_WEAKSET_RESERVED: u32 = 0xFFFF002D;

/// The value of the global binding a static site names (`binding`, from
/// [`global_binding_name`]): that program site's read, which sees the
/// program's store under the name. `undefined` when the site names none.
fn global_binding_value(binding: Option<&'static str>) -> f64 {
    global_binding_read(binding).unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

pub(super) fn global_binding_read(binding: Option<&'static str>) -> Option<f64> {
    let name = binding?;
    Some(crate::object::js_get_global_this_builtin_value(
        name.as_ptr(),
        name.len(),
    ))
}

/// The same native/class dispatch with the evaluated RHS: a builtin alias
/// walks against its own prototype, even after its global binding has been
/// replaced.
#[cfg(test)]
pub(super) fn instanceof_with_constructor(value: f64, class_id: u32, constructor: f64) -> f64 {
    instanceof_dispatch(
        value,
        class_id,
        Some(constructor),
        None,
        None,
        false,
        Hooks::Ask,
    )
}

/// Generic entry preparation has already classified the left operand.
#[inline(always)]
pub(super) fn instanceof_classified(
    value: f64,
    class_id: u32,
    constructor: f64,
    primitive: bool,
    lhs_non_proxy: bool,
) -> f64 {
    instanceof_dispatch(
        value,
        class_id,
        Some(constructor),
        None,
        Some(primitive),
        lhs_non_proxy,
        Hooks::Ask,
    )
}

/// [`instanceof_classified`] for a class constructor RHS whose `@@hasInstance`
/// the dynamic entry has already resolved by `GetMethod` on the actual
/// constructor and its actual chain (the complete `[[Get]]`, or a hop-by-hop
/// proof that no hop owns the key): the class's own symbol store and its
/// parents' are not read again, so a getter there runs once and a getter that
/// returns `undefined` falls through to the ordinary walk. The lifted
/// `static [Symbol.hasInstance]` hooks (Form 1) are still consulted.
#[inline(always)]
pub(super) fn instanceof_class_resolved(
    value: f64,
    class_id: u32,
    constructor: f64,
    primitive: bool,
    lhs_non_proxy: bool,
) -> f64 {
    instanceof_dispatch(
        value,
        class_id,
        Some(constructor),
        None,
        Some(primitive),
        lhs_non_proxy,
        Hooks::Lifted,
    )
}

/// OrdinaryHasInstance for a class constructor: no `@@hasInstance` is asked.
#[inline(never)]
pub(super) fn class_ordinary_has_instance(
    value: f64,
    class_id: u32,
    constructor: f64,
    primitive: bool,
    lhs_non_proxy: bool,
) -> f64 {
    instanceof_dispatch(
        value,
        class_id,
        Some(constructor),
        None,
        Some(primitive),
        lhs_non_proxy,
        Hooks::Skip,
    )
}

#[inline(always)]
fn instanceof_dispatch(
    value: f64,
    class_id: u32,
    constructor: Option<f64>,
    binding: Option<&'static str>,
    primitive: Option<bool>,
    lhs_non_proxy: bool,
    hooks: Hooks,
) -> f64 {
    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    let true_val = f64::from_bits(TAG_TRUE);
    let false_val = f64::from_bits(TAG_FALSE);

    if class_id == 0 {
        return false_val;
    }
    let mut value = value;
    // User-defined `Symbol.hasInstance` takes precedence over the built-in
    // prototype-chain walk — and over the ordinary class-chain fast path below.
    // `new C() instanceof C` must run a class-level `@@hasInstance` rather than
    // short-circuit on the chain (the hook can return `false` for a real
    // instance), so both hook forms are consulted here, ahead of that walk.
    //
    // Form 1: the HIR lifts `static [Symbol.hasInstance](v)` to a top-level
    // function `__perry_wk_hasinstance_<class>` and the LLVM backend registers a
    // pointer to it against the class id at module init.
    let lifted = (hooks != Hooks::Skip)
        .then(|| lookup_has_instance_hook(class_id))
        .flatten();
    if let Some(func_ptr) = lifted {
        let hook =
            unsafe { crate::closure::body_call::js_bare_body_fn!(func_ptr as *const u8; a0) };
        let result = hook(value);
        // Normalize: any truthy NaN-boxed bool stays as the TAG_TRUE/FALSE
        // sentinel. User-written `return typeof v === "number" && ...`
        // already returns a NaN-boxed bool, so this is usually a no-op.
        let rbits = result.to_bits();
        if rbits == TAG_TRUE || rbits == TAG_FALSE {
            return result;
        }
        // Fallback: treat as truthy → TRUE, zero/undefined → FALSE.
        if result.is_nan() && rbits & 0xFFFF_0000_0000_0000 == 0x7FFC_0000_0000_0000 {
            return false_val;
        }
        if result == 0.0 || result.is_nan() {
            return false_val;
        }
        return true_val;
    }

    // Form 2: the `Object.defineProperty(C, Symbol.hasInstance, { value: fn })`
    // form (zod 4) and a class-body computed `static [Symbol.hasInstance]` store
    // the closure in the class static-symbol table. Read it off the class id and
    // its parent classes (OWN lookups only, a static is inherited by a subclass;
    // never resolves Function.prototype's default @@hasInstance thunk, so no
    // recursion). A present-but-non-callable
    // value throws; only `null`/`undefined` falls through to the chain.
    //
    // The latch check is what keeps `well_known_symbol("hasInstance")` — a
    // string-keyed interning probe — off the path entirely in the (dominant)
    // case where no class in the program declares any static Symbol member.
    if hooks == Hooks::Ask && crate::symbol::CLASS_STATIC_SYMBOLS_LATCH.is_armed() {
        // Both lookups are Leaf: symbol interning uses native allocations,
        // and the static-symbol read cannot collect. The call owns its args;
        // a completed hook returns immediately, so no value crosses it here.
        let hi_sym = crate::symbol::well_known_symbol("hasInstance");
        if !hi_sym.is_null() {
            let hi_f64 = f64::from_bits(crate::value::JSValue::pointer(hi_sym as *const u8).bits());
            if let Some(vb) = crate::symbol::class_static_symbol_lookup_in_chain(class_id, hi_f64) {
                let mut cb = f64::from_bits(vb);
                // The hook's receiver is C. A static-id caller names C by
                // its id; its function object is the class value, whose first
                // read may allocate, so both operands are rooted across it.
                let mut target = match constructor {
                    Some(target) => target,
                    None => {
                        let scope = crate::gc::RuntimeHandleScope::new();
                        let lhs = scope.root_nanbox_f64(value);
                        let hook = scope.root_nanbox_f64(cb);
                        let target =
                            crate::object::native_module::class_constructor_ref_value(class_id);
                        value = lhs.get_nanbox_f64();
                        cb = hook.get_nanbox_f64();
                        target
                    }
                };
                if let HasInstanceOutcome::Result(r) =
                    dispatch_own_has_instance(OwnHook::Value(cb), &mut target, &mut value)
                {
                    return r;
                }
            }
        }
    }

    // `proxy instanceof C` asks the Proxy for its prototype; the hooks above
    // were handed the Proxy itself.
    if !lhs_non_proxy && crate::proxy_hooks::proxy_is_proxy(value) != 0 {
        match super::proxy_lhs::class_id_has_instance(value, class_id, constructor, binding) {
            Ok(answer) => return answer,
            Err(target) => value = target,
        }
    }
    // OrdinaryHasInstance step 3: once no user `@@hasInstance` answered, a
    // primitive is never an instance of anything (#11261). Without this a
    // plain number reached the native brand probes below as a handle id.
    if primitive.unwrap_or_else(|| instanceof_lhs_is_primitive(value)) {
        return false_val;
    }
    // User classes have no native-brand arm. The ancestry reader owns any
    // handles it needs; its immediate CLASS and terminal DEFAULT proofs are
    // Leaf, so do not wrap every ordinary check in a second handle scope.
    if class_id < 0xFFFF0000 {
        let addr = value_addr(value);
        if unsafe { crate::value::addr_class::try_read_gc_header(addr) }
            .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
        {
            return if unsafe {
                shape_ancestry::class_shape_reaches(addr as *const ObjectHeader, class_id, true)
            } {
                true_val
            } else {
                false_val
            };
        }
    }
    native_with_constructor(value, class_id, constructor, binding)
}

/// Native dispatch after the caller has handled hooks, proxies and primitives.
/// Dynamic callers have also proved the actual RHS's intrinsic body identity;
/// repeating the static class-hook dispatch would add no observable work.
/// Exactly one of `constructor` (the dynamic entry's actual RHS) and `binding`
/// (a static site's global name) is present.
pub(super) fn native_with_constructor(
    value: f64,
    class_id: u32,
    constructor: Option<f64>,
    binding: Option<&'static str>,
) -> f64 {
    let true_val = f64::from_bits(crate::value::TAG_TRUE);
    let false_val = f64::from_bits(crate::value::TAG_FALSE);
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted_value = scope.root_nanbox_f64(value);
    let constructor = constructor.map(|rhs| scope.root_nanbox_f64(rhs));
    let result = native_instanceof(
        value,
        class_id,
        binding,
        &rooted_value,
        constructor.as_ref(),
    );
    if result.to_bits() == crate::value::TAG_TRUE
        || heap_builtin_name(class_id).is_some()
        || constructor.is_none()
    {
        return result;
    }
    // Native handles use brand checks, but an ordinary object may inherit the
    // actual constructor's prototype. Keep that final walk in this same scope.
    if ordinary_has_instance_prototype_walk_rooted(&rooted_value, constructor.as_ref().unwrap()) {
        true_val
    } else {
        false_val
    }
}

fn native_instanceof(
    mut value: f64,
    class_id: u32,
    binding: Option<&'static str>,
    rooted_value: &crate::gc::RuntimeHandle<'_>,
    constructor: Option<&crate::gc::RuntimeHandle<'_>>,
) -> f64 {
    let true_val = f64::from_bits(crate::value::TAG_TRUE);
    let false_val = f64::from_bits(crate::value::TAG_FALSE);
    // #11256: Object.create(Builtin.prototype) has no native brand, but is
    // still an instance of Builtin. Ordinary objects may store their chain
    // through a synthetic class id rather than per-object prototype metadata.
    // Native cells retain their brand path unless their prototype is recorded.
    // Only a hit is final: a miss falls through to the class-id chain, which
    // still knows builtin subclasses whose prototype chain is not materialized.
    if heap_builtin_name(class_id).is_some() {
        let ordinary = unsafe { crate::value::addr_class::try_read_gc_header(value_addr(value)) }
            .is_some_and(|header| crate::gc_type_is_object!(header.obj_type));
        let matches = if ordinary {
            prototype_instanceof_builtin(rooted_value, binding, constructor)
        } else {
            recorded_prototype_instanceof_builtin(rooted_value, binding, constructor)
        };
        value = rooted_value.get_nanbox_f64();
        if matches == Some(true) {
            return true_val;
        }
        // A miss is final when the value's own prototype is materialized:
        // the walk read the authoritative chain. Without one, the chain is
        // carried by the class id, which the paths below still follow.
        if matches == Some(false) {
            let addr = value_addr(value);
            let terminal = ordinary
                && unsafe {
                    crate::object::shapes::object_shape_record(addr as *const ObjectHeader)
                }
                .is_some_and(|record| {
                    matches!(
                        record.proto_id(),
                        crate::object::shapes::PROTO_ID_DEFAULT
                            | crate::object::shapes::PROTO_ID_NULL
                    )
                });
            // A terminal shape is as authoritative as a physical link: its
            // completed walk cannot be overridden by a native brand/subclass
            // fallback. Only unresolved class links need that continuation.
            if terminal || crate::object::prototype_chain::object_static_prototype(addr).is_some() {
                return false_val;
            }
        }
    }

    // Subclass-of-built-in: see `subclass_of_builtin_reaches`.
    if class_id >= 0xFFFF0000 && subclass_of_builtin_reaches(value, class_id) {
        return true_val;
    }
    value = rooted_value.get_nanbox_f64();
    // Temporal reference types (`d instanceof Temporal.Duration`, …). A Temporal
    // value is a NaN-boxed pointer to a brand-tagged cell, not an ObjectHeader
    // with a class chain, so probe the cell's brand kind directly. Keep the band
    // in sync with perry-runtime/src/temporal/mod.rs.
    if (crate::temporal::CLASS_ID_TEMPORAL_FIRST..=crate::temporal::CLASS_ID_TEMPORAL_LAST)
        .contains(&class_id)
    {
        return if crate::temporal::temporal_value_matches_class_id(value, class_id) {
            true_val
        } else {
            false_val
        };
    }
    // `value instanceof Function` — true for any callable value. Per
    // `OrdinaryHasInstance`, every Perry function (declaration, expression,
    // arrow, method, bound function, native handle, built-in constructor)
    // has `Function.prototype` in its prototype chain. Keep `CLASS_ID_FUNCTION`
    // in sync with perry-codegen/src/expr/instance_misc1.rs.
    if class_id == CLASS_ID_FUNCTION {
        let addr = value_addr(value);
        // A function whose prototype was reset (`Object.setPrototypeOf(fn,
        // proto)`) answers by its actual chain, which need not reach
        // `Function.prototype`.
        let reset_callable = addr != 0 && crate::closure::closure_static_prototype(addr).is_some();
        if value_is_callable(value) && !reset_callable {
            return true_val;
        }
        // An ordinary object whose recorded chain reaches a function
        // (`Object.create(fn)`) has `Function.prototype` on it too.
        if reset_callable
            || (addr != 0
                && unsafe { crate::object::prototype_chain::meta_capable_object(addr) }.is_some()
                && crate::object::prototype_chain::object_static_prototype(addr).is_some())
        {
            let function = constructor
                .as_ref()
                .map(|rhs| rhs.get_nanbox_f64())
                .unwrap_or_else(|| global_binding_value(binding));
            if ordinary_has_instance_prototype_walk(rooted_value.get_nanbox_f64(), function) {
                return true_val;
            }
        }
        return false_val;
    }
    if class_id == CLASS_ID_URL {
        let addr = value_addr(value);
        let branded =
            addr != 0 && crate::object::url_layout::is_url_object_shape(addr as *mut ObjectHeader);
        return if branded
            || recorded_prototype_instanceof_builtin(rooted_value, binding, constructor)
                == Some(true)
        {
            true_val
        } else {
            false_val
        };
    }
    // Keep in sync with perry-codegen/src/expr/instance_misc1.rs.
    let classic_stream_name = match class_id {
        crate::native_class_ids::STREAM_CLASS_ID => Some("Stream"),
        crate::native_class_ids::STREAM_READABLE_CLASS_ID => Some("Readable"),
        crate::native_class_ids::STREAM_WRITABLE_CLASS_ID => Some("Writable"),
        crate::native_class_ids::STREAM_DUPLEX_CLASS_ID => Some("Duplex"),
        crate::native_class_ids::STREAM_TRANSFORM_CLASS_ID => Some("Transform"),
        crate::native_class_ids::STREAM_PASS_THROUGH_CLASS_ID => Some("PassThrough"),
        _ => None,
    };
    if let Some(name) = classic_stream_name {
        return if crate::stream_hooks::is_classic_stream_instance_of(value, name)
            || super::tls_constructor_prototype_is_instance_of(value, name)
        {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_EVENT_EMITTER {
        return if is_event_emitter_instance_value(value)
            || super::tls_constructor_prototype_is_instance_of(value, "EventEmitter")
        {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_EVENT_EMITTER_ASYNC_RESOURCE {
        return if is_event_emitter_async_resource_instance_value(value) {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_ASYNC_RESOURCE {
        return if crate::async_hook_slots::resolve_async_resource_handle(value_addr(value) as i64)
            .is_some()
        {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_ASYNC_LOCAL_STORAGE {
        let candidate = small_native_handle_id(value).unwrap_or(value_addr(value) as i64);
        let matched = candidate != 0 && {
            super::class_handles::handle_property_dispatch().is_some_and(|dispatch| {
                let property = b"getStore";
                let result = unsafe { dispatch(candidate, property.as_ptr(), property.len()) };
                value_is_callable(result)
            })
        };
        return if matched { true_val } else { false_val };
    }
    if class_id == CLASS_ID_NET_SOCKET {
        return if let Some(handle) = small_native_handle_id(value) {
            let net_socket = crate::object::net_socket_handle_probe()
                .map(|probe| unsafe { probe(handle) })
                .unwrap_or(false);
            let tls_socket = crate::object::tls_handle_kind_probe()
                .map(|probe| unsafe { probe(handle) == 2 })
                .unwrap_or(false);
            if net_socket || tls_socket {
                true_val
            } else {
                false_val
            }
        } else {
            false_val
        };
    }
    if class_id == crate::fs::CLASS_ID_FS_STATS_EXPORT {
        return if crate::fs::is_fs_stats_instance_value(value) {
            true_val
        } else {
            false_val
        };
    }
    if class_id == crate::fs::CLASS_ID_FS_DIR {
        return if crate::fs::is_fs_dir_instance_value(value) {
            true_val
        } else {
            false_val
        };
    }
    if class_id == crate::fs::CLASS_ID_FS_DIRENT {
        return if crate::fs::is_fs_dirent_instance_value(value) {
            true_val
        } else {
            false_val
        };
    }
    if class_id == crate::fs::CLASS_ID_FS_READ_STREAM {
        return if crate::fs_hook_slots::is_fs_stream_instance_value(value, "ReadStream") {
            true_val
        } else {
            false_val
        };
    }
    if class_id == crate::fs::CLASS_ID_FS_WRITE_STREAM {
        return if crate::fs_hook_slots::is_fs_stream_instance_value(value, "WriteStream") {
            true_val
        } else {
            false_val
        };
    }
    if class_id == crate::fs::CLASS_ID_FS_UTF8_STREAM {
        return if crate::fs_hook_slots::is_fs_stream_instance_value(value, "Utf8Stream") {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_CRYPTO {
        return if is_native_module_namespace_value(value, "crypto.webcrypto") {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_SUBTLE_CRYPTO {
        return if is_native_module_namespace_value(value, "crypto.subtle") {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_CRYPTO_KEY {
        return if crate::crypto_key::crypto_key_meta(value).is_some() {
            true_val
        } else {
            false_val
        };
    }

    let bits = value.to_bits();
    let jsval = crate::JSValue::from_bits(bits);

    // Native/exotic subclass instances (typed arrays, ArrayBuffers, boxed
    // primitives, Dates, …) do not carry a Perry `ObjectHeader.class_id`.
    // Their constructor records the distinct newTarget prototype in the
    // prototype side table instead. Honor that chain for user class ids.
    if is_class_id_registered(class_id) {
        let addr = value_addr(value);
        if addr != 0 && super::prototype_chain::has_recorded_prototype(addr) {
            let constructor = super::class_constructor_ref_value(class_id);
            return if ordinary_has_instance_prototype_walk(
                rooted_value.get_nanbox_f64(),
                constructor,
            ) {
                true_val
            } else {
                false_val
            };
        }
    }

    // `instanceof Uint8Array` (class_id 0xFFFF0004) and `instanceof Buffer`
    // (0xFFFF000C). #11239: both answer from the shared view classifier. The
    // old arm tested bare buffer-registry membership for BOTH ids, which also
    // holds for an ArrayBuffer, a DataView and crypto key material — so
    // `new DataView(ab) instanceof Buffer` was true — while a registry-backed
    // `class S extends Uint8Array` instance was not `instanceof Uint8Array`.
    if class_id == crate::buffer::BUFFER_TYPE_ID || class_id == crate::buffer::NODE_BUFFER_CLASS_ID
    {
        let brand = super::super::view_brand::view_brand(value);
        let matches = if class_id == crate::buffer::NODE_BUFFER_CLASS_ID {
            brand == Some(super::super::view_brand::ViewBrand::NodeBuffer)
        } else {
            brand.and_then(super::super::view_brand::ViewBrand::typed_array_kind)
                == Some(crate::typedarray_hook_slots::KIND_UINT8)
        };
        return if matches { true_val } else { false_val };
    }

    // ArrayBuffer — Perry models ArrayBuffer storage with BufferHeader values
    // marked in a side registry. They can arrive either NaN-boxed or as raw
    // buffer pointers, matching the Buffer/Uint8Array path above.
    const CLASS_ID_ARRAY_BUFFER: u32 = 0xFFFF0025;
    const CLASS_ID_SHARED_ARRAY_BUFFER: u32 = 0xFFFF002E;
    if class_id == CLASS_ID_ARRAY_BUFFER || class_id == CLASS_ID_SHARED_ARRAY_BUFFER {
        let addr = crate::value::addr_class::object_ref_addr(value);
        let matches_brand = if class_id == CLASS_ID_SHARED_ARRAY_BUFFER {
            crate::buffer::is_shared_array_buffer(addr)
        } else {
            crate::buffer::is_array_buffer(addr)
        };
        if addr != 0 && crate::buffer::is_registered_buffer(addr) && matches_brand {
            return true_val;
        }
        return false_val;
    }

    // #1545: Web Streams `instanceof ReadableStream` / `instanceof
    // WritableStream`. Stream handles are `POINTER_TAG` registry ids, so consult
    // the stdlib kind-probe (1 = readable, 2 = writable) rather than the class
    // chain. Covers `ts.readable instanceof ReadableStream`,
    // `rs.pipeThrough(ts) instanceof ReadableStream`, etc.
    // kind probe values: 1 = readable, 2 = writable, 5 = transform
    // (3 = reader, 4 = writer — not user-facing instanceof targets here).
    const CLASS_ID_READABLE_STREAM: u32 = 0xFFFF0060;
    const CLASS_ID_WRITABLE_STREAM: u32 = 0xFFFF0061;
    const CLASS_ID_TRANSFORM_STREAM: u32 = 0xFFFF0062;
    if class_id == CLASS_ID_READABLE_STREAM
        || class_id == CLASS_ID_WRITABLE_STREAM
        || class_id == CLASS_ID_TRANSFORM_STREAM
    {
        if class_id == CLASS_ID_READABLE_STREAM && crate::object::stream_handle_id(value).is_none()
        {
            // A ReadableStream is an ordinary GC object (streams P2a): an
            // instance or subclass instance has the realm's
            // `ReadableStream.prototype` on its chain.
            let proto = crate::object::builtin_prototype_value("ReadableStream");
            let mut link = value;
            while crate::value::JSValue::from_bits(link.to_bits()).is_pointer() {
                link = crate::object::js_object_get_prototype_of(link);
                if link.to_bits() == proto.to_bits() {
                    return true_val;
                }
            }
            return false_val;
        }
        if let Some(id) = crate::object::stream_handle_id(value)
            && let Some(probe) = crate::object::stream_handle_kind_probe()
        {
            let kind = unsafe { probe(id) };
            let want = match class_id {
                CLASS_ID_READABLE_STREAM => 1,
                CLASS_ID_WRITABLE_STREAM => 2,
                _ => 5, // CLASS_ID_TRANSFORM_STREAM
            };
            if kind == want {
                return true_val;
            }
        }
        return false_val;
    }

    // WHATWG fetch: `instanceof Response` / `Request` / `Headers` / `Blob` /
    // `File`.
    // These are pointer-tagged small-integer handles (stdlib fetch registries),
    // not heap objects, so consult the stdlib fetch kind-probe rather than the
    // class chain. Without this, Hono's `res instanceof Response` route-fallback
    // guard sees `false` and skips the fallback, escaping a bare sentinel.
    const CLASS_ID_RESPONSE: u32 = 0xFFFF0028;
    const CLASS_ID_REQUEST: u32 = 0xFFFF0029;
    const CLASS_ID_HEADERS: u32 = crate::native_class_ids::HEADERS;
    const CLASS_ID_BLOB: u32 = 0xFFFF0026;
    const CLASS_ID_FILE: u32 = 0xFFFF002F;
    // A Headers is an ordinary object whose payload cell names its family
    // (a subclass instance carries the same cell).
    if class_id == CLASS_ID_HEADERS {
        return if crate::object::global_fetch::is_headers_object(value) {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_RESPONSE
        || class_id == CLASS_ID_REQUEST
        || class_id == CLASS_ID_BLOB
        || class_id == CLASS_ID_FILE
    {
        let want = match class_id {
            CLASS_ID_RESPONSE => 1u8,
            CLASS_ID_REQUEST => 2,
            CLASS_ID_BLOB => 4,
            _ => 5, // CLASS_ID_FILE
        };
        if let Some(handle) = small_native_handle_id(value)
            && let Some(probe) = crate::object::fetch_handle_kind_probe()
        {
            let kind = unsafe { probe(handle as usize) };
            // File inherits Blob, so a File handle satisfies both brands.
            if kind == want || (class_id == CLASS_ID_BLOB && kind == 5) {
                return true_val;
            }
        }
        // `class X extends Request/Response` instance: a heap object that
        // stashes the underlying native fetch handle id under
        // `__perry_fetch_handle__`. Unwrap and probe so `sub instanceof
        // Request` is true, matching a bare handle.
        if jsval.is_pointer() {
            let raw = jsval.as_pointer::<u8>() as usize;
            if let Some(id) = unsafe { crate::object::fetch_subclass_handle_id(raw) }
                && let Some(probe) = crate::object::fetch_handle_kind_probe()
            {
                let kind = unsafe { probe(id as usize) };
                if kind == want || (class_id == CLASS_ID_BLOB && kind == 5) {
                    return true_val;
                }
            }
        }
        // A Blob can also be a real heap object allocated with CLASS_ID_BLOB
        // (e.g. `stream/consumers`.`blob()` and `blob_value_from_bytes`), not
        // just a small fetch-registry handle. Match it by its own class id so
        // `blob instanceof Blob` is true for that representation too.
        if class_id == CLASS_ID_BLOB && jsval.is_pointer() {
            let obj = jsval.as_pointer::<ObjectHeader>();
            if crate::value::addr_class::is_above_handle_band(obj as usize)
                && unsafe { (*obj).class_id } == CLASS_ID_BLOB
            {
                return true_val;
            }
        }
        return false_val;
    }

    // Legacy built-in constructor ids for Map, Set and Date. RegExp follows
    // the ordinary prototype walk above; its private matcher is no substitute
    // for the prototype relationship that instanceof asks about.
    const CLASS_ID_DATE: u32 = 0xFFFF0020;
    const CLASS_ID_MAP: u32 = 0xFFFF0022;
    const CLASS_ID_SET: u32 = 0xFFFF0023;
    if class_id == CLASS_ID_DATE {
        // A Perry Date is a NaN-boxed pointer to a `DateCell` (#2089). Its
        // identity is the cell's `GcHeader` type, so `new Date(NaN)` (an
        // Invalid Date — a cell whose time value is NaN) matches just like
        // any other Date, and a plain number never matches.
        if crate::date::is_date_value(value) {
            return true_val;
        }
        return false_val;
    }
    if class_id == CLASS_ID_MAP {
        if jsval.is_pointer() {
            let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
            if crate::map::is_registered_map(addr) {
                return true_val;
            }
        }
        return false_val;
    }
    if class_id == CLASS_ID_SET {
        if jsval.is_pointer() {
            let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
            if crate::set::is_registered_set(addr) {
                return true_val;
            }
        }
        return false_val;
    }
    // #5834: `x instanceof WeakMap`/`WeakSet` for a REAL instance. These
    // reserved ids (kept in sync with perry-codegen/src/expr/instance_misc1.rs)
    // are distinct from the runtime `CLASS_ID_WEAKMAP`/`CLASS_ID_WEAKSET`
    // stamped on actual instances (weakref.rs) — the subclass-chain walk above
    // only matches a `class S extends WeakMap {}` instance (whose chain reaches
    // this reserved id), so a genuine `new WeakMap()` still needs its own probe
    // here, same shape as Map/Set above.
    if matches!(
        class_id,
        CLASS_ID_WEAKMAP_RESERVED | CLASS_ID_WEAKSET_RESERVED
    ) && let Some(matches) =
        recorded_prototype_instanceof_builtin(rooted_value, binding, constructor)
    {
        return if matches { true_val } else { false_val };
    }
    if class_id == CLASS_ID_WEAKMAP_RESERVED {
        return if crate::object::weak_class_id_from_receiver(value)
            == Some(crate::weakref::CLASS_ID_WEAKMAP)
        {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_WEAKSET_RESERVED {
        return if crate::object::weak_class_id_from_receiver(value)
            == Some(crate::weakref::CLASS_ID_WEAKSET)
        {
            true_val
        } else {
            false_val
        };
    }
    if class_id == CLASS_ID_PROMISE {
        if let Some(matches) =
            recorded_prototype_instanceof_builtin(rooted_value, binding, constructor)
        {
            return if matches { true_val } else { false_val };
        }
        return if crate::promise::js_value_is_promise(value) != 0 {
            true_val
        } else {
            false_val
        };
    }

    // `Object` — ECMAScript spec: `x instanceof Object` is true for any
    // non-primitive (every object/array/function/Map/Set/Buffer/RegExp/
    // Date/typed-array/Promise/etc.). The codegen maps `Object` to this
    // reserved id (#585).
    if class_id == CLASS_ID_OBJECT {
        if jsval.is_pointer() {
            // A Symbol is a POINTER_TAG heap allocation but a PRIMITIVE, not an
            // object, so `Symbol() instanceof Object` is false (the comment
            // above says "any non-primitive"). Every other primitive is
            // non-pointer-tagged and already falls through below. #6587 review.
            if unsafe { crate::symbol::js_is_symbol(value) != 0 } {
                return false_val;
            }
            // Callable values (in particular closures) are objects whose
            // `Object` membership depends on their live `[[Prototype]]`
            // chain. Do not assume they still inherit through
            // `Function.prototype`: user code can relink that object to null.
            if value_is_callable(value) {
                let matches = if let Some(constructor) = constructor {
                    ordinary_has_instance_prototype_walk_rooted(rooted_value, constructor)
                } else {
                    let scope = crate::gc::RuntimeHandleScope::new();
                    let object = scope.root_nanbox_f64(global_binding_value(binding));
                    ordinary_has_instance_prototype_walk_rooted(rooted_value, &object)
                };
                return if matches { true_val } else { false_val };
            }
            // A relinked class prototype (or a replaced instance prototype)
            // can end the chain before `Object.prototype`.
            if let Some(header) =
                unsafe { crate::value::addr_class::try_read_gc_header(value_addr(value)) }
                && crate::gc_type_is_object!(header.obj_type)
            {
                let obj = value_addr(value) as *const ObjectHeader;
                let answer = unsafe {
                    super::shape_ancestry::class_shape_reaches(obj, CLASS_ID_OBJECT, true)
                };
                return if answer { true_val } else { false_val };
            }
            // An ordinary object whose chain ends in null before it reaches
            // `Object.prototype` (`Object.create(null)`) is not an instance.
            // The chain is read from the live links (any of them may have
            // been relinked to null), not from a process history bit.
            let addr = jsval.as_pointer::<u8>() as usize;
            if unsafe { crate::object::prototype_chain::meta_capable_object(addr) }.is_some()
                && crate::object::prototype_chain::prototype_chain_ends_in_null_before_object_prototype(addr)
            {
                return false_val;
            }
            if let Some(matches) =
                recorded_prototype_instanceof_builtin(rooted_value, binding, constructor)
            {
                return if matches { true_val } else { false_val };
            }
            // Covers every other heap object, including a Date (a NaN-boxed
            // `DateCell` pointer) and an Invalid Date.
            return true_val;
        }
        // A word whose top 16 bits are clear is a Number (a denormal, or
        // +0), not a raw object pointer.
        return false_val;
    }

    // Array — Perry arrays are heap allocations with `GC_TYPE_ARRAY` in
    // their gc_header (one byte at obj-8). Pointer can arrive NaN-boxed
    // (POINTER_TAG) or as a raw bitcast f64; handle both. Lazy arrays
    // (Phase 5 JSON.parse result) are also arrays from the user's
    // perspective — must return true without force-materializing.
    if class_id == CLASS_ID_ARRAY {
        // A POINTER_TAG handle id (fetch/zlib/stdlib registries) is not a heap
        // address; the canonical header read rejects it instead of probing the
        // byte below it.
        let is_array = unsafe { crate::value::addr_class::try_read_gc_header(value_addr(value)) }
            .is_some_and(|header| {
                crate::gc_type_is_array!(header.obj_type)
                    || header.obj_type == crate::gc::GC_TYPE_LAZY_ARRAY
            });
        // Only an array with another prototype than `Array.prototype` walks.
        let arr = value_addr(value) as *const crate::array::ArrayHeader;
        if is_array
            && crate::array::array_object_flags(arr) & crate::gc::GC_ARRAY_CUSTOM_PROTO != 0
            && let Some(matches) =
                recorded_prototype_instanceof_builtin(rooted_value, binding, constructor)
        {
            return if matches { true_val } else { false_val };
        }
        return if is_array { true_val } else { false_val };
    }

    // Both per-kind constructor values and legacy byte-view ids use the
    // shared classifier, so Node Buffer retains its Uint8Array superclass.
    if (crate::typedarray_hook_slots::CLASS_ID_INT8_ARRAY
        ..=crate::typedarray_hook_slots::CLASS_ID_FLOAT16_ARRAY)
        .contains(&class_id)
    {
        let matches = super::super::view_brand::view_brand(value)
            .and_then(super::super::view_brand::ViewBrand::typed_array_kind)
            .is_some_and(|kind| crate::typedarray_hook_slots::class_id_for_kind(kind) == class_id);
        return if matches { true_val } else { false_val };
    }

    // Only objects (pointers) can be instances of classes
    if !jsval.is_pointer() {
        return false_val;
    }

    // Get the object pointer
    let obj_ptr = jsval.as_pointer::<ObjectHeader>();
    if obj_ptr.is_null() {
        return false_val;
    }

    // Refs #421: NaN-boxed POINTER_TAG values whose unboxed payload is a
    // small registry id (Web Fetch handles, sockets, DB connections, etc.)
    // are NOT real ObjectHeader pointers — reading the GC header at
    // `obj_ptr - 8` would SIGSEGV on unmapped memory. They aren't instances
    // of any user-defined class either, so return false unconditionally.
    if crate::value::addr_class::is_handle_band(obj_ptr as usize) {
        return false_val;
    }

    unsafe {
        // Special handling for built-in Error and its subclasses (TypeError, RangeError, etc.).
        // ErrorHeader uses GC_TYPE_ERROR; we match by error_kind against the requested CLASS_ID_*.
        let gc_header =
            (obj_ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let gc_type = (*gc_header).obj_type;
        if gc_type == crate::gc::GC_TYPE_ERROR {
            let err_ptr = obj_ptr as *const crate::error::ErrorHeader;
            let kind = (*err_ptr).error_kind;
            if class_id == crate::event_target::CLASS_ID_DOM_EXCEPTION {
                return if crate::event_target_hook_slots::is_dom_exception_error(err_ptr) {
                    true_val
                } else {
                    false_val
                };
            }
            let error_family = matches!(
                class_id,
                crate::error::CLASS_ID_ERROR
                    | crate::error::CLASS_ID_TYPE_ERROR
                    | crate::error::CLASS_ID_RANGE_ERROR
                    | crate::error::CLASS_ID_REFERENCE_ERROR
                    | crate::error::CLASS_ID_SYNTAX_ERROR
                    | crate::error::CLASS_ID_EVAL_ERROR
                    | crate::error::CLASS_ID_URI_ERROR
                    | crate::error::CLASS_ID_AGGREGATE_ERROR
            );
            if error_family
                && let Some(matches) =
                    recorded_prototype_instanceof_builtin(rooted_value, binding, constructor)
            {
                return if matches { true_val } else { false_val };
            }
            return match class_id {
                crate::error::CLASS_ID_ERROR => true_val,
                crate::error::CLASS_ID_TYPE_ERROR => {
                    if kind == crate::error::ERROR_KIND_TYPE_ERROR {
                        true_val
                    } else {
                        false_val
                    }
                }
                crate::error::CLASS_ID_RANGE_ERROR => {
                    if kind == crate::error::ERROR_KIND_RANGE_ERROR {
                        true_val
                    } else {
                        false_val
                    }
                }
                crate::error::CLASS_ID_REFERENCE_ERROR => {
                    if kind == crate::error::ERROR_KIND_REFERENCE_ERROR {
                        true_val
                    } else {
                        false_val
                    }
                }
                crate::error::CLASS_ID_SYNTAX_ERROR => {
                    if kind == crate::error::ERROR_KIND_SYNTAX_ERROR {
                        true_val
                    } else {
                        false_val
                    }
                }
                crate::error::CLASS_ID_EVAL_ERROR => {
                    if kind == crate::error::ERROR_KIND_EVAL_ERROR {
                        true_val
                    } else {
                        false_val
                    }
                }
                crate::error::CLASS_ID_URI_ERROR => {
                    if kind == crate::error::ERROR_KIND_URI_ERROR {
                        true_val
                    } else {
                        false_val
                    }
                }
                crate::error::CLASS_ID_AGGREGATE_ERROR => {
                    if kind == crate::error::ERROR_KIND_AGGREGATE_ERROR {
                        true_val
                    } else {
                        false_val
                    }
                }
                _ => false_val,
            };
        }

        if crate::gc_type_is_object!(gc_type) {
            if let Some(matches) =
                crate::perf_hook_slots::is_perf_hooks_shape_instance_of(value, class_id)
            {
                return if matches { true_val } else { false_val };
            }
            if let Some(matches) =
                crate::perf_hook_slots::is_perf_entry_object_instance_of(obj_ptr, class_id)
            {
                return if matches { true_val } else { false_val };
            }
        }

        // For user-defined classes that extend Error: `myErr instanceof Error` should be true.
        if class_id == crate::error::CLASS_ID_ERROR {
            // #9940: a function-local class declaration gets a fresh class
            // object on every evaluation, but all evaluations share its
            // compile-time class id. A constructor factory can therefore
            // evaluate `class Definition extends Error {}`, then later
            // evaluate the same declaration with an Object parent. The class
            // registry is keyed by the shared id and is necessarily
            // last-wins; the instance's recorded evaluation prototype is the
            // authoritative chain. Zod's `$constructor` has exactly this
            // shape, and its later schema classes made an earlier ZodError
            // fail `instanceof Error` even though getPrototypeOf still showed
            // `ZodError -> Error -> Object`.
            if let Some(matches) =
                recorded_prototype_instanceof_builtin(rooted_value, binding, constructor)
            {
                return if matches { true_val } else { false_val };
            }
        }

        // Everything below reads `ObjectHeader::class_id`, which only a
        // genuine `GC_TYPE_OBJECT` has. Every other GC type keeps something
        // else in that word — an array's `length`, a closure's function
        // pointer, a Map's `size` — so `[1, 2] instanceof C` was true whenever
        // the length equalled (or chained to) `C`'s class id.
        if crate::gc_type_is_not_object!(gc_type) {
            return false_val;
        }

        if class_id == crate::error::CLASS_ID_ERROR {
            let obj_class_id = crate::object::class_registry::member_class_id((*obj_ptr).class_id);
            if extends_builtin_error(obj_class_id) {
                return true_val;
            }
        }

        // Check if the object's class_id matches directly
        let obj_class_id = (*obj_ptr).class_id;
        if class_id == crate::event_target::CLASS_ID_EVENT
            && obj_class_id == crate::event_target::CLASS_ID_CUSTOM_EVENT
        {
            return true_val;
        }
        // Walk the receiver's prototype shapes. #7575: the walk also follows
        // the generic-origin edge, so a dynamic RHS holding a generic class
        // (`const C = Gen; x instanceof C`) matches an instance of one of its
        // specializations.
        if super::shape_ancestry::class_shape_reaches(obj_ptr, class_id, true) {
            true_val
        } else {
            false_val
        }
    }
}
