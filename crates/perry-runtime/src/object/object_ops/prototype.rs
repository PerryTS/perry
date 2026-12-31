//! `Object.create`, `Object.getPrototypeOf`, and the globalThis-builtin lookup.
use super::super::native_module::native_module_namespace_default_prototype as namespace_default_prototype;
use super::*;
use crate::codegen_abi::LayoutWord;
use crate::object::class_handles::PrototypeRead;

/// Look up the canonical NaN-boxed value of a built-in constructor /
/// namespace stored on `globalThis` (the singleton populated by
/// `populate_global_this_builtins`). Used by `instance.constructor`
/// reads and by bare `Date`/`Array`/`Object` identifier resolution so
/// both forms produce the same closure-pointer value — that's what
/// `instance.constructor === Date` (date-fns's `constructFrom`,
/// drizzle's `is(value, ctor)` duck checks, ...) hinges on.
///
/// Returns NaN-boxed undefined if the name isn't one of the populated
/// built-ins or the singleton hasn't been initialized yet.
#[unsafe(no_mangle)]
pub extern "C" fn js_get_global_this_builtin_value(name_ptr: *const u8, name_len: usize) -> f64 {
    if name_ptr.is_null() || name_len == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let name_bytes = unsafe { std::slice::from_raw_parts(name_ptr, name_len) };
    // Invariant: callers pass the bytes of a Rust `&str` (codegen's interned
    // builtin name with its `len()`, or a runtime literal/static name), so
    // they are UTF-8 by construction.
    debug_assert!(
        std::str::from_utf8(name_bytes).is_ok(),
        "builtin name is not UTF-8"
    );
    let name = unsafe { std::str::from_utf8_unchecked(name_bytes) };
    // The singleton's shape owns the installed key. Borrow its spelling for
    // an ordinary data read instead of rematerializing a weak intern after
    // every collection. This shared lookup consults the live shape; stores,
    // deletions, accessors and prototype changes keep their ordinary semantics.
    // Identifier resolution: the global environment's binding object.
    builtin_value_in(crate::object::js_get_global_binding_object(), name)
}

/// [`js_get_global_this_builtin_value`] for a caller that names a declared
/// phase-A data global (`perry_abi::REALM_CORE_GLOBALS`) by a literal: the
/// realm's core is enough for it, so a two-phase realm is not completed for
/// the read. The entry is chosen at link time (`realm_core`); nothing looks
/// at the name per call. Any other name (phase B's, the global itself, an
/// accessor, a name the realm does not declare, a name that is not a
/// literal) goes to [`js_get_global_this_builtin_value`], the full entry: an
/// undeclared name's read can reach a getter on `Object.prototype`, which
/// must never see an incomplete global as `this`.
pub fn builtin_value_core(name: &'static str) -> f64 {
    debug_assert!(
        crate::codegen_abi::realm_core_global(name),
        "{name} is not a declared phase-A global"
    );
    builtin_value_in(super::super::global_this::realm_core(), name)
}

/// `global[name]`, the body of both by-name readers.
#[inline(always)]
fn builtin_value_in(global: f64, name: &str) -> f64 {
    if let Some(value) = unsafe {
        super::super::native_get::try_data_get_bytes(
            crate::value::JSValue::from_bits(global.to_bits()),
            name.as_bytes(),
        )
    } {
        // A by-name read gets the realm its name needs (the full entry, or
        // the core for a declared phase-A name), so it cannot see a slot
        // phase B has not bound.
        debug_assert_ne!(value.bits(), crate::codegen_abi::REALM_UNBOUND_POISON);
        return f64::from_bits(value.bits());
    }

    // A read that can invoke user code still owns its materialized key and
    // refreshes the registered global root across the allocating fallback.
    //
    // #7497: `globalThis` must be ROOTED across the key allocation, and its
    // address re-read AFTER it. `js_string_from_bytes` allocates a fresh
    // string on EVERY call (this lookup interns nothing), so it can trigger a
    // copying minor that evacuates the `globalThis` object. `THREAD_GLOBAL_THIS`
    // is a registered root and gets rewritten — but a raw `*const ObjectHeader`
    // already read out of it does not, and `js_object_get_field_by_name` then
    // dereferences retired from-space. That is the whole of #7497: every
    // element of a `Promise.all` runs `Promise.resolve`, which asks
    // `is_default_promise_constructor` for `globalThis.Promise` through here,
    // so one 50 000-element `Promise.all` performs 50 000 of these lookups and
    // one of them straddles the collection.
    let scope = crate::gc::RuntimeHandleScope::new();
    let global_handle = scope.root_nanbox_f64(global);
    // #9761: this lookup used to MINT the name string on every call — the
    // comment below still records why that allocation is a collection point.
    // It is now the canonical interned header, so the allocation happens once
    // per thread per name instead of once per lookup: on the compiled cc TUI
    // this single site was 133 MB of the 990 MB a 3300-character reply
    // allocates (every primitive method call asks for `globalThis.String`).
    let (key, global_this_f64) =
        global_handle.across_nanbox(|| crate::string::canonical_key(name.as_bytes()));
    let global_obj = crate::value::js_nanbox_get_pointer(global_this_f64) as *const ObjectHeader;
    if global_obj.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // Nothing between the re-read above and this call allocates, so
    // `global_obj` is still the post-collection address here.
    let value = js_object_get_field_by_name(global_obj, key);
    let bits = value.bits();
    f64::from_bits(bits)
}

/// Object.create(proto) — create an empty object with an owner-traced prototype.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_create(proto_value: f64) -> f64 {
    #[cfg(perry_contract_checks)]
    crate::contracts::object_create(proto_value);
    // #2816 prototype validation: only an object or `null` is permitted. A
    // Symbol is pointer-tagged but not an object, so reject it explicitly.
    let proto_jv = crate::value::JSValue::from_bits(proto_value.to_bits());
    let proto_is_symbol = unsafe { crate::symbol::js_is_symbol(proto_value) != 0 };
    // An ordinary object cell (the allocator's proof of the cell's type) is
    // an Object; the general admission below serves every other operand.
    let proto_ok = proto_jv.is_null()
        || (proto_jv.is_pointer()
            && !proto_is_symbol
            && unsafe {
                crate::value::addr_class::try_read_tracked_gc_header_of_type(
                    proto_jv.as_pointer::<u8>() as usize,
                    crate::gc::GC_TYPE_OBJECT,
                )
            }
            .is_some())
        || crate::proxy_hooks::proxy_is_proxy(proto_value) != 0
        || (!proto_is_symbol
            && (unsafe { value_is_object_like(proto_value) }
                || super::class_ref_id(proto_value).is_some()));
    if !proto_ok {
        // V8 renders the offending value: `... an Object or null: 5`.
        let rendered = unsafe { describe_value_for_type_error(proto_value) };
        throw_object_type_error_with_suffix(
            "Object prototype may only be an Object or null: ",
            &rendered,
        );
    }

    if proto_jv.is_null() {
        return crate::value::js_nanbox_pointer(
            crate::object::alloc_basic::object_alloc_created_null_proto() as i64,
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(proto_value);
    // Mark once, before allocation, and carry the stable scalar identity.
    // Non-object prototype kinds (Proxy, array, function, typed array) have
    // no serial and retain the existing unique-identity semantics.
    let serial = {
        let value = crate::value::JSValue::from_bits(proto.get_nanbox_u64());
        if value.is_pointer() {
            unsafe {
                crate::object::proto_validity::mark_object_as_prototype(
                    value.as_pointer::<ObjectHeader>() as usize,
                )
            }
        } else {
            None
        }
    };
    let birth = serial.map_or_else(crate::object::shapes::KeylessBirth::untracked, |proto_id| {
        // Marking may move the prototype; read its producer ShapeId
        // through the rooted value now, and carry only that scalar.
        let value = crate::value::JSValue::from_bits(proto.get_nanbox_u64());
        let producer = unsafe {
            crate::object::shapes::object_shape_stamp(value.as_pointer::<ObjectHeader>())
        };
        crate::object::shapes::keyless_birth_width(proto_id, producer)
    });
    let proto_id = serial.unwrap_or_else(crate::object::shapes::fresh_unique_proto_id);
    let born =
        crate::object::alloc_basic::object_alloc_created(&proto, proto_id, birth, LayoutWord(0));
    crate::value::js_nanbox_pointer(born as i64)
}

/// Object.getPrototypeOf(obj):
/// - For an INT32-tagged class ref (top16 == 0x7FFE) — return the parent
///   class ref via CLASS_REGISTRY's parent_class_id chain, or null at
///   the root. Drizzle's `is(value, type)` chain walks this.
/// - For an object instance with a registered class_id — return the
///   class ref. Conceptually JS returns `Class.prototype`; Perry doesn't
///   maintain prototype objects, but drizzle's chain consumes
///   `Object.getPrototypeOf(value).constructor`, and class_ref's
///   `.constructor` synthesizes back to the same class ref via the
///   constructor intercept (v0.5.746). So returning the class ref here
///   makes that chain produce `value.constructor` as Node would.
/// - Other receivers — null.
///   Refs #420 / #618 followup.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_prototype_of(obj_value: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_structure::operation(
        obj_value,
        0,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    ) {
        return value;
    }

    #[cfg(feature = "native-host-objects")]
    if crate::JSValue::from_bits(obj_value.to_bits()).is_any_string()
        && let Some(value) =
            crate::object::global_this::host_string_intrinsics::primitive_prototype(obj_value)
    {
        return value;
    }
    // A native realm's Error, Date and Promise cells answer their creation-realm
    // prototype. The other native families add their arms with their PRs.
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active()
        && obj_value.to_bits() & crate::value::TAG_MASK == crate::value::POINTER_TAG
    {
        let raw = (obj_value.to_bits() & crate::value::POINTER_MASK) as usize;
        if crate::object::global_this::host_binary_intrinsics::family(obj_value).is_some() {
            return crate::object::global_this::host_binary_intrinsics::prototype_of(obj_value)
                .unwrap_or_else(|| {
                    throw_object_type_error(b"Binary value lacks its creation-realm prototype")
                });
        }
        if crate::object::global_this::host_collection_intrinsics::family(obj_value).is_some() {
            return crate::object::global_this::host_collection_intrinsics::prototype_of(obj_value)
                .unwrap_or_else(|| {
                    throw_object_type_error(b"Collection lacks its creation-realm prototype")
                });
        }
        if crate::object::host_date_properties::owned(obj_value).is_some() {
            return crate::object::host_date_properties::prototype_of(obj_value).unwrap_or_else(
                || throw_object_type_error(b"Date lacks its creation-realm prototype"),
            );
        }
        if crate::object::global_this::host_error_intrinsics::owned_error(obj_value).is_some() {
            return crate::object::global_this::host_error_intrinsics::prototype_of(obj_value)
                .unwrap_or_else(|| {
                    throw_object_type_error(b"Error lacks its creation-realm prototype")
                });
        }
        if crate::gc::host_header(raw)
            .is_some_and(|h| unsafe { h.as_ref().obj_type == crate::gc::GC_TYPE_PROMISE })
        {
            return crate::object::global_this::host_promise_intrinsics::prototype_of(obj_value)
                .unwrap_or_else(|| {
                    throw_object_type_error(b"Promise lacks its creation-realm prototype")
                });
        }
    }

    // A default-link proof returns the realm's Object.prototype. It cannot
    // expose an iterator-family prototype, so it needs no exposure probes.
    // The intrinsic must already be complete: this arm cannot collect.
    let value = crate::JSValue::from_bits(obj_value.to_bits());
    if value.is_pointer() {
        let addr = value.as_pointer::<u8>() as usize;
        unsafe {
            if let Some(header) = crate::value::addr_class::try_read_gc_header(addr)
                && crate::gc_type_is_object!(header.obj_type)
                && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
                && header._reserved & crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO == 0
                && let Some(proto) = default_link_prototype(addr as *const ObjectHeader)
            {
                return proto;
            }
        }
    }
    let proto = get_prototype_of_resolved(obj_value);
    // #10086: this is the ONE place a prototype object reaches user code, so
    // it is also the only place the array-iterator prototype can escape to be
    // patched. Publishing here is what lets the `for…of` index loop and the
    // array-destructuring fast arm decline a possibly-patched
    // `%ArrayIteratorPrototype%.next`, which neither can observe otherwise.
    crate::object::iterator_prototypes::note_iterator_prototype_exposed(proto);
    proto
}

/// `net.Socket.prototype`, read from the same cached bound export that
/// user code sees as `net.Socket`, so the two are identical.
///
/// This is an ordinary `[[Get]]`, not a read of an already-installed dynamic
/// prop: the prototype object is created on first access, and a
/// `getPrototypeOf(socket)` can run before user code has ever read
/// `net.Socket.prototype`.
fn net_socket_prototype_value() -> f64 {
    native_export_prototype_value("net", "Socket")
}

/// The prototype of a node:http client handle: a recorded replacement, else
/// that of its class. `None` for any other handle.
fn http_client_handle_prototype(handle: u64) -> Option<f64> {
    let probe = crate::object::class_registry::http_client_handle_kind_probe()?;
    let (module, export) = match unsafe { probe(handle as i64) } {
        1 => ("http", "Agent"),
        2 => ("https", "Agent"),
        3 => ("http", "ClientRequest"),
        4 => ("http", "IncomingMessage"),
        _ => return None,
    };
    if let Some(bits) = crate::object::prototype_chain::object_static_prototype(handle as usize) {
        return Some(f64::from_bits(bits));
    }
    let proto = native_export_prototype_value(module, export);
    crate::value::JSValue::from_bits(proto.to_bits())
        .is_pointer()
        .then_some(proto)
}

/// `<module>.<export>.prototype`, read the same way as
/// [`net_socket_prototype_value`] so it is the object user code sees.
pub(crate) fn native_export_prototype_value(module: &str, export: &str) -> f64 {
    constructor_prototype_value(crate::object::bound_native_callable_export_value(
        module, export,
    ))
}

/// The `prototype` of the native constructor `ctor`, created on its first read.
pub fn constructor_prototype_value(ctor: f64) -> f64 {
    if !crate::value::JSValue::from_bits(ctor.to_bits()).is_pointer() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let addr = crate::value::js_nanbox_get_pointer(ctor) as usize;
    if crate::closure::is_closure_ptr(addr) {
        // SAFETY: just proven a live closure cell.
        if let Some(Some(proto)) =
            unsafe { crate::closure::shape::closure_own_prototype_by_shape(addr as *const _) }
        {
            return proto;
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(ctor);
    let key = b"prototype";
    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    crate::proxy::js_reflect_get(
        ctor.get_nanbox_f64(),
        key.get_nanbox_f64(),
        ctor.get_nanbox_f64(),
    )
}

/// The resolution itself; see [`js_object_get_prototype_of`].
/// The ordinary shape's resolved [[Prototype]] link. Structural writes mint
/// successor shapes, so rediscovering this identity through class metadata
/// cannot strengthen its proof. A missing realm default needs lazy resolution.
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` cell.
unsafe fn shape_link_prototype(obj: *const ObjectHeader, default_only: bool) -> Option<f64> {
    use crate::object::shapes as s;
    let record = s::shape_record_of_receiver((s::object_shape_stamp(obj)).0)?;
    link_of_record(obj, record, default_only)
}

/// [`shape_link_prototype`] from `obj`'s live record, already read.
#[inline(always)]
unsafe fn link_of_record(
    obj: *const ObjectHeader,
    record: crate::object::shapes::ShapeRecordRef,
    default_only: bool,
) -> Option<f64> {
    use crate::object::shapes as s;
    // An index store changes no link: `OrdinaryIndexed` reads its link as
    // the ordinary layouts do.
    if !record.object_kind().is_ordinary_family() || record.weak_collection_brand().is_some() {
        return None;
    }
    let pid = record.proto_id();
    if default_only && pid != s::PROTO_ID_DEFAULT {
        return None;
    }
    let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || (*header)._reserved & crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO != 0
    {
        return None;
    }
    if pid == s::PROTO_ID_NULL {
        return Some(f64::from_bits(crate::value::TAG_NULL));
    }
    if pid == s::PROTO_ID_RECORD_HELD {
        // The caller materialized an unobserved original first
        // (`generator_observe_record_prototype`).
        return Some(f64::from_bits(s::object_prototype_word(obj)));
    }
    if pid != s::PROTO_ID_DEFAULT {
        if pid >= s::PROTO_ID_CLASS {
            return if pid < s::PROTO_ID_MIXED {
                class_link_prototype(obj, record)
            } else {
                None
            };
        }
        let word = s::object_prototype_word(obj);
        return (word != 0).then_some(f64::from_bits(word));
    }
    let proto = crate::object::prototype_chain::realm_default_prototype_addr(obj as usize);
    (proto != 0 && proto != obj as usize)
        .then(|| f64::from_bits(crate::value::js_nanbox_pointer(proto as i64).to_bits()))
}

/// DYNP E3: the [[Prototype]] link of an ordinary layout object as its shape
/// states it, read from `obj`'s live record, already read by a caller that
/// tests the same record (the for-in walk: one record per level). `None`: the
/// shape does not state it (exotic kinds, a held record prototype, an unbuilt
/// class holder, an unresolved realm default); the caller takes the generic
/// walk.
///
/// # Safety
/// `obj` is a live `GC_TYPE_OBJECT` cell; `record` is `obj`'s live record.
pub(crate) unsafe fn structural_prototype_link_of(
    obj: *const ObjectHeader,
    record: crate::object::shapes::ShapeRecordRef,
) -> Option<f64> {
    if record.proto_id() == crate::object::shapes::PROTO_ID_RECORD_HELD {
        return None;
    }
    link_of_record(obj, record, false)
}

/// [`shape_link_prototype`] of a CLASS identity `pid`: a recorded prototype
/// first, else the identity's word, which names the class's prototype holder
/// once it is built (the prototype funnel publishes it before any shape names
/// the identity), the rule the layout probe's `link_of` reads. The record
/// already holds that word's cell (`prototype_word`). A declared but unbuilt
/// holder (`undefined`) keeps the lazy resolution. Out of line, so the other
/// identities' answers stay as they were.
///
/// # Safety
/// As [`shape_link_prototype`]; `record` is `obj`'s live record, of a CLASS
/// identity.
#[inline(never)]
unsafe fn class_link_prototype(
    obj: *const ObjectHeader,
    record: crate::object::shapes::ShapeRecordRef,
) -> Option<f64> {
    let holder = record.prototype_word();
    if !crate::value::JSValue::from_bits(holder).is_pointer() {
        // Unbuilt: the lazy resolution builds it (and reads any recorded
        // prototype itself).
        return None;
    }
    let word = crate::object::shapes::object_prototype_word(obj);
    Some(f64::from_bits(if word != 0 { word } else { holder }))
}

// Only the realm default may bypass js_object_get_prototype_of's exposure
// publication. Serial links (notably iterator prototypes) use its full exit.
unsafe fn default_link_prototype(obj: *const ObjectHeader) -> Option<f64> {
    shape_link_prototype(obj, true)
}

/// `%Promise.prototype%` of this realm, the [[Prototype]] of every
/// unrelinked `GC_TYPE_PROMISE` cell.
fn promise_intrinsic_prototype() -> Option<f64> {
    let proto = crate::object::builtin_prototype_value("Promise");
    crate::value::JSValue::from_bits(proto.to_bits())
        .is_pointer()
        .then_some(proto)
}

/// The prototype of a registry handle, `null` for one without a class.
pub(crate) fn handle_prototype(raw_addr: u64, read: PrototypeRead) -> f64 {
    if let Some(proto) = provider_handle_prototype(raw_addr) {
        return proto;
    }
    // A method call finds what a replaced prototype has after the native methods.
    if read == PrototypeRead::Observed
        && let Some(bits) =
            crate::object::prototype_chain::object_static_prototype(raw_addr as usize)
    {
        return f64::from_bits(bits);
    }
    if let Some(dispatch) = super::super::class_registry::handle_prototype_dispatch() {
        let proto = unsafe { dispatch(raw_addr as i64, read == PrototypeRead::MethodCall) };
        if proto.to_bits() != crate::value::TAG_UNDEFINED {
            return proto;
        }
    }
    f64::from_bits(crate::value::TAG_NULL)
}

/// The prototype of a fetch, net or http handle.
fn provider_handle_prototype(raw_addr: u64) -> Option<f64> {
    // WHATWG fetch values are registry handles rather than heap
    // ObjectHeaders, but they still have the intrinsic prototype for
    // their interface.  Axios walks this chain to distinguish a
    // Headers iterable from a plain record; returning null here made
    // it copy zero response headers even though `headers.entries()`
    // itself worked.
    if let Some(probe) = super::super::fetch_handle_kind_probe() {
        let builtin = match unsafe { probe(raw_addr as usize) } {
            1 => Some("Response"),
            2 => Some("Request"),
            4 => Some("Blob"),
            5 => Some("File"),
            6 => Some("FormData"),
            _ => None,
        };
        if let Some(name) = builtin {
            let proto = crate::object::builtin_prototype_value(name);
            if proto.to_bits() != crate::value::TAG_UNDEFINED {
                return Some(proto);
            }
        }
    }
    // A live `net.Socket` is a registry handle too. `instanceof
    // net.Socket` already recognises it through the provider's probe
    // (bundled or external net), but this path answered `null`, so
    // `Object.getPrototypeOf(socket).constructor` threw. undici's
    // `util.destroy(socket, err)` does exactly that on every socket
    // error path, which masked the real error with
    // "Cannot read properties of null (reading 'constructor')".
    let is_net_socket = super::super::class_registry::net_socket_handle_probe()
        .map(|probe| unsafe { probe(raw_addr as i64) })
        .unwrap_or(false);
    if is_net_socket {
        let proto = net_socket_prototype_value();
        if crate::value::JSValue::from_bits(proto.to_bits()).is_pointer() {
            return Some(proto);
        }
    }
    // Registry-backed HTTP messages inherit their Node prototype unless
    // user code recorded a replacement (including null).
    if let Some(proto) = crate::object::http_handle_prototype::of_handle(raw_addr as usize) {
        return Some(proto);
    }
    http_client_handle_prototype(raw_addr)
}

pub(crate) fn get_prototype_of_resolved(obj_value: f64) -> f64 {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    // #2820: `Object.getPrototypeOf(null | undefined)` throws TypeError
    // (`Cannot convert undefined or null to object`). Class refs and heap
    // objects fall through to the existing resolution below.
    {
        let jv = crate::value::JSValue::from_bits(obj_value.to_bits());
        if jv.is_null() || jv.is_undefined() {
            throw_object_type_error(b"Cannot convert undefined or null to object");
        }
        if jv.is_pointer() {
            // A generator instance's record may name an original prototype
            // nothing has materialized: the program observes it here.
            crate::object::generator_observe_record_prototype(obj_value);
            let addr = jv.as_pointer::<ObjectHeader>();
            if crate::value::addr_class::is_plausible_heap_addr(addr as usize) {
                // Rule 3: a live ordinary ShapeId proves this cell's layout.
                // Arrays, closures, handles, class and exotic identities
                // decline without consulting their registries on this arm.
                let id = unsafe { (*addr).shape_word() };
                if crate::codegen_abi::is_ordinary_record_word(id)
                    && let Some(proto) = unsafe { shape_link_prototype(addr, false) }
                {
                    return proto;
                }
            }
        }
    }
    // A Proxy is a small registered id, NOT a heap object — the handle path
    // below would mis-read it and return `null`. Route it to the proxy
    // `[[GetPrototypeOf]]` (handler trap, else the target's prototype) so
    // `Object.getPrototypeOf(proxy)` matches the target. drizzle aliases columns
    // as `new Proxy(column, …)` and `is(value, type)` reads
    // `getPrototypeOf(value).constructor`, which crashed on `null.constructor`.
    if crate::proxy_hooks::proxy_is_proxy(obj_value) != 0 {
        return crate::proxy_hooks::proxy_get_prototype_of(obj_value);
    }
    // A Temporal value is a NaN-boxed opaque cell, not an `ObjectHeader` — the
    // heap-object resolution below would deref its boxed payload as a class id
    // and crash. Its reflective prototype IS `Temporal.<Type>.prototype`, and
    // `assert.sameValue(Object.getPrototypeOf(result), construct.prototype)`
    // (the test262 subclassing-ignored shape) requires that object, not `null`.
    // Resolve it via the live namespace; fall back to `null` only if Temporal
    // isn't reachable. (#5587)
    if crate::temporal::is_temporal_value(obj_value) {
        if let Some(kind) = crate::temporal::temporal_kind(obj_value) {
            let proto = crate::temporal::hooked::kind_prototype(kind);
            if crate::value::JSValue::from_bits(proto.to_bits()).is_pointer() {
                return proto;
            }
        }
        return f64::from_bits(TAG_NULL);
    }
    // ES2015 ToObject(primitive): `Object.getPrototypeOf(0 | "s" | true |
    // 1n | sym)` resolves to the wrapper class prototype, not a TypeError /
    // null (15.2.3.2-1*).
    {
        let jv = crate::value::JSValue::from_bits(obj_value.to_bits());
        let wrapper = if jv.is_number() {
            Some("Number")
        } else if jv.is_any_string() {
            Some("String")
        } else if jv.is_bool() {
            Some("Boolean")
        } else if jv.is_bigint() {
            Some("BigInt")
        } else if unsafe { crate::symbol::js_is_symbol(obj_value) } != 0 {
            Some("Symbol")
        } else {
            None
        };
        if let Some(name) = wrapper {
            let proto = crate::object::builtin_prototype_value(name);
            if proto.to_bits() != crate::value::TAG_UNDEFINED {
                return proto;
            }
            return f64::from_bits(TAG_NULL);
        }
    }
    let bits = obj_value.to_bits();
    let top16 = bits >> 48;
    if top16 == (crate::value::HANDLE_TAG >> 48) {
        let raw_addr = bits & 0x0000_FFFF_FFFF_FFFF;
        return handle_prototype(raw_addr, PrototypeRead::Observed);
    }
    let collection_prototype = |addr: usize| -> Option<f64> {
        if crate::map::is_registered_map(addr) {
            let proto = crate::object::builtin_prototype_value("Map");
            if proto.to_bits() != crate::value::TAG_UNDEFINED {
                return Some(proto);
            }
        }
        if crate::set::is_registered_set(addr) {
            let proto = crate::object::builtin_prototype_value("Set");
            if proto.to_bits() != crate::value::TAG_UNDEFINED {
                return Some(proto);
            }
        }
        // #5834: WeakMap/WeakSet instances are `GC_TYPE_OBJECT`s stamped with
        // a reserved `class_id` (CLASS_ID_WEAKMAP/CLASS_ID_WEAKSET), not a
        // registered declared-class id, so the generic class-id prototype
        // walk further down never resolves them and instance receivers fell
        // through to `return obj_value` (i.e. `getPrototypeOf(wm) === wm`).
        // `weak_class_id_from_receiver` pre-validates the address via the
        // GC-header read (safe for a garbage/foreign pointer) before
        // comparing `class_id`, matching the `is_registered_map`/
        // `is_registered_set` safety bar above.
        let receiver = crate::value::js_nanbox_pointer(addr as i64);
        let class_id = crate::object::weak_class_id_from_receiver(receiver)?;
        // A weak brand is independent of [[Prototype]]. A subclass or a
        // relinked intrinsic uses its own shape edge before the intrinsic.
        if let Some(proto) = super::super::prototype_chain::object_static_prototype(addr) {
            return Some(f64::from_bits(proto));
        }
        let object = addr as *const ObjectHeader;
        if let Some(header) = unsafe { crate::value::addr_class::try_read_gc_header(addr) }
            && crate::gc_type_is_object!(header.obj_type)
        {
            let cid = unsafe { (*object).class_id };
            if super::super::is_class_id_registered(cid) {
                return Some(super::class_decl_prototype_value(cid));
            }
        }
        {
            let name = if class_id == crate::weakref::CLASS_ID_WEAKMAP {
                "WeakMap"
            } else {
                "WeakSet"
            };
            let proto = crate::object::builtin_prototype_value(name);
            if proto.to_bits() != crate::value::TAG_UNDEFINED {
                return Some(proto);
            }
        }
        None
    };
    let buffer_backed_prototype = |addr: usize| -> Option<f64> {
        // A native ArrayBuffer/SharedArrayBuffer constructed with a distinct
        // newTarget (subclassing / Reflect.construct) records that custom
        // [[Prototype]] in the same side table as typed arrays, and so does
        // `Object.setPrototypeOf`, `null` included. Honor it before falling
        // back to the intrinsic buffer prototype.
        if let Some(proto_bits) = super::super::prototype_chain::object_static_prototype(addr) {
            return Some(f64::from_bits(proto_bits));
        }
        let name = if crate::buffer::is_array_buffer(addr) {
            "ArrayBuffer"
        } else if crate::buffer::is_shared_array_buffer(addr) {
            "SharedArrayBuffer"
        } else {
            return None;
        };
        let proto = crate::object::builtin_prototype_value(name);
        if proto.to_bits() != crate::value::TAG_UNDEFINED {
            Some(proto)
        } else {
            None
        }
    };
    let node_buffer_prototype = |addr: usize| -> Option<f64> {
        if !crate::buffer::is_node_buffer(addr) {
            return None;
        }
        // A link recorded by `Object.setPrototypeOf`, `null` included, wins.
        if let Some(proto_bits) = super::super::prototype_chain::object_static_prototype(addr) {
            return Some(f64::from_bits(proto_bits));
        }
        let proto = crate::object::builtin_prototype_value("Buffer");
        if proto.to_bits() != crate::value::TAG_UNDEFINED {
            Some(proto)
        } else {
            None
        }
    };
    let buffer_backed_uint8array_prototype = |addr: usize| -> Option<f64> {
        if !crate::buffer::is_uint8array_buffer(addr) {
            return None;
        }
        let proto = crate::object::builtin_prototype_value("Uint8Array");
        if proto.to_bits() != crate::value::TAG_UNDEFINED {
            Some(proto)
        } else {
            None
        }
    };
    let typed_array_instance_prototype = |addr: usize| -> Option<f64> {
        let kind = crate::typedarray_hook_slots::lookup_typed_array_kind(addr)?;
        // A `Reflect.construct(TA, …, newTarget)` view with a custom
        // `[[Prototype]]` (spec `GetPrototypeFromConstructor`) resolves to the
        // recorded prototype rather than the default per-kind prototype. The
        // link is stored in the GC-tracked static-prototype side table; an
        // explicit `null` is a link too.
        if let Some(proto_bits) = super::super::prototype_chain::object_static_prototype(addr) {
            return Some(f64::from_bits(proto_bits));
        }
        let proto = crate::object::builtin_prototype_value(
            crate::typedarray_hook_slots::name_for_kind(kind),
        );
        if proto.to_bits() != crate::value::TAG_UNDEFINED {
            Some(proto)
        } else {
            None
        }
    };
    let function_prototype_or_null = || {
        #[cfg(feature = "native-host-objects")]
        if let Some(bits) =
            crate::object::global_this::host_core_intrinsics::default_prototype_for_owner(
                (obj_value.to_bits() & crate::value::POINTER_MASK) as usize,
                1,
            )
        {
            return f64::from_bits(bits);
        }
        let proto = crate::object::builtin_prototype_value("Function");
        if proto.to_bits() != crate::value::TAG_UNDEFINED {
            proto
        } else {
            f64::from_bits(TAG_NULL)
        }
    };
    // Class constructors own their actual parent edge. The definition-time
    // native parent need not appear in the legacy override/parent tables.
    if let Some(class_id) = crate::object::class_value::class_value_id(obj_value) {
        let parent = crate::object::class_value::class_prototype_addr(class_id);
        return if parent == 0 {
            f64::from_bits(TAG_NULL)
        } else {
            crate::value::js_nanbox_pointer(parent as i64)
        };
    }
    // Heap-pointer receiver — return the input value itself. For
    // class-id-tagged instances, `.constructor` then returns the class
    // ref (via the constructor intercept in js_object_get_field_by_name,
    // v0.5.746), making `getPrototypeOf(v).constructor === v.constructor`.
    // For object literals / arrays / other non-class-tagged heap values,
    // `.constructor` returns undefined, which collapses drizzle's
    // `if (cls)` chain to false safely (instead of throwing on
    // `null.constructor` if we returned null). Drizzle's
    // `is(value, type)` chain calls this on every chunk including
    // arrays of values, so the array case is load-bearing.
    //
    // Two NaN-shapes cover the heap-pointer case:
    //  - top16 == 0x7FFD: NaN-boxed POINTER_TAG (typical function-local).
    //  - top16 == 0x0000 with raw_addr large enough: module-level object
    //    literals get stored as raw I64 pointers (no NaN-boxing) per the
    //    "Module-level variables" note in CLAUDE.md, so we accept that
    //    form here too.
    // The receiver itself, for the self-prototype fallbacks.
    let self_value;
    if top16 == 0x7FFD {
        let raw_addr = bits & 0x0000_FFFF_FFFF_FFFF;
        // #9304: ArrayHeader growth leaves aliases pointing at a forwarding
        // stub while the address-keyed [[Prototype]] entry follows the live
        // allocation. Canonicalize before any registry lookup.
        let raw_addr = crate::value::resolve_forwarding(raw_addr as usize) as u64;
        if raw_addr != 0 && raw_addr >= (crate::gc::GC_HEADER_SIZE as u64) + 0x1000 {
            if let Some(proto) = typed_array_instance_prototype(raw_addr as usize) {
                return proto;
            }
            if let Some(proto) = buffer_backed_prototype(raw_addr as usize) {
                return proto;
            }
            if let Some(proto) = node_buffer_prototype(raw_addr as usize) {
                return proto;
            }
            if let Some(proto) = buffer_backed_uint8array_prototype(raw_addr as usize) {
                return proto;
            }
            if let Some(proto) = collection_prototype(raw_addr as usize) {
                return proto;
            }
            // #2820: an explicit `Object.setPrototypeOf(obj, proto)` recorded
            // in the side-table takes precedence — return exactly what was set
            // (including `null`).
            if let Some(proto_bits) =
                super::super::prototype_chain::object_static_prototype(raw_addr as usize)
            {
                return f64::from_bits(proto_bits);
            }
            if let Some(parent) =
                crate::object::native_module::buffer_intrinsic_prototype_parent(raw_addr as usize)
            {
                return parent;
            }
            unsafe {
                let obj = raw_addr as *const ObjectHeader;
                let gc = gc_header_for(obj);
                // #1175: objects with a null prototype (Object.create(null),
                // querystring.parse, linked to null): their shape says so.
                if (*gc).obj_type == crate::gc::GC_TYPE_OBJECT
                    && crate::object::shapes::object_prototype_is_null(obj)
                {
                    return f64::from_bits(TAG_NULL);
                }
                // A RegExp's internal prototype does not depend on its
                // observable constructor property. Resolve it before the
                // generic constructor probe, which would recurse through Get.

                // #2145: per-kind typed-array `.prototype` objects share a
                // single `%TypedArray%.prototype` parent. Resolved off the
                // cached intrinsic pointer (also a GC root) so the chain holds
                // through copying GC.
                // Bit 8 means "per-kind TypedArray prototype" only on a
                // `GC_TYPE_OBJECT`; on an array it is `GC_ARRAY_KEY_ATTRS`.
                if crate::gc_type_is_object!((*gc).obj_type)
                    && (*gc)._reserved & crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO != 0
                {
                    let p = crate::object::typed_array_intrinsic_proto_ptr();
                    if !p.is_null() {
                        return f64::from_bits(crate::value::js_nanbox_pointer(p as i64).to_bits());
                    }
                }
                if (*gc).obj_type == crate::gc::GC_TYPE_ERROR {
                    let err = raw_addr as *const crate::error::ErrorHeader;
                    if let Some(proto) = error_kind_prototype_value((*err).error_kind) {
                        return proto;
                    }
                }
                // A Date cell inherits from the realm's `%Date.prototype%` (a
                // relinked one returned above), whatever stands there under
                // `constructor`: the probe below would run a getter.
                if (*gc).obj_type == crate::gc::GC_TYPE_DATE_CELL {
                    return super::super::builtin_prototype_value("Date");
                }
                // A promise cell inherits from the realm's `%Promise.prototype%`
                // (a relinked one returned above), never from whatever the
                // `constructor` probe below finds under `globalThis.Promise`.
                if (*gc).obj_type == crate::gc::GC_TYPE_PROMISE
                    && let Some(proto) = promise_intrinsic_prototype()
                {
                    return proto;
                }
                // Neither does a Date: its own `constructor` is not its prototype.
                if (*gc).obj_type == crate::gc::GC_TYPE_DATE_CELL {
                    return crate::date_hook_slots::date_cell_prototype(obj_value);
                }
                if crate::gc_type_is_array!((*gc).obj_type)
                    && let Some(proto) =
                        super::super::array_get_prototype_of_addr(raw_addr as usize)
                {
                    return proto;
                }
                // #489 / #2145: a function/constructor receiver has no
                // walkable [[Prototype]] in Perry's model UNLESS its
                // closure-static-prototype side-table has been set
                // (`Object.setPrototypeOf(closure, parent)` — effect's
                // TagClass and Perry's `%TypedArray%`-chain typed-array
                // constructors use this). Returning the recorded parent
                // satisfies drizzle's `cls = getPrototypeOf(cls)` walk
                // (which terminates when the parent has no further
                // recorded proto) and the test262 `__proto__` chain. When
                // no static prototype is recorded, return null to break
                // the would-be `getPrototypeOf(cls) === cls` self-cycle.
                if (*gc).obj_type == crate::gc::GC_TYPE_CLOSURE {
                    // An unborn lazy builtin constructor links to its parent in its birth.
                    crate::object::birth_unborn_family_of(raw_addr as usize);
                    if let Some(proto_bits) =
                        crate::closure::closure_static_prototype(raw_addr as usize)
                    {
                        return f64::from_bits(proto_bits);
                    }
                    // #3664: a generator/async-generator function's
                    // [[Prototype]] is `%Generator%` / `%AsyncGenerator%`.
                    if let Some(proto) =
                        crate::object::generator_function_proto_of(raw_addr as usize)
                    {
                        return proto;
                    }
                    return function_prototype_or_null();
                }
                // #9502: a fresh class value is a constructor, not an instance
                // of its template. Its [[Prototype]] is the evaluated parent;
                // `.prototype` is a separate object with a separate chain.
                if super::super::class_registry::is_class_object_ptr(obj as *const u8) {
                    return super::super::class_registry::class_object_birth_prototype(obj);
                }
                // Arguments' private header identity describes their tail,
                // never a constructor prototype. Explicit links were handled
                // above; an untouched arguments object uses Object.prototype.
                if crate::gc_type_is_object!((*gc).obj_type)
                    && (*gc)._reserved & crate::gc::OBJ_FLAG_ARGUMENTS != 0
                {
                    return namespace_default_prototype();
                }
                // Fast [[Prototype]] for a DECLARED-class instance: resolve
                // directly from the class id instead of the generic
                // `constructor_dynamic_prototype` probe, which reads the
                // `constructor` field by name and therefore does a LINEAR scan
                // over the instance's own keys (O(own-key-count)) before missing
                // and continuing to the prototype. On a wide build —
                // `const o = new C(); for (i) o["k"+i] = i` — that scan grows by
                // one each iteration, making any reflective getPrototypeOf on the
                // instance O(n²). The class-id table at line ~2810 below already
                // returns this exact prototype for the same instances; hoisting it
                // here is semantically identical (same declared-class prototype
                // object) but O(1). Gated on a REAL declared class id only
                // (`class_decl_prototype_value_for_instance_class` returns None for
                // class_id 0 / anonymous-shape / unregistered ids), so synthetic
                // function-ctor instances and plain objects keep the existing
                // `constructor`-based resolution unchanged.
                // The descriptor fixed the receiver's prototype role at birth.
                // Its shape and published holder select a declared instance
                // without an anonymous class-id membership lookup.
                let instance_class_id = (*obj).class_id;
                if crate::gc_type_is_object!((*gc).obj_type)
                    && instance_class_id != 0
                    && super::super::shapes::receiver_has_class_identity(obj)
                    && let Some(proto) =
                        super::super::class_registry::class_decl_prototype_value_for_instance_class(
                            (*obj).class_id,
                        )
                {
                    return proto;
                }
                // #10478: `Object.create(proto)` (and a plain-function `new
                // F()`) records the exact `[[Prototype]]` object under the
                // instance's SYNTHETIC class id. That link is authoritative, so
                // prefer it over the `constructor`-derived guess below, which
                // reads `obj.constructor` and answers `ctor.prototype`. The
                // guess only happened to miss while an `Object.create` result's
                // inherited `constructor` resolved to a bogus class ref; once it
                // correctly answers `Object` / `A`, the guess returns
                // `Object.prototype` / `A.prototype` and drops `proto` itself —
                // with its inherited accessors, descriptors and non-writable
                // slots. (The same lookup runs further down for receivers that
                // reach it; this one only moves it ahead of the guess.)
                if crate::gc_type_is_object!((*gc).obj_type) {
                    let synth_proto =
                        super::super::class_registry::synthetic_class_prototype_object(
                            (*obj).class_id,
                        );
                    if !synth_proto.is_null() && synth_proto as usize != raw_addr as usize {
                        return f64::from_bits(
                            crate::value::js_nanbox_pointer(synth_proto as i64).to_bits(),
                        );
                    }
                }
                // A plain object whose ShapeId records the realm's default
                // link: the shape IS the answer (`%Object.prototype%`), the
                // same fact every inherited read of it rests on. The
                // `constructor`-derived guess below reads `obj.constructor`
                // by name and then the constructor's `prototype`, on every
                // `instanceof` hop.
                if crate::gc_type_is_object!((*gc).obj_type)
                    && ((*obj).class_id == 0 || super::super::shapes::object_is_plain_record(obj))
                    && let Some(proto) = default_link_prototype(obj)
                {
                    return proto;
                }
                // A module's namespace object (`require("path")` etc.) is an
                // ordinary object whose [[Prototype]] is %Object.prototype% (or
                // null, for the constant tables): NOT itself, so turbopack's
                // `interopEsm` proto-chain walk ends. A link the program set was
                // returned above. The `constructor` guess below asks every
                // export table of the module for a name none of them has.
                if super::super::native_module::is_module_namespace(obj) {
                    return super::super::native_module::native_module_namespace_initial_prototype(
                        obj,
                    );
                }
                // Both reads can collect: everything below reads the receiver
                // at its reloaded address.
                let mut obj = obj;
                if let Some(proto) = constructor_dynamic_prototype(&mut obj) {
                    return proto;
                }
                let raw_addr = obj as u64;
                let gc = gc_header_for(obj);
                self_value = crate::value::js_nanbox_pointer(obj as i64);
                if crate::gc_type_is_object!((*gc).obj_type)
                    && ((*obj).class_id == 0 || super::super::shapes::object_is_plain_record(obj))
                {
                    if let Some(proto_bits) =
                        super::super::prototype_chain::default_object_prototype_for_owner(
                            raw_addr as usize,
                        )
                    {
                        return f64::from_bits(proto_bits);
                    }
                    return f64::from_bits(TAG_NULL);
                }
                // Built-in iterator instances (Array/Map/Set/String iterators)
                // share a `%...IteratorPrototype%` singleton. Their instances
                // normally carry it as a recorded static prototype (returned
                // above), but resolve by class id too so the chain holds even if
                // the static-prototype side-table entry was dropped.
                if crate::gc_type_is_object!((*gc).obj_type) {
                    if let Some(proto) =
                        super::super::iterator_prototype_for_class_id((*obj).class_id)
                    {
                        return proto;
                    }
                    if super::super::shapes::receiver_has_class_identity(obj)
                        && let Some(proto) =
                            super::super::class_registry::class_decl_prototype_value_for_instance_class(
                                (*obj).class_id,
                            )
                        {
                            return proto;
                        }
                    // #3986: `Object.create(proto)` and `new F()` (a plain
                    // function ctor, whose instances carry a synthetic
                    // function-prototype class id) record the actual
                    // [[Prototype]] object pointer in CLASS_PROTOTYPE_OBJECTS
                    // keyed by that synthetic class id. Return the exact stored
                    // pointer so `Object.getPrototypeOf(o) === proto` holds by
                    // identity (test262 built-ins/Object/create/15.2.3.5-*,
                    // S9.9 ToObject identity). Declared ES classes use the
                    // separate CLASS_DECL_PROTOTYPE_OBJECTS table handled just
                    // above, so this does not perturb the
                    // `getPrototypeOf(instance) === instance` model their
                    // `.constructor` resolution relies on. Without this the
                    // synthetic-class instance fell through to the
                    // `return obj_value` self-prototype fallback below.
                    let synth_proto =
                        super::super::class_registry::class_prototype_object((*obj).class_id);
                    if !synth_proto.is_null() {
                        return f64::from_bits(
                            crate::value::js_nanbox_pointer(synth_proto as i64).to_bits(),
                        );
                    }
                }
                // Its instances (`new assert.Assert()`) share the class id; one
                // whose `constructor` named no prototype still ends its chain.
                if (*obj).class_id == super::super::native_module::NATIVE_MODULE_CLASS_ID {
                    return super::super::native_module::native_module_namespace_initial_prototype(
                        obj,
                    );
                }
                if let Some(proto) = super::host_prototype::native_host_prototype((*obj).class_id) {
                    return proto;
                }
            }
            return self_value;
        }
    }
    if top16 == 0 && bits >= (crate::gc::GC_HEADER_SIZE as u64) + 0x1000 {
        // Module-level arrays use raw pointers and need the same canonical key.
        let bits = crate::value::resolve_forwarding(bits as usize) as u64;
        if let Some(proto) = typed_array_instance_prototype(bits as usize) {
            return proto;
        }
        if let Some(proto) = buffer_backed_prototype(bits as usize) {
            return proto;
        }
        if let Some(proto) = node_buffer_prototype(bits as usize) {
            return proto;
        }
        if let Some(proto) = buffer_backed_uint8array_prototype(bits as usize) {
            return proto;
        }
        if let Some(proto) = collection_prototype(bits as usize) {
            return proto;
        }
        // #2820: explicit setPrototypeOf side-table takes precedence.
        if let Some(proto_bits) =
            super::super::prototype_chain::object_static_prototype(bits as usize)
        {
            return f64::from_bits(proto_bits);
        }
        if let Some(parent) =
            crate::object::native_module::buffer_intrinsic_prototype_parent(bits as usize)
        {
            return parent;
        }
        unsafe {
            let obj = bits as *const ObjectHeader;
            let gc = gc_header_for(obj);
            if (*gc).obj_type == crate::gc::GC_TYPE_OBJECT
                && crate::object::shapes::object_prototype_is_null(obj)
            {
                return f64::from_bits(TAG_NULL);
            }

            // Bit 8 means "per-kind TypedArray prototype" only on a
            // `GC_TYPE_OBJECT`; on an array it is `GC_ARRAY_KEY_ATTRS`.
            if crate::gc_type_is_object!((*gc).obj_type)
                && (*gc)._reserved & crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO != 0
            {
                let p = crate::object::typed_array_intrinsic_proto_ptr();
                if !p.is_null() {
                    return f64::from_bits(crate::value::js_nanbox_pointer(p as i64).to_bits());
                }
            }
            if (*gc).obj_type == crate::gc::GC_TYPE_ERROR {
                let err = bits as *const crate::error::ErrorHeader;
                if let Some(proto) = error_kind_prototype_value((*err).error_kind) {
                    return proto;
                }
            }
            if (*gc).obj_type == crate::gc::GC_TYPE_DATE_CELL {
                return super::super::builtin_prototype_value("Date");
            }
            if (*gc).obj_type == crate::gc::GC_TYPE_PROMISE
                && let Some(proto) = promise_intrinsic_prototype()
            {
                return proto;
            }
            if crate::gc_type_is_array!((*gc).obj_type)
                && let Some(proto) = super::super::array_get_prototype_of_addr(bits as usize)
            {
                return proto;
            }
            // #489 / #2145: function/constructor receiver — see the
            // 0x7FFD branch above. Return the recorded static
            // prototype if any, else null to break the chain-walk
            // self-cycle.
            if (*gc).obj_type == crate::gc::GC_TYPE_CLOSURE {
                crate::object::birth_unborn_family_of(bits as usize);
                if let Some(proto_bits) = crate::closure::closure_static_prototype(bits as usize) {
                    return f64::from_bits(proto_bits);
                }
                // #3664: generator/async-generator [[Prototype]] resolution.
                if let Some(proto) = crate::object::generator_function_proto_of(bits as usize) {
                    return proto;
                }
                return function_prototype_or_null();
            }
            if crate::gc_type_is_object!((*gc).obj_type)
                && (*gc)._reserved & crate::gc::OBJ_FLAG_ARGUMENTS != 0
            {
                return namespace_default_prototype();
            }
            // As above: the receiver is re-read at its reloaded address.
            let mut obj = obj;
            if let Some(proto) = constructor_dynamic_prototype(&mut obj) {
                return proto;
            }
            let bits = obj as u64;
            let gc = gc_header_for(obj);
            self_value = f64::from_bits(bits);
            if crate::gc_type_is_object!((*gc).obj_type)
                && ((*obj).class_id == 0 || super::super::shapes::object_is_plain_record(obj))
            {
                if let Some(proto_bits) =
                    super::super::prototype_chain::default_object_prototype_for_owner(bits as usize)
                {
                    return f64::from_bits(proto_bits);
                }
                return f64::from_bits(TAG_NULL);
            }
            if crate::gc_type_is_object!((*gc).obj_type) {
                if let Some(proto) = super::super::iterator_prototype_for_class_id((*obj).class_id)
                {
                    return proto;
                }
                if super::super::shapes::receiver_has_class_identity(obj)
                    && let Some(proto) =
                        super::super::class_registry::class_decl_prototype_value_for_instance_class(
                            (*obj).class_id,
                        )
                {
                    return proto;
                }
                // #3986: `Object.create(proto)` and `new F()` (a plain
                // function ctor, whose instances carry a synthetic
                // function-prototype class id) record the actual
                // [[Prototype]] object pointer in CLASS_PROTOTYPE_OBJECTS
                // keyed by that synthetic class id. Return the exact stored
                // pointer so `Object.getPrototypeOf(o) === proto` holds by
                // identity (test262 built-ins/Object/create/15.2.3.5-*,
                // S9.9 ToObject identity). Declared ES classes use the
                // separate CLASS_DECL_PROTOTYPE_OBJECTS table handled just
                // above, so this does not perturb the
                // `getPrototypeOf(instance) === instance` model their
                // `.constructor` resolution relies on. Without this the
                // synthetic-class instance fell through to the
                // `return obj_value` self-prototype fallback below.
                let synth_proto =
                    super::super::class_registry::class_prototype_object((*obj).class_id);
                if !synth_proto.is_null() {
                    return f64::from_bits(
                        crate::value::js_nanbox_pointer(synth_proto as i64).to_bits(),
                    );
                }
                // A native-module namespace object (`require("path")` etc.,
                // class_id NATIVE_MODULE_CLASS_ID, the `__module__`-tagged
                // object) is an ordinary object whose [[Prototype]] is
                // %Object.prototype% — NOT itself. The `return obj_value` self-
                // prototype fallback below makes turbopack's `interopEsm`
                // proto-chain walk (`for(cur=raw; !LEAF.includes(cur);
                // cur=getProto(cur))`) never terminate — getProto keeps
                // returning the same object, so it creates export getters
                // forever (the Next.js standalone startup runaway: unbounded
                // memory growth, no `✓ Ready`). Return Object.prototype so the
                // walk reaches a LEAF_PROTOTYPE and stops.
                if (*obj).class_id == super::super::native_module::NATIVE_MODULE_CLASS_ID {
                    return super::super::native_module::native_module_namespace_initial_prototype(
                        obj,
                    );
                }
                if let Some(proto) = super::host_prototype::native_host_prototype((*obj).class_id) {
                    return proto;
                }
            }
        }
        return self_value;
    }
    f64::from_bits(TAG_NULL)
}

#[cfg(test)]
mod shape_link_tests;

#[cfg(test)]
mod creation_realm_tests;

#[cfg(test)]
mod host_proto_accessor_tests;
