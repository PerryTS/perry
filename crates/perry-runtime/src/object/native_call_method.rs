//! `js_native_call_method` — the runtime dispatch tower for
//! dynamic method calls on any-typed receivers. Also the apply/spread
//! and computed-key variants (`js_native_call_method_apply`,
//! `js_native_call_method_str_key`).
//!
//! Split out of `object/mod.rs` (issue #1103). Pure relocation — no
//! logic changes.

use super::*;

mod bare_receiver;
pub(crate) mod class_holder;
mod collection_methods;
mod common_methods;
pub(crate) use common_methods::call_function_with_explicit_this;
mod disposal;
mod function_shape;
#[cfg(feature = "native-host-objects")]
mod host_method_fallback;
pub(crate) use compiled_target::compiled_target_call;
pub(crate) use function_shape::run_function_intrinsic;
mod handle_methods;
mod namespace_override;
mod object_proto;
mod own_slot;
mod patched_proto;
mod primitive_methods;
mod proto_dispatch;
mod string_methods;
pub(crate) use collection_methods::install as install_collection_dispatch;
pub(crate) use string_methods::install as install_string_dispatch;

#[cfg(test)]
mod closure_override_tests;
#[cfg(test)]
mod code_point_at_dispatch_tests;
#[cfg(test)]
mod dispatch_arg_coercion_tests;
#[cfg(test)]
mod invalid_utf8_method_tests;
#[cfg(test)]
mod probe_dispatch_tests;
#[cfg(test)]
/// #8139: `toLocaleString` on an array / typed-array / buffer receiver.
mod to_locale_string_tests;
mod typed_array;
#[cfg(test)]
/// #10724: the class receiver guard's own-key scan never uses the element accessor.
mod vtable_guard_scan_tests;

use crate::object::native_module::is_namespace_inherited_method;
pub(super) use crate::typedarray_hook_slots::dispatch_typed_array_method;
use bare_receiver::{
    canonicalize_bare_gc_receiver, dispatch_unvouched_bare_as_number, is_unvouched_bare_word,
};
pub(crate) use common_methods::apply_argument_list;
use disposal::{
    js_using_check_disposable, try_disposable_stack_method_dispatch, try_symbol_dispose_dispatch,
};
pub(crate) use handle_methods::try_dispatch_handle_method_value;
#[cfg(test)]
pub(crate) use namespace_override::namespace_override_depth;
#[cfg(test)]
pub(crate) use namespace_override::test_push_catch_namespace_override;
pub(crate) use namespace_override::{namespace_override_check_marks, namespace_override_unwind_to};
pub use object_proto::js_value_to_locale_string;
use object_proto::{call_builtin_object_proto_method, is_ordinary_object_receiver};
pub(crate) use object_proto::{
    call_object_proto_name, cell_method_get, js_object_default_value_of,
    js_object_is_prototype_of_value, js_object_prototype_to_locale_string, named_method_cell,
};
pub(crate) use proto_dispatch::try_dispatch_instance_method_value;
pub(crate) use proto_dispatch::{fn_proto_receiver_not_callable, throw_fn_proto_not_callable_on};
pub(crate) use typed_array::typed_array_method_tower;

/// The receiver predicate of a class instance's fast method call
/// ([`class_holder::try_class_holder_fast_dispatch`]) and of the compiled
/// class-method sites' learned words (`direct_site`).
///
/// Answers when `object` is an ORDINARY heap instance of a user class whose
/// shape states its [[Prototype]]: everything the dispatch tower decides per
/// RECEIVER rather than per prototype chain is pinned here, so two receivers
/// of one ShapeId that pass reach the same resolution.
///
/// * NaN-boxed pointer above the handle band — excludes every small-handle
///   registry receiver (timers, sockets, zlib streams, TextDecoder, …) and
///   every primitive;
/// * `GC_TYPE_OBJECT` without the class-object marker — excludes arrays,
///   strings, errors, maps, sets, regexes, closures, and class values, each of
///   which the tower routes to its own dispatcher;
/// * not a registered `Buffer` and not a typed array — the two address-keyed
///   probes the tower runs ahead of the class walk that a `GC_TYPE_OBJECT`
///   receiver could in principle also answer. Both are latched (#7755), so in
///   a program using neither this is two atomic loads;
/// * a metadata record, if any, holds no flags (not an exotic read receiver,
///   not itself a prototype) and no dictionary keys. Overflow (`spill`)
///   storage holds VALUES of keys the shape's key list already names, and
///   descriptor state lives with the keys (an accessor or attribute for
///   `method_bytes` is a key of that name), so the indexed own-key lookup
///   below still answers. An instance with more fields than its inline slots
///   (an `EventEmitter` subclass, a wide constructor) carries exactly that;
/// * no OWN key equal to the method name (an own field shadows the prototype),
///   using the shared content-validated key index;
/// * its [[Prototype]] is the one its ShapeId names: the class's own (a CLASS
///   identity, or no recorded prototype at all), or a recorded one whose
///   serial the identity carries (MIXED: a per-evaluation class's prototype,
///   or one set on the instance) — [`ClassReceiver::recorded_prototype`].
///   A per-evaluation class's instances also carry that evaluation's private
///   brand; the brand is a fact of the same prototype, so it is not consulted.
///
/// Always inlined: the dispatch tower calls it for every receiver it sees,
/// and almost all of them are refused by its first checks.
#[inline(always)]
unsafe fn class_receiver_fast_guard(object: f64, method_bytes: &[u8]) -> Option<ClassReceiver> {
    class_receiver_fast_guard_keyed(object, &class_holder::MethodKey::bytes(method_bytes))
}

/// [`class_receiver_fast_guard`] for a name whose call site carries its hash
/// (`MethodKey::hash`), which the own-key indexes take as given.
#[inline(always)]
unsafe fn class_receiver_fast_guard_keyed(
    object: f64,
    key: &class_holder::MethodKey<'_>,
) -> Option<ClassReceiver> {
    let obj = regular_receiver(object)?;
    let class_id = (*obj).class_id;
    if class_id == 0 {
        return None;
    }
    class_receiver_after_regular(obj, class_id, key)
}

/// The receiver predicate of an ordinary PROGRAM object the class guard did
/// not take: what [`class_receiver_fast_guard`] pins per receiver (a NaN-boxed
/// pointer above the handle band, an ordinary-layout `GC_TYPE_OBJECT` that no
/// address-keyed registry claims, no metadata flags), with no class id or one
/// of the compiled band (`1..FIRST_RUNTIME_CLASS_ID`; the runtime and native
/// bands are objects the tower's own arms answer by receiver kind). Such an
/// object's [[Prototype]] is its own link word or the one its shape names,
/// which is exactly what [`class_holder::next_holder`] reads (a class link
/// the shape alone does not name ends the walk with a `Get`), so the receiver
/// itself is where the one shape walk of `[[Get]]` starts: its own keys are
/// the first holder's (`class_holder::chain_method`), no separate own-key scan.
#[inline(always)]
pub(super) unsafe fn ordinary_receiver_fast_guard(object: f64) -> Option<*const ObjectHeader> {
    let obj = regular_receiver(object)?;
    ((*obj).class_id < crate::object::class_value::FIRST_RUNTIME_CLASS_ID).then_some(obj)
}

/// The per-receiver part shared by [`class_receiver_fast_guard`] and
/// [`ordinary_receiver_fast_guard`], up to (not including) the class id.
#[inline(always)]
unsafe fn regular_receiver(object: f64) -> Option<*const ObjectHeader> {
    let bits = object.to_bits();
    if (bits >> 48) != (crate::value::POINTER_TAG >> 48) {
        return None;
    }
    let obj_addr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::value::addr_class::is_above_handle_band(obj_addr) {
        return None;
    }
    // `gc_pointer_and_type_from_value` — NOT a bare `obj - GC_HEADER_SIZE`
    // read. Buffers, ArrayBuffers, typed arrays, Sets, Maps, RegExps, Symbols
    // and AsyncResource handles are raw allocations with no `GcHeader` at that
    // offset, so reading one directly loads foreign allocator bytes that can
    // and do coincidentally equal a real GC type (see `handle_methods.rs`'s
    // buffer comment, and #5625 where a typed array's stale bytes matched
    // `GC_TYPE_TEMPORAL`). This helper screens every one of those registries
    // first — and it is the same screen the tower's own object-pointer
    // resolution uses, so the fast path cannot classify a receiver differently
    // from the code it is short-circuiting.
    let (ptr, gc_type) = gc_pointer_and_type_from_value(object)?;
    if crate::gc_type_is_not_object!(gc_type) || ptr as usize != obj_addr {
        return None;
    }
    // `meta_capable_object` rather than a bare header read: it is the
    // classifier `may_have_descriptor_entry` and `object_static_prototype` use,
    // so a `Some` here means both of those answer authoritatively from the meta
    // slot rather than falling back to a conservative `true`.
    let obj = super::prototype_chain::meta_capable_object(obj_addr)?;
    if !crate::object::object_is_regular(obj) {
        return None;
    }
    // A1_UNPROVEN: record-first: classifier result, no t (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if !meta.is_null() && (*meta).flags != 0 {
        return None;
    }
    Some(obj)
}

/// The class-instance remainder of [`class_receiver_fast_guard_keyed`].
#[inline(always)]
unsafe fn class_receiver_after_regular(
    obj: *const ObjectHeader,
    class_id: u32,
    key: &class_holder::MethodKey<'_>,
) -> Option<ClassReceiver> {
    let obj_addr = obj as usize;
    let method_bytes = key.bytes;
    #[cfg(not(test))]
    let _ = class_id;

    // Own fields shadow prototype methods — the same indexed lookup as the
    // tower's field lookup. ShapeId supplies both the moving root and its exact
    // logical length; the ObjectHeader mirrors are compatibility scratch only.
    let descriptor = crate::object::shapes::object_shape_descriptor(obj)?;
    // #10868 step 2.5 stage 1: a dictionary-mode receiver's own fields are in
    // its `ObjectMeta`, so a null `keys` word would make this shadowing scan
    // vacuously true and let a prototype method win over an own field.
    if crate::object::overflow::has_overflow(obj) {
        return None;
    }
    let keys = descriptor.keys as usize as *mut ArrayHeader;
    // A family object: its layout's index answers, and a slot holding the
    // hole is an absent key.
    let family = crate::object::layout_desc::family_own_key_hashed(obj, method_bytes, key.hash);
    if let Some(Some((_, slot))) = family {
        if crate::object::field_get_set::object_field_at_with_live(
            obj,
            slot,
            descriptor.live_inline_slot_count,
        )
        .bits()
            != crate::value::TAG_HOLE
        {
            return None;
        }
    }
    if !keys.is_null() && family.is_none() {
        let keys_ptr = keys as usize;
        // Band predicate, not a bare floor (#7531/#7709): the 0x10000 floor this
        // replaced sits below the fetch/zlib/proxy handle bands, so a handle id
        // would have been dereferenced as a keys array.
        if (keys_ptr as u64) >> 48 != 0 || !crate::value::addr_class::is_above_handle_band(keys_ptr)
        {
            return None;
        }
        let key_count = descriptor.logical_key_count as usize;
        if key_count > 65536 {
            return None;
        }
        // #10502: the shared shape index proves presence AND absence after
        // its first build. Do not re-scan every field on every call.
        if own_slot::find_method_slot_hashed(
            descriptor.keys_view(),
            key_count as u32,
            method_bytes,
            key.hash,
        )
        .is_some()
        {
            return None;
        }
    }

    // A recorded prototype is admitted only as the ShapeId states it.
    let word = crate::object::shapes::object_prototype_word(obj);
    let recorded_prototype = if word == 0 {
        std::ptr::null()
    } else {
        crate::object::method_site::read_holder::recorded_class_link(obj, word)
            .ok()?
            .unwrap_or(std::ptr::null())
    };

    Some(ClassReceiver {
        addr: obj_addr,
        #[cfg(test)]
        class_id,
        recorded_prototype,
    })
}

/// A receiver [`class_receiver_fast_guard`] admitted.
#[derive(Clone, Copy)]
struct ClassReceiver {
    addr: usize,
    #[cfg(test)]
    class_id: u32,
    /// Null when the receiver inherits from the prototype its class implies;
    /// otherwise the recorded prototype its ShapeId names (a MIXED identity).
    /// Only the former makes the class's compiled method body the answer.
    recorded_prototype: *const ObjectHeader,
}

unsafe fn call_primitive_closure_value(
    receiver: f64,
    value: JSValue,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    // Both values remain live across ToObject(this), closure cloning and the
    // user call. Any of those can allocate, so derive pointer bits only from
    // handles that the moving collector can rewrite.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(receiver);
    let value_h = scope.root_nanbox_u64(value.bits());
    let value = JSValue::from_bits(value_h.get_nanbox_u64());
    if value.is_undefined() {
        return None;
    }
    let bits = value.bits();
    if (bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return None;
    }
    let ptr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(ptr) {
        return None;
    }
    // OrdinaryCallBindThis: a strict callee observes the raw primitive
    // receiver (`Number.prototype.f = function(){"use strict"; return
    // typeof this}` must see `"number"` for `(5).f()`), and so does a
    // BUILT-IN (§10.3.1: its [[Call]] takes `thisArg` unchanged and coerces
    // itself — every primitive prototype thunk accepts the raw primitive
    // before it looks for a wrapper payload). Only a sloppy USER callee gets
    // the ToObject wrapper — boxed ONCE up front so writes through `this`
    // land on the wrapper the body later observes. For a string receiver
    // that wrapper costs an own index property per UTF-16 code unit (#11509).
    let receives_primitive =
        crate::closure::closure_info(ptr as *const crate::closure::ClosureHeader)
            .is_some_and(crate::closure::info_receives_primitive_this);
    let this_receiver = if receives_primitive {
        receiver_h.get_nanbox_f64()
    } else {
        crate::object::js_object_coerce(receiver_h.get_nanbox_f64())
    };
    let this_h = scope.root_nanbox_f64(this_receiver);
    let bound = crate::closure::clone_closure_rebind_this(
        value_h.get_nanbox_u64(),
        this_h.get_nanbox_f64(),
    );
    let bound_h = scope.root_nanbox_u64(bound);
    let result = crate::closure::native_call_value_this(
        bound_h.get_nanbox_f64(),
        crate::closure::JsThis::from_f64(this_h.get_nanbox_f64()),
        args_ptr,
        args_len,
    );
    Some(result)
}

/// UTF-16 length of a string receiver, 0 for every other primitive — the
/// number of own index properties its `ToObject` wrapper would materialise.
unsafe fn primitive_receiver_utf16_len(receiver: f64) -> u64 {
    let jsval = JSValue::from_bits(receiver.to_bits());
    if !jsval.is_any_string() {
        return 0;
    }
    let ptr = crate::value::js_get_string_pointer_unified(receiver) as *const crate::StringHeader;
    if ptr.is_null() {
        return 0;
    }
    crate::string::js_string_length(ptr) as u64
}

unsafe fn call_primitive_builtin_prototype_method(
    receiver: f64,
    builtin_name: &[u8],
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    // #9761 attribution: this is the fork where an unrecognised primitive
    // method name turns into a `globalThis` lookup plus, for a sloppy callee,
    // a `ToObject` wrapper whose own index properties are O(receiver length).
    crate::gc::diag_primitive_dispatch(builtin_name, method_name, unsafe {
        primitive_receiver_utf16_len(receiver)
    });
    // The realm entry, not the current global binding: `ToObject(primitive)`
    // reaches the intrinsic `%String.prototype%` (etc.) even after
    // `globalThis.String = X`.
    let name = std::str::from_utf8(builtin_name).ok()?;
    let ctor = crate::object::builtin_constructor_value(name);
    let ctor_value = JSValue::from_bits(ctor.to_bits());
    if !ctor_value.is_pointer() {
        return None;
    }
    let registered = crate::object::class_registry::js_get_function_prototype_method(
        ctor,
        method_name.as_ptr(),
        method_name.len(),
    );
    if let Some(result) = call_primitive_closure_value(
        receiver,
        JSValue::from_bits(registered.to_bits()),
        args_ptr,
        args_len,
    ) {
        return Some(result);
    }
    let proto = crate::object::builtin_prototype_value(name);
    let proto_value = JSValue::from_bits(proto.to_bits());
    if !proto_value.is_pointer() {
        return None;
    }
    let proto_ptr = proto_value.as_pointer::<ObjectHeader>();
    if proto_ptr.is_null() {
        return None;
    }
    if let Some(value) = builtin_proto_accessor_method(proto_ptr, method_name, receiver) {
        return call_primitive_closure_value(receiver, value, args_ptr, args_len);
    }
    // A method name is a literal at the call site; the canonical interned
    // header is allocated once per thread instead of once per dispatch.
    let key = crate::string::canonical_key(method_name.as_bytes());
    let value = js_object_get_field_by_name(proto_ptr, key);
    call_primitive_closure_value(receiver, value, args_ptr, args_len)
}

/// #5901: resolve `method_name` on a builtin's prototype the way the spec's
/// `GetV(O, P)` does when the property is an ACCESSOR.
///
/// `Invoke(O, "toString")` is `GetV(O, "toString")` -> `ToObject(O).[[Get]]("toString", O)`,
/// and that third argument is the RECEIVER: the ORIGINAL primitive, not the
/// wrapper the lookup walked to find the property. A plain
/// `js_object_get_field_by_name(proto_ptr, key)` runs the getter with the
/// PROTOTYPE as `this`, so
/// `Object.defineProperty(Boolean.prototype, "toString", { get() { … } })`
/// observed `typeof this === "object"` where the spec requires `"boolean"`
/// (test262 `built-ins/Object/prototype/toLocaleString/primitive_this_value_getter.js`).
///
/// Returns `None` when the key is not an accessor — the caller then performs
/// the ordinary data-property get, which needs no receiver fixup.
unsafe fn builtin_proto_accessor_method(
    proto_ptr: *const ObjectHeader,
    method_name: &str,
    receiver: f64,
) -> Option<JSValue> {
    let accessor =
        crate::object::descriptor_state::get_accessor_descriptor(proto_ptr as usize, method_name)?;
    if accessor.get == 0 {
        return None;
    }
    // `call_primitive_closure_value` already delivers a raw primitive `this` to
    // a strict callee and a boxed wrapper to a sloppy one, which is exactly the
    // distinction the spec draws for the getter's own `this`.
    let resolved = call_primitive_closure_value(
        receiver,
        JSValue::from_bits(accessor.get),
        std::ptr::null(),
        0,
    )?;
    Some(JSValue::from_bits(resolved.to_bits()))
}

/// A *user-installed* method on a builtin's prototype object (e.g.
/// `Number.prototype.toLocaleString = function () { … }`). Returns the resolved
/// value even when it is not callable: callers implementing `Invoke` must
/// distinguish a present non-callable property (TypeError) from a builtin that
/// does not exist (`None`, meaning native behavior still applies).
unsafe fn builtin_proto_user_value(
    builtin_name: &[u8],
    method_name: &str,
    receiver: f64,
) -> Option<JSValue> {
    let proto = crate::object::builtin_prototype_value(std::str::from_utf8(builtin_name).ok()?);
    let proto_value = JSValue::from_bits(proto.to_bits());
    if !proto_value.is_pointer() {
        return None;
    }
    let proto_ptr = proto_value.as_pointer::<ObjectHeader>();
    if proto_ptr.is_null() {
        return None;
    }
    Some(
        match builtin_proto_accessor_method(proto_ptr, method_name, receiver) {
            Some(value) => value,
            None => {
                let key = crate::string::js_string_from_bytes(
                    method_name.as_ptr(),
                    method_name.len() as u32,
                );
                js_object_get_field_by_name(proto_ptr, key)
            }
        },
    )
}

/// Call a method on an object with dynamic dispatch
/// This is used for runtime method calls when the method cannot be resolved statically.
/// object: NaN-boxed f64 containing an object pointer
/// method_name_ptr: pointer to the method name string (raw bytes, not StringHeader)
/// method_name_len: length of the method name
/// args_ptr: pointer to array of f64 arguments
/// args_len: number of arguments
/// Returns the result as f64
///
/// NOTE: This function is named js_native_call_method to avoid symbol collision
/// with js_call_method in perry-jsruntime which handles V8 JavaScript values.

/// Apply form for method calls with spread arguments on dynamically-typed
/// receivers (refs #421). Reads `args_array_handle` (a JS array containing
/// v0.5.754: dispatch `obj[strKey](args)` — computed-key method call.
/// `name_handle` is a StringHeader pointer (already-unboxed). Extracts
/// the bytes/length from the header and forwards to
/// `js_native_call_method`. Refs #420 / drizzle's
/// `this.session[isOneTimeQuery ? "prepareOneTimeQuery" :
/// "prepareQuery"](...)` chain.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_str_key(
    object: f64,
    name_handle: i64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(name_ref) =
        crate::string::perry_string_ref_from_dispatch_id(name_handle, &mut scratch)
    else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let key = method_key_of_string_ref(&name_ref);
    native_call_method_tower_keyed(
        object,
        key,
        name_ref.ptr as *const i8,
        name_ref.len,
        args_ptr,
        args_len,
    )
}

/// The called name as its dispatch id states it. A static descriptor is
/// codegen's: its bytes are valid UTF-8 unless it says WTF-8 (the pool keys
/// its entries by that encoding), its hash is `key_bytes_hash` of them, and
/// in an executable they are the payload of an image string. A string id
/// borrows its header's own UTF-8 proof (`header_str_checked`); a short
/// string is decoded from its few inline bytes once, here.
///
/// # Safety
/// `name_ref`'s bytes are live for the call.
#[inline]
unsafe fn method_key_of_string_ref<'a>(
    name_ref: &crate::string::PerryStringRef,
) -> class_holder::MethodKey<'a> {
    let bytes: &'a [u8] = if name_ref.ptr.is_null() || name_ref.len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(name_ref.ptr, name_ref.len)
    };
    let text = if name_ref.static_id != 0 {
        (!name_ref.is_wtf8).then(|| std::str::from_utf8_unchecked(bytes))
    } else if !name_ref.heap.is_null() {
        crate::string::header_str_checked(name_ref.heap)
    } else {
        std::str::from_utf8(bytes).ok()
    };
    class_holder::MethodKey {
        bytes,
        text,
        atom: name_ref.heap,
        hash: (name_ref.static_id != 0).then_some(name_ref.hash),
        callee_text: std::ptr::null(),
    }
}

crate::cteval!(dispatch);
/// Static-name compiled callsites pass an immutable AOT descriptor rather than
/// a thread-local heap pointer. The runtime resolves it to its read-only byte
/// slice while preserving the existing dispatch tower.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_by_id(
    object: f64,
    method_id: i64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    if method_id == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    if let Some(value) =
        super::layout_desc::methods::call_by_id(object, method_id, args_ptr, args_len)
    {
        return value;
    }
    js_native_call_method_str_key(object, method_id, args_ptr, args_len)
}

/// ONCHG1: the own-value arm of a guarded named call `o.k( ... )`. The
/// compiled caller compared `o`'s exact class family word and read `value`
/// from the family's late slot of `k` (not the hole). Under that word the
/// layout names every own key and the late key is a data property, so
/// OrdinaryGet (10.1.8.1) gives `value`; EvaluateCall (13.3.6.2) then calls
/// it with `o` as `this` (7.3.14). A compiled user closure enters its body
/// directly; any other value (a builtin, a bound function, a non-callable
/// that throws) takes the complete by-id call, which performs the same
/// Get-then-Call. The tests here are a subset of the by-id path's own-slot
/// arm (`call_by_id`): no name decode, descriptor probe or key compare.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_late_own_value(
    object: f64,
    value: i64,
    method_id: i64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let v = value as u64;
    if v & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr((v & crate::value::POINTER_MASK) as usize)
    {
        let closure = (v & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
        if let Some(info) = (*closure).info.as_ref() {
            if info.flags & crate::codegen_abi::FN_COMPILED_BODY != 0 {
                return compiled_target::enter_compiled_body(
                    closure,
                    info,
                    crate::closure::JsThis::from_f64(object),
                    args_ptr,
                    args_len,
                );
            }
        }
    }
    js_native_call_method_by_id(object, method_id, args_ptr, args_len)
}

/// Apply/spread sibling of `js_native_call_method_by_id`.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_apply_by_id(
    object: f64,
    method_id: i64,
    args_array_handle: i64,
) -> f64 {
    js_native_call_method_apply_by_id_text(object, method_id, args_array_handle, std::ptr::null())
}

/// [`js_native_call_method_apply_by_id`] for a call site that names its callee
/// (`callee_text`: null, or a static NUL-terminated string), which the
/// not-a-function TypeError prints in place of the bare method name.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_apply_by_id_text(
    object: f64,
    method_id: i64,
    args_array_handle: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(name_ref) = crate::string::perry_string_ref_from_dispatch_id(method_id, &mut scratch)
    else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    native_call_method_apply(
        object,
        name_ref.ptr as *const i8,
        name_ref.len,
        args_array_handle,
        callee_text,
    )
}

/// The numeric property key of an `obj[key](...)` call, as the raw `f64` index
/// `js_object_get_index_polymorphic` consumes, or `None` when `key` is not a
/// number. Both representations a numeric key can arrive in are accepted: a
/// plain IEEE double (what a boxed `Any` capture reads back as — the #6328
/// async-loop shape) and a NaN-boxed INT32 (the i32 loop-counter lowering).
#[inline]
fn numeric_index_key(key: JSValue) -> Option<f64> {
    // `is_number` accepts every non-Perry-tagged bit pattern, NaN included; a
    // NaN key is not an index and would only make the polymorphic read return
    // `undefined`, so screen it out here rather than paying for the probe.
    let raw = f64::from_bits(key.bits());
    (key.is_number() && !raw.is_nan()).then_some(raw)
}

/// Dispatch `obj[key](args)` where `key` is a *runtime value* whose static type
/// is not provably a string (`cur._op`, `arr[i]`, a `let`-rebound key, etc.).
///
/// JS binds `this = obj` for any `obj[k](...)` call regardless of how `k` is
/// computed. The static-string fast path (`js_native_call_method_str_key`)
/// covers literal/typed-string keys; this is the dynamic-key sibling. Without
/// it, codegen fell through to a plain closure-call that dropped `this`, so a
/// method stored as a class *field* (or any property closure) reached via a
/// dynamic key read `this === undefined`. This is the dispatch half of #321 —
/// effect's `FiberRuntime` op loop is exactly `this[(cur)._op](cur)`.
///
/// String keys delegate to the full `js_native_call_method` dispatch tower
/// (own-field scan + prototype/class-id chain, all `this`-binding). Symbol
/// keys read the symbol property; other keys go through the polymorphic index
/// read. In every case the resolved callable is invoked with `this` bound.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_value(
    object: f64,
    key: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    native_call_method_value_inner(object, key, args_ptr, args_len, std::ptr::null())
}

/// [`js_native_call_method_value`] for a call site that names its callee
/// (`o[1]`): `callee_text` is null or a static NUL-terminated string the
/// not-a-function TypeError prints.
///
/// # Safety
/// As [`js_native_call_method_value`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_value_text(
    object: f64,
    key: f64,
    args_ptr: *const f64,
    args_len: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    native_call_method_value_inner(object, key, args_ptr, args_len, callee_text)
}

/// Call `field` with `object` as its `this`; a site that names its callee
/// throws with that name when `field` is not callable.
///
/// # Safety
/// As [`js_native_call_method_value`].
unsafe fn call_field_this(
    field: f64,
    object: f64,
    args_ptr: *const f64,
    args_len: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if !callee_text.is_null()
        && !crate::object::value_is_callable(field)
        && !crate::proxy_hooks::proxy_wraps_callable(field)
    {
        crate::closure::throw_not_callable_named(callee_text);
    }
    crate::closure::native_call_value_this(
        field,
        crate::closure::JsThis::from_f64(object),
        args_ptr,
        args_len,
    )
}

/// Is `object` an ordinary Array (GC header kind), not a Proxy or array-like?
fn receiver_is_plain_array(object: f64) -> bool {
    let v = JSValue::from_bits(object.to_bits());
    v.is_pointer()
        // SAFETY: `try_read_gc_header` validates the address before reading.
        && unsafe { crate::value::addr_class::try_read_gc_header(v.as_pointer::<u8>() as usize) }
            .is_some_and(|h| crate::gc_type_is_array!(h.obj_type))
}

/// The body of [`js_native_call_method_value`]; `callee_text` as
/// [`js_native_call_method_value_text`].
///
/// # Safety
/// As [`js_native_call_method_value`].
unsafe fn native_call_method_value_inner(
    object: f64,
    key: f64,
    args_ptr: *const f64,
    args_len: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let key_jsval = JSValue::from_bits(key.to_bits());
    let is_symbol_key = crate::symbol::js_is_symbol(key) != 0;

    // #6328: NUMERIC key — `fns[i](x)`, `resolvers[i](i)`. `js_to_property_key`
    // canonicalizes the index to the string `"i"`, and the string branch below
    // hands that to `js_native_call_method`, which dispatches by *method name*:
    // own-field scan + prototype/class-id chain. An Array's ELEMENT storage is
    // none of those, so the lookup misses, the tower returns `undefined`, and
    // the call SILENTLY EVAPORATES — no throw, no diagnostic, exit code 0.
    //
    // Codegen only routes an `arr[i](...)` call here when it cannot prove `i`
    // numeric (`try_lower_index_get_call` bails to the array element-call
    // lowering when `is_numeric_expr` holds). Inside an async function it never
    // can: the async-to-generator transform turns every body local into a
    // boxed mutable capture typed `Any`, so `i` reads back as an untyped value
    // and the call lands here. That is why `await Promise.all(ps)` evaporated —
    // the `for (…) resolvers[i](i)` loop resolved nothing (#6328).
    //
    // Per spec `obj[k](...)` is Get(obj, k) then Call — the property READ wins.
    // Resolve the element/own value first and invoke it when the key names
    // something; only fall through to the name tower when it names nothing, so
    // a numerically-named vtable method (`class C { 3() {} }`) keeps working.
    if !is_symbol_key {
        if let Some(index) = numeric_index_key(key_jsval) {
            // The index entry takes a receiver HANDLE (clear top 16 bits =
            // a raw pointer); a Number receiver with that shape is handed
            // over as a Number the entry cannot read as an address.
            let receiver = crate::value::addr_class::number_receiver_for_dispatch(object);
            let field =
                crate::object::js_object_get_index_polymorphic(receiver.to_bits() as i64, index);
            let fv = JSValue::from_bits(field.to_bits());
            // An undefined answer may still name a numerically-named vtable
            // method below; an array has none, so its element read is the
            // whole [[Get]] and calling it throws the TypeError (#6328).
            if fv.is_undefined() || fv.is_null() {
                if receiver_is_plain_array(object) {
                    crate::closure::throw_not_callable_named(callee_text);
                }
            } else {
                return call_field_this(field, object, args_ptr, args_len, callee_text);
            }
        }
    }

    // #6935: on the non-symbol path `js_to_property_key` runs a user
    // `Symbol.toPrimitive` / `toString` / `valueOf` (and allocates for every
    // primitive key), so it can trigger a GC that **evacuates** the receiver.
    // `object` is a raw NaN-boxed Rust local held across it and is dereferenced
    // by every dispatch arm below. Root it and read it back through the handle.
    // The inert case (an already-heap string key) keeps the pre-fix shape so
    // the hot `obj[strKey](...)` dispatch pays nothing.
    let (property_key, object) =
        if is_symbol_key || crate::object::property_key_coercion_is_inert(key) {
            // A heap string is its own property key — `js_to_property_key`
            // returns the identical NaN-boxed bits without allocating — so the
            // pre-fix shape is preserved verbatim for the hot path.
            (key, object)
        } else {
            let scope = crate::gc::RuntimeHandleScope::new();
            let object_handle = scope.root_nanbox_u64(object.to_bits());
            let property_key = crate::object::js_to_property_key(key);
            (property_key, f64::from_bits(object_handle.get_nanbox_u64()))
        };
    if !is_symbol_key && crate::symbol::js_is_symbol(property_key) != 0 {
        return native_call_method_value_inner(
            object,
            property_key,
            args_ptr,
            args_len,
            callee_text,
        );
    }

    // String key (incl. SSO short strings): forward to the dispatch tower,
    // which both finds own-field closures and binds `this`.
    let property_key_jsval = JSValue::from_bits(property_key.to_bits());
    if property_key_jsval.is_any_string() {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        if let Some(bytes) = crate::string::js_string_key_bytes(property_key_jsval, &mut scratch) {
            return native_call_method_tower(
                object,
                bytes.as_ptr() as *const i8,
                bytes.len(),
                args_ptr,
                args_len,
                callee_text,
            );
        }
    }

    // `str[Symbol.iterator]()` — a primitive string carries no symbol property
    // slot, so the symbol-property read below would return undefined. Route the
    // well-known iterator symbol on a string receiver to the string method
    // dispatcher, which builds a real String iterator object.
    if is_symbol_key {
        let iter_wk = crate::symbol::well_known_symbol("iterator");
        let is_iterator_symbol = !iter_wk.is_null() && {
            let iter_f64 = f64::from_bits(JSValue::pointer(iter_wk as *const u8).bits());
            crate::symbol::sym_key_from_f64(key) == crate::symbol::sym_key_from_f64(iter_f64)
        };
        if is_iterator_symbol {
            let obj_val = JSValue::from_bits(object.to_bits());
            if obj_val.is_any_string() {
                // `str[Symbol.iterator]()` — a primitive string carries no symbol
                // property slot, so route to the string method dispatcher which
                // builds a real String iterator object.
                let name = b"Symbol.iterator";
                return js_native_call_method(
                    object,
                    name.as_ptr() as *const i8,
                    name.len(),
                    args_ptr,
                    args_len,
                );
            }
            if obj_val.is_pointer() {
                let obj = obj_val.as_pointer::<ObjectHeader>();
                // `arguments[Symbol.iterator]()` with the member the object
                // was born with; any other member is called below.
                if !obj.is_null()
                    && crate::object::is_arguments_object(obj)
                    && crate::object::arguments_iterate_as_born(obj)
                {
                    return crate::symbol::js_get_iterator(object);
                }
            }
        }
    }

    // Non-string key: read the property value, then invoke it with the
    // receiver as its `this`.
    let field = if is_symbol_key {
        crate::symbol::js_object_get_symbol_property(object, key)
    } else {
        crate::object::js_object_get_index_polymorphic(object.to_bits() as i64, property_key)
    };
    let fv = JSValue::from_bits(field.to_bits());
    if fv.is_undefined() || fv.is_null() {
        if is_symbol_key {
            crate::closure::throw_not_callable_named(callee_text);
        }
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }

    // #321 (effect Context/Layer): a symbol-keyed method INHERITED via
    // `Object.create(proto)` is stored under the *prototype's* identity, and
    // object-literal computed-key methods bake their receiver into a reserved
    // `this` capture slot at construction time (see
    // `symbol.rs::js_object_set_symbol_method` /
    // `dynamic_props.rs::clone_closure_rebind_this`). So when `o = Object.create(P)`
    // resolves `o[SYM]()`, the closure we get back carries `this === P`, not
    // `this === o`, and the receiver argument alone can't override the baked-in slot.
    // When the symbol method is NOT an OWN property of the receiver (i.e. it was
    // inherited through the prototype chain), rebind its `this` slot to the
    // receiver before invoking. `clone_closure_rebind_this` is a no-op for
    // non-`captures_this` closures and for non-closure values, so own methods
    // (whose slot is already the receiver), effect's Tag-class symbol *statics*
    // (plain data values), and any closure that doesn't read `this` are all left
    // untouched — keeping the #1758/#36/#321 closure-proto-chain paths intact.
    let field = if is_symbol_key && !crate::symbol::has_own_symbol_property(object, key) {
        f64::from_bits(crate::closure::clone_closure_rebind_this(
            field.to_bits(),
            object,
        ))
    } else {
        field
    };

    call_field_this(field, object, args_ptr, args_len, callee_text)
}

/// every regular + spread arg already concatenated by codegen), materialises
/// the f64 elements into a temporary `Vec<f64>`, and forwards to
/// `js_native_call_method`. Lets the caller use a single uniform shape for
/// `recv.method(...args)` without exposing array layout to the dispatcher.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_apply(
    object: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_array_handle: i64,
) -> f64 {
    native_call_method_apply(
        object,
        method_name_ptr,
        method_name_len,
        args_array_handle,
        std::ptr::null(),
    )
}

/// The body of [`js_native_call_method_apply`], with the call site's callee text.
///
/// # Safety
/// As [`js_native_call_method_apply`]; `callee_text` is null or NUL-terminated.
unsafe fn native_call_method_apply(
    object: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_array_handle: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let arr = args_array_handle as *const crate::array::ArrayHeader;
    let len = if arr.is_null() {
        0
    } else {
        crate::array::js_array_length(arr) as usize
    };
    let buf: Vec<f64> = (0..len)
        .map(|i| crate::array::js_array_get_f64(arr, i as u32))
        .collect();
    let (args_ptr, args_len) = if buf.is_empty() {
        (std::ptr::null::<f64>(), 0_usize)
    } else {
        (buf.as_ptr(), buf.len())
    };
    native_call_method_tower(
        object,
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
        callee_text,
    )
}

/// Apply form of `obj[key](...args)` — the spread-call sibling of
/// `js_native_call_method_value`. `key` is a *runtime value* (computed member
/// access, e.g. `receiver[prop](...args)`) and `args_array_handle` is a JS
/// array holding every regular + spread arg already concatenated by codegen.
///
/// Without this, a CallSpread whose callee is a computed member (`IndexGet`)
/// fell through to the plain closure-spread path (`js_closure_call_apply_with_spread`)
/// which dropped `this`, so the invoked method saw `this` = a field-less
/// prototype stub instead of `obj` (NestJS `receiver[prop](...args)` inside its
/// exception-zone proxy — the instance's data fields and inherited methods all
/// read as `undefined`). Materialise the array to a temp buffer and forward to
/// `js_native_call_method_value`, which resolves the method by key and binds
/// `this = obj`.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_value_apply(
    object: f64,
    key: f64,
    args_array_handle: i64,
) -> f64 {
    let arr = args_array_handle as *const crate::array::ArrayHeader;
    let len = if arr.is_null() {
        0
    } else {
        crate::array::js_array_length(arr) as usize
    };
    let buf: Vec<f64> = (0..len)
        .map(|i| crate::array::js_array_get_f64(arr, i as u32))
        .collect();
    let (args_ptr, args_len) = if buf.is_empty() {
        (std::ptr::null::<f64>(), 0_usize)
    } else {
        (buf.as_ptr(), buf.len())
    };
    js_native_call_method_value(object, key, args_ptr, args_len)
}

fn throw_type_error_message(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

pub(crate) fn throw_object_value_of_nullish_receiver() -> ! {
    throw_type_error_message(b"Cannot convert undefined or null to object")
}

pub(crate) fn throw_object_to_locale_string_nullish_receiver() -> ! {
    throw_type_error_message(b"Object.prototype.toLocaleString called on null or undefined")
}

/// `<callee> is not a function` for a member call the dispatch tower could not
/// resolve: the call site's callee text when it passed one, else the method
/// name (behind the primitive's `kind` label when there is one).
fn throw_member_not_a_function(key: &class_holder::MethodKey<'_>, kind: &str, name: &str) -> ! {
    // SAFETY: a call site's callee text is a static NUL-terminated string.
    if let Some(text) = unsafe { key.callee_text() } {
        crate::error::js_throw_type_error_not_a_function(
            std::ptr::null(),
            0,
            text.as_ptr(),
            text.len(),
        );
    }
    crate::error::js_throw_type_error_not_a_function(
        kind.as_ptr(),
        kind.len(),
        name.as_ptr(),
        name.len(),
    )
}

fn throw_object_to_string_not_function() -> ! {
    crate::error::js_throw_type_error_not_a_function(
        std::ptr::null(),
        0,
        b"toString".as_ptr(),
        "toString".len(),
    )
}

#[inline]
unsafe fn gc_pointer_and_type_from_value(value: f64) -> Option<(*const u8, u8)> {
    if crate::hot_diag::receiver_repr_on() {
        crate::hot_diag::receiver_repr_note_value(value);
    }
    let jsval = JSValue::from_bits(value.to_bits());
    let ptr = if jsval.is_pointer() {
        jsval.as_pointer::<u8>()
    } else {
        // Not a POINTER_TAG value. A word whose top 16 bits are clear is a
        // Number (a denormal, or +0), not a raw pointer.
        return None;
    };
    if ptr.is_null() || (ptr as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let addr = ptr as usize;
    // Every buffer flavor (#10694: the flavor is the type byte) answers as
    // `GC_TYPE_BUFFER` here; callers branch on the storage kind, not the brand.
    if crate::buffer::is_registered_buffer(addr) {
        return Some((ptr, crate::gc::GC_TYPE_BUFFER));
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
        return Some((ptr, crate::gc::GC_TYPE_TYPED_ARRAY));
    }
    if !is_valid_obj_ptr(ptr as *const u8) {
        return None;
    }
    // #7850. Read the `GcHeader` first: it already records the kind that the side-registry
    // probes look for. `is_registered_symbol` in particular takes a process-global `Mutex` plus a
    // SipHash once ANY `Symbol` exists, which a single `for…of` (it materializes
    // `Symbol.iterator`) makes true of almost every realistic program, on the path of every
    // dynamic method call.
    //
    // Read the header ONCE and let `obj_type` select the only probe that can
    // possibly fire. Each implication below is enforced by the probe itself, so
    // this is a re-ordering rather than a new assumption:
    //
    //   * `set::is_registered_set` ends in `obj_type == GC_TYPE_SET`;
    //   * `map::is_registered_map` ends in `obj_type == GC_TYPE_MAP`;
    //   * RegExp has the dedicated `GC_TYPE_REGEXP` kind;
    //   * a `Symbol` of any storage carries `SYMBOL_MAGIC` in its first word.
    //
    // The one kind the header cannot speak for is the `Box`-leaked symbol
    // (`Symbol.for`, the well-knowns, the Intl fallback): it has no `GcHeader`
    // at all, so `ptr - 8` is foreign allocator bytes that can coincidentally
    // equal any `obj_type`. What every symbol DOES have, whatever its storage,
    // is `SYMBOL_MAGIC` in its own first four bytes — so screen on the object's
    // content, not on the header. `may_be_symbol_header` is exact in the
    // `false` direction, and a false `true` merely pays the registry probe.
    if crate::symbol::may_be_symbol_header(ptr as *const u8)
        && crate::symbol::is_registered_symbol(addr)
    {
        return None;
    }
    let gc_header = (ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    let obj_type = (*gc_header).obj_type;
    let excluded = match obj_type {
        crate::gc::GC_TYPE_SET => crate::set::is_registered_set(addr),
        crate::gc::GC_TYPE_MAP => crate::map::is_registered_map(addr),
        _ => false,
    };
    if excluded {
        return None;
    }
    Some((ptr, obj_type))
}

/// Test hook for the header-directed probe dispatch above (#7850). Lets a unit
/// test assert BOTH halves of the claim: that a plain-object receiver no longer
/// moves the symbol/map/set probe counters, and that a Set/Map/RegExp/Symbol
/// receiver is still classified the same way it was before the re-ordering.
#[cfg(test)]
pub(crate) unsafe fn test_gc_pointer_and_type_from_value(value: f64) -> Option<(*const u8, u8)> {
    gc_pointer_and_type_from_value(value)
}

#[inline]
pub(crate) unsafe fn object_ptr_from_value(value: f64) -> Option<*mut ObjectHeader> {
    if !crate::value::addr_class::is_above_handle_band(
        (value.to_bits() & crate::value::POINTER_MASK) as usize,
    ) {
        return None;
    }
    let (ptr, gc_type) = gc_pointer_and_type_from_value(value)?;
    if crate::gc_type_is_object!(gc_type) {
        Some(ptr as *mut ObjectHeader)
    } else {
        None
    }
}

/// #wall4: null-safe variant used ONLY by the unknown-native-method fallback in
/// codegen (`lower_call/native/mod.rs`). The HIR can mis-classify a receiver's
/// class so an `obj.method()` reaches that fallback; dispatching via
/// `js_native_call_method` is correct for a REAL receiver (fixes the Next.js
/// `e.indexOf` mis-typed-as-FormData case where `e` is a real array). But a
/// genuinely undefined/null receiver must NOT hard-throw "Cannot read
/// properties of undefined" — the prior `0.0` sentinel let such call sites limp,
/// and Next's `app-page-turbo.runtime.prod.js` TOP-LEVEL has a nullish-receiver
/// `.indexOf` that, if it throws, aborts the entire module load (then the
/// `_not-found` page can't be required → HTTP 500). Returns the SAME `0.0`
/// sentinel as the old fallback for a nullish receiver (preserving the exact
/// pre-fix non-crashing behavior — `undefined` instead broke downstream code
/// that expected a number); otherwise dispatches identically.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_nullsafe(
    object: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let v = crate::value::JSValue::from_bits(object.to_bits());
    if v.is_undefined() || v.is_null() {
        return 0.0;
    }
    // Property-read recovery (scoped to this nullsafe entrypoint, which codegen
    // emits ONLY for the native-instance member-access fallback in
    // `lower_call/native/native_instance_branch.rs`). A bare member READ
    // `recv.<prop>` on a native-instance-classified receiver lowers to a 0-arg
    // `NativeMethodCall` so FFI getters dispatch. When the receiver's RUNTIME
    // type is actually a string — mis-tagged via a stale/aliased native-instance
    // class, the same shape documented for the closure-captured array registered
    // as `FormData` — "length" has no callable method and the dispatcher would
    // throw `(string).length is not a function`, aborting e.g. an inlined
    // string-width/wrap-ansi text-measurement loop (`H += chunk.length`).
    //
    // A string's `length` is a data property, never a method, so return its
    // value (the read carries no args). This is gated to the nullsafe (member-
    // read fallback) path on purpose: a genuine `("abc" as any).length()` call
    // lowers to the plain `js_native_call_method` entrypoint, which still throws
    // the spec-required TypeError. Native classes with a real FFI `length`
    // getter (cheerio selections) are objects, not primitives, and dispatch
    // through their own arm, so they are unaffected.
    if args_len == 0 && method_name_len == 6 && !method_name_ptr.is_null() {
        let name = std::slice::from_raw_parts(method_name_ptr as *const u8, 6);
        if name == b"length" && v.is_any_string() {
            let ptr =
                crate::value::js_get_string_pointer_unified(object) as *const crate::StringHeader;
            if !ptr.is_null() {
                return (*ptr).utf16_len as f64;
            }
        }
        // The same member READ of a typed array, Uint8Array or Buffer: its
        // `length` is the inherited accessor, which the by-name dispatcher
        // (rightly) refuses to call, so read it as the property it is.
        // (The legacy raw-pointer form of a typed array, #654, too.)
        if name == b"length" {
            let bits = object.to_bits();
            let addr = if v.is_pointer() {
                v.as_pointer::<u8>() as usize
            } else if bits >> 48 == 0
                && bits >= 0x10000
                && crate::buffer::header_is_owned(bits as usize)
            {
                bits as usize
            } else {
                0
            };
            if addr != 0
                && (crate::buffer::is_byte_indexed_buffer(addr)
                    || crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some())
            {
                let key = crate::string::canonical_key(b"length");
                let view = crate::value::js_nanbox_pointer(addr as i64);
                return crate::object::field_get_set::get_field_by_name_of_value(view, key);
            }
        }
    }
    // Native handle properties use this same member-read fallback when the
    // static receiver class is wider than the runtime value.  Ask the handle
    // property dispatcher before interpreting the member as a method.  This
    // is what makes data properties such as `TLSSocket.authorized` and
    // `alpnProtocol` observable, and also recovers bound method values such as
    // `setKeyCert` when they are read before being called.
    // Native registry ids travel under HANDLE_TAG (honest pointers): a
    // POINTER_TAG word is never a handle.
    if args_len == 0 && !method_name_ptr.is_null() && v.is_handle() {
        let handle = crate::value::js_nanbox_get_pointer(object);
        if crate::value::addr_class::is_handle_band(handle as usize) {
            if let Some(dispatch) = crate::object::handle_property_dispatch() {
                let value = dispatch(handle, method_name_ptr as *const u8, method_name_len);
                if value.to_bits() != crate::value::TAG_UNDEFINED {
                    return value;
                }
            }
        }
    }
    js_native_call_method(object, method_name_ptr, method_name_len, args_ptr, args_len)
}

/// `Call(Get(recv, name), recv, args)` for a byte view (typed array,
/// Uint8Array, Buffer, ArrayBuffer, DataView) whose [[Prototype]] is its own:
/// recorded in its property bag (`prototype_chain::object_static_prototype`),
/// so a view without a bag, or whose bag holds no link, is on its kind's
/// default chain and answers `None` from one load. A `Get` that selects the
/// runtime's builtin answers `None` too (`builtin_proto::redirect_call`): the
/// by-name natives are that builtin's body.
///
/// # Safety
/// `recv` is a NaN-boxed value; `args` reads the call's arguments from their
/// roots (only when the view is relinked).
unsafe fn relinked_byte_view_call(
    recv: f64,
    name: &str,
    args: impl FnOnce() -> Vec<f64>,
) -> Option<f64> {
    let v = crate::value::JSValue::from_bits(recv.to_bits());
    if !v.is_pointer() {
        return None;
    }
    let addr = v.as_pointer::<u8>() as usize;
    if !crate::buffer::header::is_owned_byte_cell(addr) {
        return None;
    }
    let bag = crate::buffer::store::bag(addr);
    if bag.is_null()
        || crate::buffer::store::bag_lacks_each(
            bag,
            [crate::buffer::store::PROTOTYPE_KEY.as_bytes()],
        )
        || !crate::buffer::store::bag_holds(bag, crate::buffer::store::PROTOTYPE_KEY.as_bytes())
    {
        return None;
    }
    let args = args();
    crate::object::builtin_proto::redirect_call(recv, name.as_bytes(), args.as_ptr(), args.len())
}

/// A `String.prototype` method's native body, by name, on a string receiver
/// (#11915, `builtin_proto_entries.rs`): no `Get`, no prototype read — the
/// builtin itself, for a caller that has already proven `Pristine(String)`.
/// `None` for a receiver the string arms do not take.
///
/// # Safety
/// `recv` and `args` are NaN-boxed values.
pub(crate) unsafe fn string_native_method(recv: f64, name: &str, args: &[f64]) -> Option<f64> {
    let root_scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = root_scope.root_nanbox_f64(recv);
    let arg_handles = root_scope.root_nanbox_f64_slice(args);
    string_methods::dispatch_string(
        &root_scope,
        &object_handle,
        &arg_handles,
        recv,
        name,
        name.as_ptr().cast(),
        name.len(),
        args.as_ptr(),
        args.len(),
    )
}

crate::cteval!(dispatch);
#[unsafe(no_mangle)]
// Dynamic native calls may synchronously throw from the selected module
// implementation. Keep this bridge unwind-capable so a generated caller's JS
// catch handler remains reachable across the Rust dispatch frame.
pub unsafe extern "C-unwind" fn js_native_call_method(
    object: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    native_call_method_tower(
        object,
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
        std::ptr::null(),
    )
}

/// [`js_native_call_method`] for a call site that names its callee
/// (`arr.nope`): `callee_text` is null or a static NUL-terminated string the
/// not-a-function TypeError prints.
///
/// # Safety
/// As [`js_native_call_method`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_call_method_text(
    object: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    native_call_method_tower(
        object,
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
        callee_text,
    )
}

/// The body of [`js_native_call_method`]; `callee_text` is the call site's
/// callee as written (null, or a NUL-terminated string), which the
/// not-a-function TypeError prints instead of the bare method name.
///
/// # Safety
/// As [`js_native_call_method`].
pub(crate) unsafe fn native_call_method_tower(
    object: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let bytes: &[u8] = if method_name_ptr.is_null() || method_name_len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(method_name_ptr as *const u8, method_name_len)
    };
    native_call_method_tower_keyed(
        object,
        class_holder::MethodKey {
            callee_text,
            ..class_holder::MethodKey::bytes(bytes)
        },
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
    )
}

/// [`native_call_method_tower`] with the name as its call site stated it
/// (`key`, whose bytes are `method_name_ptr[..method_name_len]`): a name the
/// site proved valid UTF-8 is not validated again.
///
/// # Safety
/// As [`js_native_call_method`].
unsafe fn native_call_method_tower_keyed(
    object: f64,
    mut key: class_holder::MethodKey<'_>,
    mut method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if let Some(result) =
        crate::web_ffi::members::call_method(object, key.bytes, args_ptr, args_len)
    {
        return result;
    }
    // #9675: a LEGACY BARE managed receiver — a real GC pointer that was never
    // NaN-boxed — must be reboxed under its true tag HERE, before the root
    // below and before the first probe. See `bare_receiver` for why the tail
    // recovery was too late (an unrooted receiver goes stale mid-dispatch) and
    // too coarse (its unconditional POINTER_TAG hid strings from
    // `dispatch_string`). Every NaN-boxed receiver returns from one compare.
    let object = canonicalize_bare_gc_receiver(object);
    // #9675: no owner claimed it, so it is not a managed pointer — it is the
    // number its bits spell. Answer it here rather than letting ~1200 lines of
    // magnitude-gated probes dereference it: `1e-310` is `0x1268_8b70_e62b`,
    // address-shaped enough for `try_read_gc_header` to deref `addr - 8` and
    // SIGSEGV, and `5e-324` is `0x1`, which the handle dispatcher answered.
    if is_unvouched_bare_word(object) {
        return dispatch_unvouched_bare_as_number(
            object,
            method_name_ptr,
            method_name_len,
            args_ptr,
            args_len,
        );
    }
    // A builtin method of a plain Node Buffer (`buffer_dispatch`): no probe
    // below claims such a receiver, and each costs more than the method.
    if let Some(name) = key.text() {
        if let Some(result) =
            super::buffer_dispatch::try_plain_buffer_method(object, name, args_ptr, args_len)
        {
            return result;
        }
    }
    // R-DECL-CALL: a builtin method of a typed array on its declared chain
    // (`typed_array_chain::try_declared_chain_call`): as for the plain Buffer
    // above, no probe below claims such a receiver.
    if let Some(name) = key.text() {
        if let Some(result) =
            super::typed_array_chain::try_declared_chain_call(object, name, args_ptr, args_len)
        {
            return result;
        }
    }
    // A name of `%Object.prototype%` on a Promise, an Error, a typed array or a
    // byte view: one lookup on the receiver's real chain, then the call. Every
    // probe below would repeat a part of that lookup.
    if let Some(result) = object_proto::call_object_proto_name(object, &key, args_ptr, args_len) {
        return result;
    }
    if key.text.is_none() {
        if let Some(result) = call_invalid_utf8_method_exact(
            object,
            method_name_ptr,
            method_name_len,
            args_ptr,
            args_len,
        ) {
            return result;
        }
    }
    if !method_name_ptr.is_null() && method_name_len > 0 {
        let method_name_bytes =
            std::slice::from_raw_parts(method_name_ptr as *const u8, method_name_len);
        if method_name_bytes.starts_with(b"#<perry:private-member:") {
            if let Ok(storage_name) = std::str::from_utf8(method_name_bytes) {
                if let Some(result) = super::field_get_set::private_member_call_by_name(
                    object,
                    storage_name,
                    args_ptr,
                    args_len,
                ) {
                    return result;
                }
            }
        }
    }
    // A function object on its base Function shape: the key's slot on the
    // prototype the shape names decides the call (`function_shape`).
    if !method_name_ptr.is_null() && method_name_len > 0 {
        let name = std::slice::from_raw_parts(method_name_ptr as *const u8, method_name_len);
        if let Some(result) =
            function_shape::try_function_shape_method_call(object, name, args_ptr, args_len)
        {
            return result;
        }
    }
    // PerformanceObserverEntryList is a native namespace receiver, and typed
    // feedback can dispatch its methods before the generic prototype/native-
    // module tower below. Validate the WebIDL-required filter argument at this
    // common entry so direct calls and extracted prototype calls agree.
    if method_name_len == 16 && !method_name_ptr.is_null() {
        let name = std::slice::from_raw_parts(method_name_ptr as *const u8, method_name_len);
        // Compare the method before probing the receiver. Pointer-tagged
        // native handles share this call bridge with heap objects, and an
        // unrelated 16-byte method (for example TLSSocket#getSharedSigalgs)
        // must not be dereferenced as a PerformanceObserverEntryList.
        if matches!(name, b"getEntriesByName" | b"getEntriesByType")
            && crate::perf_hook_slots::is_perf_observer_list_value(object)
        {
            let arg0 = if args_len > 0 && !args_ptr.is_null() {
                *args_ptr
            } else {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            };
            if name == b"getEntriesByName" {
                crate::perf_hook_slots::validate_perf_list_filter_arg(arg0, "name", args_len == 0);
            } else {
                crate::perf_hook_slots::validate_perf_list_filter_arg(arg0, "type", args_len == 0);
            }
        }
    }
    // An ordinary receiver's method (a class instance, or an object whose
    // [[Prototype]] its shape or its own link names): ONE walk of the shapes
    // from the receiver names the holder and the slot (`class_holder`), for a
    // receiver whose per-object state the tower's probes would not act on.
    if !method_name_ptr.is_null() && method_name_len > 0 {
        if let Some(result) =
            class_holder::try_class_holder_fast_dispatch(object, &key, args_ptr, args_len)
        {
            return result;
        }
    }
    // #10522: `t.unref()` & co. on a pristine timer handle; the guard proves the
    // tower would resolve the family's own native method (`timer::handle_object`).
    if !method_name_ptr.is_null() {
        let name = std::slice::from_raw_parts(method_name_ptr as *const u8, method_name_len);
        if let Some(result) = crate::timer::try_timer_method_fast_dispatch(object, name) {
            return result;
        }
    }

    // Get the method name (parsed early for depth guard logging).
    //
    // #7769: borrowed, not owned. Codegen interns every method name as valid
    // UTF-8 rodata, so the `Cow` is `Borrowed` on every real dispatch and the
    // `into_owned()` this replaced was a `malloc`/`memcpy`/`free` per call.
    let method_name_cow = if method_name_ptr.is_null() || method_name_len == 0 {
        std::borrow::Cow::Borrowed("")
    } else if let Some(name) = key.text {
        // The call site proved the bytes valid UTF-8 (`method_key_of_string_ref`).
        std::borrow::Cow::Borrowed(name)
    } else {
        let bytes = std::slice::from_raw_parts(method_name_ptr as *const u8, method_name_len);
        // #10502: validate with `str::from_utf8` (ASCII word-at-a-time fast
        // path); WTF-8 keys use the exact-byte property operation.
        // A lossy decoder would walk `Utf8Chunks`
        // chunk by chunk even for a valid name: ~1.5% of a prototype-method
        // dispatch profile, on every call.
        match std::str::from_utf8(bytes) {
            Ok(name) => std::borrow::Cow::Borrowed(name),
            Err(_) => {
                // WTF-8 keys have no Rust str representation. Perform the
                // same property operation on their exact bytes, rather than
                // selecting a replacement-character property in the name tower.
                let bytes = bytes.to_vec();
                let scope = crate::gc::RuntimeHandleScope::new();
                let receiver = scope.root_nanbox_f64(object);
                let args = if args_ptr.is_null() {
                    Vec::new()
                } else {
                    scope.root_nanbox_f64_slice(std::slice::from_raw_parts(args_ptr, args_len))
                };
                let key = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
                let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
                let function = crate::proxy::js_reflect_get_with_explicit_receiver(
                    receiver.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                    receiver.get_nanbox_f64(),
                );
                let function = scope.root_nanbox_f64(function);
                let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
                return crate::object::method_call::js_method_call_value(
                    function.get_nanbox_f64(),
                    receiver.get_nanbox_f64(),
                    args.as_ptr(),
                    args.len(),
                );
            }
        }
    };
    let mut method_name: &str = &method_name_cow;
    let root_scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = root_scope.root_nanbox_f64(object);
    // The caller's buffer is a plain stack slot that no collection rewrites, so
    // it is read once, here. From this line on `args_ptr` names cells that are
    // themselves roots: an arm that reads an argument through it reads where
    // the argument is now, as one that reads `arg_handles` does.
    // Declared after `root_scope` on purpose: locals drop in reverse order, so the cells are
    // dropped first and their root slots are truncated right after, with no collection in
    // between (a throw truncates them in the landing pad). Do not move it above `root_scope`,
    // shadow it, or drop it early.
    let arg_cells = super::arg_cells::ArgCells::copy(args_ptr, args_len);
    let arg_handles = root_scope.root_arg_cells(arg_cells.cells()).handles();
    let (args_ptr, args_len) = (arg_cells.as_ptr(), arg_cells.len());
    let refreshed_args = || crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arg_handles);
    // #7528: these are CLOSURES, not values, and that is the entire fix.
    //
    // `object_handle` roots the receiver, but a value READ OUT of a root and
    // held in a local is not rooted -- the collector rewrites the SLOT, not the
    // copy. This function then runs ~1160 more lines across a dozen probes that
    // allocate, so a single `let object = object_handle.get_nanbox_f64()` at the
    // top hands every one of them a receiver address a moving collector may
    // already have invalidated. The measured deref was the closure-magic probe
    // (`is_closure_ptr` -> `ldr w8, [x28, #0xc]`), faulting 5/5 under
    // `PERRY_GC_PROTECT_FROMSPACE`.
    //
    // Re-reading per use makes each site correct by construction rather than by
    // an audit of which probes allocate -- an audit that would have to be redone
    // every time a line is added to this function. It is a slot load; the
    // dispatch tower below it is orders of magnitude more expensive.
    let object = || object_handle.get_nanbox_f64();
    let jsval = || JSValue::from_bits(object().to_bits());

    // Calls with no observable arguments can skip the split lookup. They
    // still perform the deferred namespace's [[Get]], never slot-only native
    // dispatch. Reuse this tower's receiver/argv roots across module evaluation.
    if super::deferred_namespace::is_deferred(object()) {
        let name = method_name.as_bytes().to_vec();
        let function = super::method_call::spec_get_value(object(), &name);
        let function = root_scope.root_nanbox_f64(function);
        let args = refreshed_args();
        return super::method_call::js_method_call_value(
            function.get_nanbox_f64(),
            object(),
            args.as_ptr(),
            args.len(),
        );
    }

    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        if jsval().is_any_string() {
            let key = root_scope.root_nanbox_f64(crate::value::js_nanbox_string(
                crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32)
                    as i64,
            ));
            let args = refreshed_args();
            return super::global_this::host_string_intrinsics::try_call_key(
                object(),
                key.get_nanbox_f64(),
                args.as_ptr(),
                args.len(),
            )
            .expect("Native String receiver");
        }
        #[cfg(feature = "regex-engine")]
        if super::global_this::host_regexp_intrinsics::owned(object()) {
            let key = root_scope.root_nanbox_f64(crate::value::js_nanbox_string(
                crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32)
                    as i64,
            ));
            let args = refreshed_args();
            return super::global_this::host_regexp_intrinsics::try_call_key(
                object(),
                key.get_nanbox_f64(),
                args.as_ptr(),
                args.len(),
            )
            .expect("Native RegExp method receiver");
        }
        if super::global_this::host_collection_intrinsics::family(object()).is_some()
            || super::global_this::host_binary_intrinsics::family(object()).is_some()
        {
            let key = root_scope.root_nanbox_f64(crate::value::js_nanbox_string(
                crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32)
                    as i64,
            ));
            let method = root_scope.root_nanbox_f64(
                super::global_this::host_collection_intrinsics::get_property(
                    object(),
                    key.get_nanbox_f64(),
                    object(),
                )
                .or_else(|| {
                    super::global_this::host_binary_intrinsics::get_property(
                        object(),
                        key.get_nanbox_f64(),
                        object(),
                    )
                })
                .expect("Native owned property route"),
            );
            let args = refreshed_args();
            let _boundary = super::prototype_chain::UserCodeResolutionBoundary::enter();
            return super::host_global::call_function(method.get_nanbox_f64(), object(), &args);
        }
        if super::host_date_properties::owned(object()).is_some() {
            let method = root_scope
                .root_nanbox_f64(super::host_date_properties::property(object(), method_name));
            let args = refreshed_args();
            let _boundary = super::prototype_chain::UserCodeResolutionBoundary::enter();
            return super::host_global::call_function(method.get_nanbox_f64(), object(), &args);
        }
        if super::global_this::host_error_intrinsics::owned_error(object()).is_some() {
            let method = root_scope.root_nanbox_f64(
                super::global_this::host_error_intrinsics::property(object(), method_name),
            );
            let args = refreshed_args();
            return super::host_global::call_function(method.get_nanbox_f64(), object(), &args);
        }
    }

    // An explicit `Object.setPrototypeOf(instance, proto)` replaces the
    // instance's class prototype. Resolve a method value through ordinary
    // property lookup before any class/native dispatch: that lookup preserves
    // own-property precedence and, for a miss, the per-instance chain is
    // authoritative rather than falling back to the original class vtable.
    // #9502: an evaluated class's chain has the same precedence because two
    // instances with the same template id can inherit different parent methods.
    if jsval().is_pointer() {
        let candidate = jsval().as_pointer::<ObjectHeader>() as usize;
        if crate::value::addr_class::is_above_handle_band(candidate)
            && crate::object::is_valid_obj_ptr(candidate as *const u8)
            && (super::prototype_chain::object_has_individual_class_prototype(candidate)
                // #11391: likewise a `new F()` instance once `F.prototype` moved.
                || super::prototype_chain::class_default_prototype_superseded(candidate))
        {
            let method_key =
                crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
            if !method_key.is_null() {
                let receiver = object();
                let receiver_ptr =
                    JSValue::from_bits(receiver.to_bits()).as_pointer::<ObjectHeader>();
                let method = super::js_object_get_field_by_name(receiver_ptr, method_key);
                // Only the RESOLVED case is authoritative. A miss means the
                // overridden chain simply does not carry this name, and the
                // dispatch tower below still has arms that legitimately answer
                // it — notably the #2874 iterator-helper interception, which
                // resolves `map`/`filter`/`take`/... on a raw iterator that has
                // no such own or inherited property. Returning here on a miss
                // called `undefined` and turned `[...gen().map(f)]` into
                // `TypeError: undefined is not iterable` (#9244). Falling
                // through costs an ordinary lookup on a path that was already
                // taking one.
                let resolved = !method.is_undefined()
                    && crate::closure::is_closure_ptr(crate::value::js_nanbox_get_pointer(
                        f64::from_bits(method.bits()),
                    ) as usize);
                if resolved {
                    let method_handle = root_scope.root_nanbox_f64(f64::from_bits(method.bits()));
                    let bound = crate::closure::clone_closure_rebind_this(
                        method_handle.get_nanbox_f64().to_bits(),
                        object(),
                    );
                    let args = refreshed_args();
                    // `clone_closure_rebind_this` only rewrites a closure that
                    // carries CAPTURES_THIS_FLAG; it returns a native builtin
                    // (and an arrow, and a generator step) UNCHANGED. Native
                    // method bodies take their receiver as the `this`
                    // parameter — the same #7576 property that made the
                    // `%IteratorPrototype%.next` THUNK throw — so without
                    // passing it here `Object.prototype.isPrototypeOf` saw no
                    // `this` ("called on null or undefined") and
                    // `Object(true).valueOf()` saw the wrong one ("called on
                    // incompatible receiver"). #9244. The receiver is re-read
                    // from its root here, after the clone above allocated.
                    return crate::closure::native_call_value_this(
                        f64::from_bits(bound),
                        crate::closure::JsThis::from_f64(object()),
                        args.as_ptr(),
                        args.len(),
                    );
                }
            }
        }
    }
    // No dispatch depth limit: a method call at any depth performs its Get and
    // Call (ECMA-262 13.3.6). Runaway recursion passes a compiled body prologue
    // on every cycle and throws RangeError there (`crate::stack_guard`).

    // #6230: a native-module namespace object (globalThis.process, console, or an
    // imported node module) reached as a dynamic value — `const p = process;
    // p.exit(1)`, `process["exit"](1)`, `p.cwd()`, `p.nextTick(cb)`, dynamic
    // `console.log` — lands here rather than the codegen intrinsic used for the
    // bare `process.exit(...)` form. Route the call to the native-module dispatch
    // with the actual args, so `exit` keeps its code and `cwd()`, dynamic `nextTick` and
    // `console.log` work. Exclude the generic Object.prototype methods and perry-internal
    // (`__perry_*`) hooks so they keep using the shared object dispatch below; everything else
    // is a genuine module method whose result (incl. a legitimate `undefined`) is returned
    // directly — returning unconditionally avoids double-invoking a void method.
    if jsval().is_pointer()
        && !method_name.starts_with("__perry_")
        && !is_namespace_inherited_method(method_name)
    {
        let ns_ptr = jsval().as_pointer::<ObjectHeader>();
        // The POINTER_TAG payload reaching here can be a small registry handle
        // (zlib stream, fetch Request/Response, net.Socket, …) rather than a
        // heap address. `is_valid_obj_ptr` alone does NOT reject the handle
        // band on Linux/Windows/Android/iOS — its heap floor is 0x1000, far
        // below HANDLE_BAND_MAX — so without the band check this dereferences
        // unmapped low memory. macOS masks it behind a 2 TB heap floor, which
        // is why `gz.on("data", …)` on a `zlib.createGzip()` handle segfaulted
        // only on Linux.
        if crate::value::addr_class::is_above_handle_band(ns_ptr as usize)
            && crate::object::is_valid_obj_ptr(ns_ptr as *const u8)
            && (*ns_ptr).class_id == crate::object::native_module::NATIVE_MODULE_CLASS_ID
        {
            // #10848: a method the program REPLACED on the namespace
            // (`console.error = f`, `console[m] = f`) wins over the native
            // implementation — every read of `console.error` already sees it
            // (`native_namespace_user_value` consults both stores a user write
            // can land in); the call must too.
            if let Some(module) = crate::object::native_module::read_native_module_name(ns_ptr) {
                if let Some(result) = namespace_override::call_native_namespace_override(
                    &root_scope,
                    object(),
                    module,
                    method_name,
                    &refreshed_args(),
                ) {
                    return result;
                }
            }
            // Re-read: the override probe above can allocate (and so move the
            // namespace object).
            let ns_ptr = jsval().as_pointer::<ObjectHeader>();
            let ns_args = refreshed_args();
            return crate::object::dispatch_native_module_method(
                ns_ptr as *const ObjectHeader,
                method_name,
                ns_args.as_ptr(),
                ns_args.len(),
            );
        }
    }

    // #4795: `using` / `await using` desugars disposal to
    // `obj.__perry_dispose__()` / `obj.__perry_async_dispose__()`. Class
    // instances resolve these through the renamed vtable method (handled by
    // the generic dispatch below) and native handles (timers, sqlite) special-
    // case the names. But objects that store `[Symbol.dispose]` /
    // `[Symbol.asyncDispose]` under the well-known-symbol key — object literals
    // and dynamically-assigned disposers — won't match the string method name
    // and would fall through to "is not a function". Resolve the symbol-keyed
    // disposer here, with the spec async→sync fallback, before that happens.
    if matches!(method_name, "__perry_dispose__" | "__perry_async_dispose__") {
        if let Some(result) = try_symbol_dispose_dispatch(object(), method_name, args_ptr, args_len)
        {
            return result;
        }
    }
    // #4795: `using x = e` emits `x.__perry_using_check__(isAsync)` at the
    // declaration point so a non-disposable resource throws `TypeError` there
    // (spec `CreateDisposableResource` / `GetDisposeMethod`), before the block
    // body runs — not later at disposal time.
    if method_name == "__perry_using_check__" {
        let want_async =
            args_len > 0 && !args_ptr.is_null() && { crate::value::js_is_truthy(*args_ptr) != 0 };
        return js_using_check_disposable(object(), want_async);
    }
    // #340/#341: TextDecoder / TextEncoder have no arm here. Their instances are ordinary
    // objects linked to a per-family prototype, so a fused dynamic call on a type-erased
    // receiver resolves `decode` / `encode` / `encodeInto` through the generic prototype walk
    // below, exactly as it does for a user class.
    // #5961/#6710: native URLSearchParams (class_id == 0, leading `_entries`
    // slot) AND `class X extends URLSearchParams` subclass instances resolve
    // their method surface via static type-directed lowering. A fused dynamic
    // call on a type-erased receiver lands here — dispatch the covered surface
    // to the natives (shape-probed for the native form, hidden backing for the
    // subclass) before the generic field-scan misses.
    if let Some(result) = crate::url_hooks::try_url_search_params_dynamic_dispatch(
        object(),
        method_name,
        args_ptr,
        args_len,
    ) {
        return result;
    }
    // Generic `Array.prototype` mutators borrowed onto a plain array-like
    // object (`Array.prototype.splice.call(obj, …)` whose synthesized member
    // call dispatches by name with no own method). The dense array arms further
    // down cast any pointer receiver to `ArrayHeader`, corrupting a real
    // object's layout. Route a plain-object receiver to the spec-generic engine.
    // Returns `None` for real arrays / typed arrays / buffers / primitives, and
    // for objects that own a user method of this name — the hot paths and user
    // methods are untouched. (The `obj.pop = Array.prototype.pop` borrow shape
    // is handled by the real prototype-method thunks instead.)
    if matches!(
        method_name,
        "pop" | "shift" | "push" | "unshift" | "reverse" | "splice" | "sort" | "concat"
    ) {
        if let Some(result) =
            crate::array::try_object_arraylike_mutator(object(), method_name, args_ptr, args_len)
        {
            return result;
        }
    }
    // `class X extends Array` — inherited *read* Array methods
    // (`map`/`filter`/`join`/`at`/`indexOf`/`forEach`/`reduce`/…). The mutator
    // arm above already routes the mutating family through the relaxed
    // plain-object guard, and the `dispatch_arraylike_read_method` call further
    // down only fires for Proxy receivers, so a subclass instance's read methods
    // have no arm otherwise and fall through to "<m> is not a function". Gated on
    // the receiver actually being an Array-subclass instance, so ordinary objects
    // and non-Array class instances keep their existing dispatch untouched.
    if matches!(
        method_name,
        "forEach"
            | "map"
            | "filter"
            | "some"
            | "every"
            | "find"
            | "findIndex"
            | "findLast"
            | "findLastIndex"
            | "reduce"
            | "reduceRight"
            | "indexOf"
            | "lastIndexOf"
            | "includes"
            | "at"
            | "join"
            | "slice"
            | "concat"
    ) && crate::array::is_array_subclass_instance(object())
        // Defer to a user override (own callable field of this name), matching
        // the own-slot gate in the mutator path.
        && !crate::array::object_owns_user_method(object(), method_name)
    {
        let args = refreshed_args();
        if let Some(result) = crate::array::dispatch_arraylike_read_method(
            object(),
            method_name,
            args.as_ptr(),
            args.len(),
        ) {
            return result;
        }
    }
    // A plain object whose [[Prototype]] chain contains a real array
    // (`function foo() {}; foo.prototype = new Array(1, 2, 3); new foo()`)
    // inherits the `Array.prototype` methods through that array, but the
    // field-scan dispatch below finds no own/proto slot for them and threw
    // "<m> is not a function" (test262 filter/15.4.4.20-6-*,
    // some/15.4.4.17-8-*, map/15.4.4.19-9-3). Route the generic array-like
    // engine; receivers with an own user method or no array on the chain
    // fall through unchanged.
    if matches!(
        method_name,
        "forEach"
            | "map"
            | "filter"
            | "some"
            | "every"
            | "find"
            | "findIndex"
            | "findLast"
            | "findLastIndex"
            | "reduce"
            | "reduceRight"
            | "indexOf"
            | "lastIndexOf"
            | "includes"
            | "at"
            | "join"
            | "slice"
            | "sort"
            | "concat"
    ) {
        if let Some(result) =
            crate::array::try_array_proto_chain_method(object(), method_name, args_ptr, args_len)
        {
            return result;
        }
    }
    // #4795: dynamic dispatch for `DisposableStack` / `AsyncDisposableStack`
    // instance methods. The codegen fast path handles statically-typed stack
    // locals, but a stack held in an `any`-typed value — e.g. the result of
    // `stack.move()` — reaches the generic dispatcher, where the class id has
    // no user vtable and would otherwise surface "dispose is not a function".
    // Gated on the method name first so unrelated dynamic calls don't pay the
    // `object_ptr_from_value` class-id probe.
    if matches!(
        method_name,
        "use"
            | "adopt"
            | "defer"
            | "move"
            | "dispose"
            | "disposeAsync"
            | "@@__perry_wk_dispose"
            | "@@__perry_wk_asyncDispose"
    ) {
        if let Some(result) =
            try_disposable_stack_method_dispatch(object(), method_name, args_ptr, args_len)
        {
            return result;
        }
    }

    {
        let raw_addr = if jsval().is_pointer() {
            crate::value::js_nanbox_get_pointer(object()) as usize
        } else {
            0
        };
        // Fetch, stream, and other runtime objects use small tagged handles that
        // are pointer-shaped but not heap allocations. Avoid asking the closure
        // probe to dereference those handles as addresses.
        if crate::value::addr_class::is_above_handle_band(raw_addr)
            && crate::closure::is_closure_ptr(raw_addr)
            && !crate::closure::closure_is_key_deleted(raw_addr, method_name)
        {
            // #10045: own overrides (including AsyncResource.bind) beat the
            // Function.prototype fast paths. Keep those fast paths on a miss:
            // the generic prototype thunks lose arguments-object argArrays
            // (`G.apply(this, arguments)`). An undefined/non-callable selected slot
            // is not a miss: invoking it must throw instead of using a builtin.
            let intrinsic_name = matches!(method_name, "apply" | "call" | "bind" | "toString");
            let override_read = intrinsic_name
                && (crate::closure::closure_has_own_dynamic_prop(raw_addr, method_name)
                    || crate::object::get_accessor_descriptor(raw_addr, method_name).is_some()
                    // A kind prototype can override this inherited name, too.
                    // Once the shape/Pristine proof fails, read the actual slot.
                    || !super::builtin_method::function_ok(object(), method_name.as_bytes()));
            let dyn_val = if !intrinsic_name || override_read {
                let (dyn_val, moved) = key.read_off_closure(raw_addr, method_name);
                if let Some(name) = moved {
                    method_name = name;
                    method_name_ptr = name.as_ptr().cast();
                }
                dyn_val
            } else {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            };
            // A function whose [[Prototype]] chain ends in null through
            // functions inherits nothing: the read above was its whole [[Get]],
            // so a miss selects `undefined` (ECMA-262 10.1.8.1), and calling it
            // throws. Only a miss asks the links; the intrinsic names proved
            // theirs above. The read can collect: the links are asked of the
            // rooted receiver, not of `raw_addr`. A getter or a trap on the chain
            // that answered `undefined` has run: the callee is that value, and
            // the arms below would run the code a second time.
            let selected = dyn_val.to_bits() != crate::value::TAG_UNDEFINED
                || override_read
                || (!intrinsic_name
                    && (crate::closure::closure_chain_ends_in_null(
                        crate::value::js_nanbox_get_pointer(object()) as usize,
                    ) || super::method_call::lookup_is_observable(
                        object(),
                        method_name.as_bytes(),
                    )));
            if selected {
                let dyn_val = root_scope.root_nanbox_f64(dyn_val);
                // The permissive value-call bridge returns undefined for
                // nullish callees. A member invocation must instead reject
                // every non-callable selected value, an own `null` included
                // (ECMA-262 7.3.13 Call). The prototype-object probe may
                // allocate, so keep the resolved method in a mutable root.
                if !crate::proxy_hooks::proxy_wraps_callable(dyn_val.get_nanbox_f64())
                    && !crate::object::is_function_prototype_object_value(dyn_val.get_nanbox_f64())
                {
                    throw_member_not_a_function(&key, "", method_name);
                }
                // #6438: same rebind as the GC_TYPE_CLOSURE arm below —
                // `closure_get_dynamic_prop` may return a method read off the
                // closure's `Object.setPrototypeOf` proto, whose bound `this`
                // (an object-literal method binds the literal) would otherwise
                // win over the receiver argument and leave `this` as the PROTO.
                let bound = crate::closure::clone_closure_rebind_this(
                    dyn_val.get_nanbox_u64(),
                    f64::from_bits(object().to_bits()),
                );
                // #7803: `clone_closure_rebind_this` above ALLOCATES, so the
                // caller's raw `args_ptr` buffer holds pre-move addresses from
                // here on. `arg_handles` is what the collector rewrites; the
                // buffer is not. Same reasoning as #7528's receiver fix, which
                // introduced `refreshed_args` and reached ten sites but not
                // this one.
                let call_args = refreshed_args();
                let result = if crate::proxy_hooks::proxy_is_proxy(f64::from_bits(bound)) == 1 {
                    crate::proxy_hooks::call_proxy_value_with_this(
                        f64::from_bits(bound),
                        object(),
                        &call_args,
                    )
                } else {
                    crate::closure::native_call_value_this(
                        f64::from_bits(bound),
                        crate::closure::JsThis::from_f64(object()),
                        call_args.as_ptr(),
                        call_args.len(),
                    )
                };
                return result;
            }
            // #10423: `fn.constructor(p, body)` with no own `constructor` calls
            // the inherited one — the `Function` constructor (or a generator
            // function's intrinsic one) — exactly as the `fn.constructor` read
            // resolves it (`get_field_by_name_tail.rs`). Every other miss on a
            // function receiver ends in the empty-object stub below.
            if method_name == "constructor" {
                let ctor = crate::object::generator_function_constructor_of(raw_addr)
                    .unwrap_or_else(|| crate::object::builtin_constructor_value("Function"));
                let ctor = root_scope.root_nanbox_f64(ctor);
                // The global lookup allocates; re-read the rooted arguments.
                let call_args = refreshed_args();
                return crate::closure::js_native_call_value(
                    ctor.get_nanbox_f64(),
                    crate::closure::plain_call_receiver(),
                    call_args.as_ptr(),
                    call_args.len(),
                );
            }
            // `fn.length()` / `fn.name()` — the own slots hold a number /
            // string, never a callable; calling one is a TypeError
            // (`f.length is not a function`), not a read.
            if matches!(method_name, "length" | "name") {
                throw_member_not_a_function(&key, "", method_name);
            }
        }
    }

    // A method stored as an own accessor — `{ get next() { return fn } }` or
    // `Object.defineProperty(o, "next", { get })` — must invoke the getter
    // (this = receiver) to obtain the method function, then call THAT. The big
    // dispatch below reads the raw field slot, which holds no callable for an
    // accessor-only property, so a fused `o.next(args)` mis-resolved to
    // undefined (decomposed `const f = o.next; f(args)` worked because the read
    // goes through the getter-aware property path). Hit by `yield*` over a
    // sync/async iterator whose `next`/`value`/`done` are getters (test262
    // yield-star-* with `get next()`). `get_accessor_descriptor` is a cheap
    // keyed HashMap lookup (no deref), gated on the accessor hot-path flag so
    // non-accessor programs skip it entirely.
    if jsval().is_pointer() {
        let obj_usize = crate::value::js_nanbox_get_pointer(object()) as usize;
        if crate::value::addr_class::is_above_handle_band(obj_usize) {
            if let Some(acc) = crate::object::get_accessor_descriptor(obj_usize, method_name) {
                if acc.get != 0 {
                    let getter = (acc.get & crate::value::POINTER_MASK)
                        as *const crate::closure::ClosureHeader;
                    if !getter.is_null() {
                        let method_fn = crate::closure::js_closure_call0(
                            getter,
                            crate::closure::JsThis::from_f64(object()),
                        );
                        let bound = crate::closure::clone_closure_rebind_this(
                            method_fn.to_bits(),
                            object(),
                        );
                        // #7803: two collection points above this line — the
                        // getter is USER CODE and the rebind allocates — so
                        // the caller's raw buffer is stale. Re-read the rooted
                        // arguments.
                        let call_args = refreshed_args();
                        return crate::closure::native_call_value_this(
                            f64::from_bits(bound),
                            crate::closure::JsThis::from_f64(object()),
                            call_args.as_ptr(),
                            call_args.len(),
                        );
                    }
                }
            }
        }
    }

    // Check if this is a JS handle (V8 object from JS runtime)
    if crate::value::is_js_handle(object()) {
        let func_ptr =
            crate::value::JS_HANDLE_CALL_METHOD.load(std::sync::atomic::Ordering::SeqCst);
        if !func_ptr.is_null() {
            let func: unsafe extern "C" fn(f64, *const i8, usize, *const f64, usize) -> f64 =
                std::mem::transmute(func_ptr);
            let result = func(
                object(),
                method_name_ptr,
                method_name_len,
                args_ptr,
                args_len,
            );
            return result;
        }
        // No JS-handle dispatcher: return JS `undefined`. The literal must be
        // TAG_UNDEFINED (0x7FFC_..._0001); an earlier copy used the bit pattern
        // 0x7FF8_..._0001, which is a *signaling NaN* (a JS number), not
        // undefined. A method call that fell through here (e.g. an iterator's
        // `.next()` whose receiver reached this path) then returned that sNaN,
        // which the `for…of` lazy-loop's `js_iterator_result_validate` rejected
        // with "Iterator result is not an object".
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }

    // #4661 follow-up: a *fused* method call `proxy.method(args)` on a Proxy
    // receiver. The decomposed form `const f = proxy.method; f(args)` already
    // works because the property read routes through `js_proxy_get`. The fused
    // form, however, reaches this generic dispatcher with the proxy id intact.
    // Proxy ids encode to small pointer-tagged values (band 0xF0000..0x200000),
    // so without this guard the receiver is misclassified as a native-module
    // *integer handle* by the `raw_ptr < 0x200000` small-handle dispatch below
    // (when an app links a native handle dispatcher, e.g. mysql2 / Fastify),
    // which returns null for an unknown id — silently dropping the call.
    //
    // Mirror the spec: `Get(proxy, "method")` (honors the get trap / forwards
    // through the target's prototype chain) then `Call(method, proxy, args)`
    // with `this` bound to the proxy itself.
    if crate::proxy_hooks::proxy_is_proxy(object()) == 1 {
        let key = crate::string::js_string_from_bytes(
            method_name_ptr as *const u8,
            method_name_len as u32,
        );
        let key_box = f64::from_bits(JSValue::string_ptr(key).bits());
        let key_handle = root_scope.root_nanbox_f64(key_box);
        let method_value = crate::proxy_hooks::proxy_get(
            object_handle.get_nanbox_f64(),
            key_handle.get_nanbox_f64(),
        );
        let method_handle = root_scope.root_nanbox_f64(method_value);
        // First Get the method through the trap. Only the actual Array
        // builtin may enter the generic engine; a trap's replacement must
        // be called with the original Proxy receiver.
        if crate::object::native_module::builtin_closure_is_native_non_constructor_value(
            method_handle.get_nanbox_f64(),
        ) && crate::object::is_array_prototype_method_value(
            method_handle.get_nanbox_f64(),
            method_name,
        ) {
            let args = refreshed_args();
            if let Some(result) = crate::array::dispatch_arraylike_read_method(
                object(),
                method_name,
                args.as_ptr(),
                args.len(),
            ) {
                return result;
            }
        }
        let args = refreshed_args();
        // The proxy is the call's receiver, matching the receiver semantics
        // of a normal `obj.method(args)` invocation. A canonical class-method
        // value takes it as its call-time `this` in `dispatch_bound_method`
        // (#6699 routes a proxy receiver through there).
        let proxy_class_id =
            crate::proxy_hooks::proxy_target_class_id(object_handle.get_nanbox_f64());
        let is_static_class_method = proxy_class_id.is_some_and(|class_id| {
            crate::object::class_registry::lookup_static_method_in_chain(class_id, method_name)
                .is_some()
        });
        if is_static_class_method {
            crate::object::static_this_arm(object_handle.get_nanbox_f64());
        }
        let result = crate::closure::native_call_value_this(
            method_handle.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
            args.as_ptr(),
            args.len(),
        );
        if is_static_class_method {
            crate::object::static_this_disarm();
        }
        return result;
    }

    // #10943: an own property BEATS the builtin. Every kind dispatcher below
    // resolves a method by NAME against the receiver's kind — a Map's `get`, a
    // Date's `getTime` — and none of them consults the receiver's own
    // properties, so `const m = new Map(); m.get = () => 1; m.get()` ran
    // `Map.prototype.get`. Reflection already disagreed with the call:
    // `typeof`, `hasOwnProperty` and `Object.keys` all see the own property.
    //
    // Resolved and called HERE, in Get-then-Call order, the way the Proxy arm
    // above does it. A BORROWED builtin (`m.get = Map.prototype.get`) is not a
    // user method and falls through to the native arms — dispatching it by
    // name again is how an earlier attempt recursed until the stack ran out.
    if let Some(result) = crate::object::own_override::call_own_user_method(
        object,
        method_name,
        // SAFETY: a call site's callee text is a static NUL-terminated string.
        unsafe { key.callee_text() },
        refreshed_args,
    ) {
        return result;
    }

    // A typed array, Uint8Array or Buffer with a [[Prototype]] of its own (a
    // subclass instance, `Reflect.construct(Uint16Array, args, F)`'s
    // `F.prototype` (OrdinaryCreateFromConstructor), a relinked view) does
    // not read its kind's builtins, and the kind dispatchers below answer by
    // NAME: the call is `Call(Get(recv, name), recv, args)`.
    if let Some(result) = relinked_byte_view_call(object(), method_name, refreshed_args) {
        return result;
    }

    // (The Object.prototype names of a Promise, an Error, a typed array and a
    // byte view were answered by `call_object_proto_name`.)
    //
    // `hasOwnProperty` / `propertyIsEnumerable` on a receiver that is not an
    // ordinary object (a primitive, function, class, array, collection, typed
    // array, …): the kind dispatchers below answer by name, and for these two
    // names their answers are wrong (`undefined`, or `true` for any key). The
    // receiver's own property was consulted just above; its kind's prototype
    // carries the builtin, so the builtin answers. An ordinary object goes on
    // to the common arm, which reads the method off its prototype chain.
    if matches!(method_name, "hasOwnProperty" | "propertyIsEnumerable")
        && !is_ordinary_object_receiver(object())
    {
        return call_builtin_object_proto_method(object(), method_name, &refreshed_args());
    }

    if let Some(r) = primitive_methods::dispatch_primitive(
        &root_scope,
        &object_handle,
        &arg_handles,
        object(),
        method_name,
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
    ) {
        return r;
    }

    if let Some(r) = string_methods::dispatch_string(
        &root_scope,
        &object_handle,
        &arg_handles,
        object(),
        method_name,
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
    ) {
        return r;
    }

    if let Some(r) = handle_methods::dispatch_handle(
        &root_scope,
        &object_handle,
        &arg_handles,
        object(),
        method_name,
        key.callee_text,
        args_ptr,
        args_len,
    ) {
        return r;
    }

    if let Some(r) = collection_methods::dispatch_map_set(
        &root_scope,
        &object_handle,
        &arg_handles,
        object(),
        method_name,
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
    ) {
        return r;
    }

    if let Some(r) = collection_methods::dispatch_raw_pointer(
        &root_scope,
        &object_handle,
        &arg_handles,
        object(),
        method_name,
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
    ) {
        return r;
    }

    if let Some(r) = common_methods::dispatch_common(
        &root_scope,
        &object_handle,
        &arg_handles,
        object(),
        method_name,
        method_name_ptr,
        method_name_len,
        args_ptr,
        args_len,
    ) {
        return r;
    }

    // If it's an object with a method stored as a closure in a field,
    // try to find and call it
    if jsval().is_pointer() {
        let obj = jsval().as_pointer::<ObjectHeader>();

        // Validate this is an ObjectHeader, not some other heap type, from the
        // GcHeader. `NULL_OBJECT_BYTES`, the one GcHeader-less receiver, classifies from
        // whatever precedes it in `.data`.
        // Guard: ensure we can safely read GC_HEADER_SIZE bytes before obj
        if (obj as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
            return 0.0;
        }

        let gc_header =
            (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let gc_type = (*gc_header).obj_type;

        // Issue #618: closure receivers (GC_TYPE_CLOSURE) — look up the method
        // name in the closure's dynamic-prop side-table. If a callable
        // closure is stored there (via the IIFE-namespace pattern
        // `((sql2) => { sql2.identifier = ...; })(sql)`), dispatch
        // through `js_native_call_value`. Pre-fix this path returned the
        // NULL_OBJECT_BYTES stub for any method call on a closure, so
        // the call result was an empty object stub instead of the
        // dynamic-prop closure's return value.
        let is_closure = gc_type == crate::gc::GC_TYPE_CLOSURE;
        if is_closure {
            let (dyn_val, moved) = key.read_off_closure(obj as usize, method_name);
            if let Some(name) = moved {
                method_name = name;
            }
            if dyn_val.to_bits() != crate::value::TAG_UNDEFINED {
                let recv_bits = jsval().bits();
                // #6438: `closure_get_dynamic_prop` also walks the closure's
                // `Object.setPrototypeOf` chain, so `dyn_val` may be a method
                // read off the PROTO object — and an object-literal method
                // carries a bound `this` (the literal). A bound `this` wins over
                // the receiver argument, so passing the receiver alone left
                // `this` as the PROTO. Rebind to the receiver, exactly as the
                // ObjectHeader arm does for its inherited-field dispatch
                // (`clone_closure_rebind_this` + the receiver argument) — that
                // asymmetry is why a plain-object receiver worked and a FUNCTION
                // receiver did not.
                //
                // @effect/platform's HttpApiGroup is built this way:
                //
                //   const Proto = { prefix() { Record.map(this.endpoints, …) }, … }
                //   const makeProto = (options) => {
                //     function HttpApiGroup() {}
                //     Object.setPrototypeOf(HttpApiGroup, Proto)
                //     return Object.assign(HttpApiGroup, options)   // own props on a FUNCTION
                //   }
                //
                // so `group.prefix("/api")` ran with `this === Proto`, read
                // `this.endpoints` as undefined, and threw
                // "Cannot convert undefined or null to object" out of
                // `Object.keys` — killing `HttpApi` construction at module init.
                let bound = crate::closure::clone_closure_rebind_this(
                    dyn_val.to_bits(),
                    f64::from_bits(recv_bits),
                );
                // The read and the clone above allocate: the receiver and the
                // arguments come from their roots.
                let call_args = refreshed_args();
                return crate::closure::native_call_value_this(
                    f64::from_bits(bound),
                    crate::closure::JsThis::from_f64(object()),
                    call_args.as_ptr(),
                    call_args.len(),
                );
            }
            // Nothing on the function's own properties or its prototype chain
            // answers `method_name` (the Function.prototype and Object.prototype
            // builtins were dispatched above; a deleted key reads as absent), so
            // the member call has no callee: a TypeError, as in node (`delete f.m; f.m()` throws).
            throw_member_not_a_function(&key, "", method_name);
        }

        if let Some(r) = crate::builtins::try_console_instance_method_dispatch(
            obj,
            method_name,
            args_ptr,
            args_len,
        ) {
            return r;
        }

        // #1387: synthesized `PerformanceEntry#toJSON()`. Entry objects are
        // plain shaped objects with no stored `toJSON` field, so the
        // field-scan dispatch below would miss it. A bound-method read (from
        // the property-get intercept) routes here via `dispatch_bound_method`,
        // and a direct `entry.toJSON()` call lands here too — both serialize
        // the entry's fields into a plain object. Safe to read the header:
        // `obj` is a validated heap object (gc_type read above).
        if method_name == "toJSON"
            && crate::gc_type_is_object!(gc_type)
            && crate::perf_hook_slots::is_perf_entry_object(obj)
        {
            return crate::perf_hook_slots::perf_entry_to_json(object());
        }

        // Same shape of synthesis for `performance.nodeTiming.toJSON()`: the
        // PerformanceNodeTiming entry carries its milestones as own fields, and
        // Node's `toJSON` lives on the prototype — so it must NOT become an own
        // key here (`Object.keys(nodeTiming)` is pinned at the 12 milestones).
        if method_name == "toJSON"
            && crate::gc_type_is_object!(gc_type)
            && crate::perf_hook_slots::is_node_timing_object(obj)
        {
            return crate::perf_hook_slots::node_timing_to_json(object());
        }

        // WeakMap/WeakSet dynamic method dispatch (issue #1757/#1758): these
        // are GcHeader-backed objects stamped with a reserved class_id, so a
        // WeakMap reaching here through an `any`-typed binding (effect's
        // `globalValue(() => new WeakMap())`) still routes has/get/set/delete/
        // add to the js_weak* helpers instead of throwing "has is not a
        // function". The class_id guard + routing live in weakref.rs.
        if let Some(r) =
            crate::object::try_weak_method_dispatch(obj, object(), method_name, args_ptr, args_len)
        {
            return r;
        }

        if crate::gc_type_is_not_object!(gc_type) {
            // An exotic receiver (an Error instance, gc type ERROR) of a class
            // whose methods live on its prototype chain rather than in a
            // class-id method table: a class expression or a function-nested
            // `class extends Error` evaluated per evaluation (opencode's
            // `NamedError.create(...)` classes and their `toObject()`). The
            // tower's class arms key on `GC_TYPE_OBJECT`, so the method is
            // found the way a member call specifies it: [[Get]] on the
            // receiver, then Call with the receiver as `this`.
            let method_key =
                crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
            let method = if method_key.is_null() {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            } else {
                let receiver_ptr = jsval().as_pointer::<ObjectHeader>();
                f64::from_bits(super::js_object_get_field_by_name(receiver_ptr, method_key).bits())
            };
            if crate::collection_iter::is_callable(method) {
                let args = refreshed_args();
                return crate::closure::native_call_value_this(
                    method,
                    crate::closure::JsThis::from_f64(object()),
                    args.as_ptr(),
                    args.len(),
                );
            }
            // A live exotic receiver whose chain has no such callable (an
            // Error; an Array, a Date or a typed array behind a class
            // annotation, `p.m()` with `p: P` given `[7, 8]`): the member call
            // has no callee, node's TypeError `p.m is not a function`. The
            // null-object stub this arm returned before (#645: a chained call
            // on a heap object that dispatches no such method) is an ordinary
            // object (`GC_TYPE_OBJECT`) and never reaches this arm.
            throw_member_not_a_function(&key, "", method_name);
        }

        // Overflow owns the current key list after a delete or descriptor
        // change, even while the birth shape still lists the original keys.
        let keys_view = crate::object::object_keys(obj);
        let keys = keys_view.arr();
        let key_count = keys_view.count() as usize;

        if !keys.is_null() {
            // Validate keys_array pointer before dereferencing
            let keys_ptr = keys as usize;
            if (keys_ptr as u64) >> 48 != 0 || keys_ptr < 0x10000 {
                return crate::object::null_stub_value();
            }
            // Issue #62 phase B: removed macOS "ASCII-like pointer" heuristic —
            // mimalloc + arena strings produce valid heap pointers with bytes
            // 32-39 in the 0x20-0x7E range, causing false positives. The call
            // into `js_object_get_field_by_name` below performs its own
            // GcHeader-based validation.

            // Search for the method in the object's fields
            // Sanity check key_count
            if key_count > 65536 {
                return crate::object::null_stub_value();
            }
            if let Some(slot) =
                own_slot::find_method_slot(keys_view, key_count as u32, method_name.as_bytes())
            {
                // An optional layout slot holding the hole is absent. Its
                // method must be looked up on the prototype, as for [[Get]].
                let field_val = crate::object::key_attrs::object_slot_data(obj as *const _, slot);
                if field_val.bits() != crate::value::TAG_HOLE {
                    // Keep the existing boxed and legacy raw-closure bridge.
                    let bound = crate::closure::clone_closure_rebind_this(
                        field_val.bits(),
                        f64::from_bits(jsval().bits()),
                    );
                    return crate::closure::native_call_value_this(
                        f64::from_bits(bound),
                        crate::closure::JsThis::from_f64(object()),
                        args_ptr,
                        args_len,
                    );
                }
            }
        }

        let method_key =
            crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
        if !method_key.is_null() {
            let inherited =
                super::prototype_chain::resolve_inherited_field(obj as usize, method_key)
                    .or_else(|| unsafe {
                        // A plain object's implicit Object.prototype is not stored in
                        // the recorded-prototype table. Property reads already use
                        // this guarded fallback, so direct `obj.method()` dispatch
                        // must consult it too (including user-added methods such as a
                        // borrowed Array.prototype.join). The helper rejects arrays,
                        // exotic/null-prototype objects, and explicit overrides.
                        super::field_get_set::ordinary_object_prototype_property_value(
                            obj, method_key,
                        )
                    })
                    .or_else(|| unsafe {
                        // Elements-backed Array-subclass instances inherit `fill`
                        // instead of carrying a bound enumerable own closure (#8953).
                        // A class method or explicit per-instance prototype wins; only
                        // the ordinary class chain reaches Array.prototype here.
                        let class_id = (*obj).class_id;
                        if method_name != "fill"
                            || super::prototype_chain::object_static_prototype(obj as usize)
                                .is_some()
                            || !crate::array::is_array_subclass_class_id(class_id)
                            || class_method_slot_target(class_id, method_name).is_some()
                        {
                            return None;
                        }
                        super::field_get_set::array_prototype_property_value(
                            method_name,
                            obj as usize,
                        )
                    });
            if let Some(field_val) = inherited {
                if !field_val.is_undefined() && !field_val.is_null() {
                    let bound = crate::closure::clone_closure_rebind_this(
                        field_val.bits(),
                        f64::from_bits(jsval().bits()),
                    );
                    let result = crate::closure::native_call_value_this(
                        f64::from_bits(bound),
                        crate::closure::JsThis::from_f64(object()),
                        args_ptr,
                        args_len,
                    );
                    return result;
                }
            }
        }

        // A class instance's method: the property its prototype chain's
        // shapes name (`class_holder`), the class's prototype object built
        // first if no read has built it yet.
        if let Some(result) = class_holder::call_class_instance_member(
            &object_handle,
            &arg_handles,
            (*obj).class_id,
            &key,
            method_name,
            args_ptr,
            args_len,
        ) {
            return result;
        }
    }

    // Issue #510: throw `TypeError: <expr> is not a function` when
    // the receiver is a non-string primitive (number / int32 / bool /
    // bigint) and dispatch above didn't fire. Node auto-boxes
    // primitives via Number/Boolean/BigInt prototypes; when the
    // prototype lookup yields undefined, the call site throws.
    // Without primitive auto-boxing, Perry must surface the same
    // diagnostic at dispatch time — silently returning the
    // null-object sentinel (the historical fall-through below) lets
    // typo'd method calls run as no-ops, masking real bugs.
    //
    // Strings don't reach this catch-all in the typical case —
    // codegen's `lower_string_method` intercepts string-typed
    // receivers and throws there directly (matching ABI). The string
    // arm is left in here for the rare path where a string flows
    // through dynamic dispatch (e.g. raw NaN-boxed receiver from a
    // Map.get() result the user typed as `any`).
    //
    // Real-object receivers keep the `NULL_OBJECT_BYTES`
    // fall-through. Many existing call paths use this dispatcher as
    // a generic shortcut and rely on the silent null-object return
    // for unknown methods; tightening that is tracked separately.
    //
    // Issue #511: `undefined` / `null` receivers must throw a node-shaped
    // `TypeError: Cannot read properties of <kind> (reading '<method>')`
    // and exit 1. Codegen's `Expr::PropertyGet` lowering already throws
    // on the bare property read (`obj.foo`, issue #462), but the
    // `Call { callee: PropertyGet }` shortcut in `lower_call.rs`
    // routes `obj.foo()` straight to `js_native_call_method` without
    // re-evaluating the receiver through PropertyGet — so the codegen
    // gate never fires for the call form. Without this arm, `x.foo()`
    // on `undefined` silently returned `NULL_OBJECT_BYTES` and the
    // process exited 0, breaking CI gates that rely on non-zero exit
    // for uncaught errors. Earlier toString/bind/push/pop/length match
    // arms intentionally short-circuit before this point so existing
    // Perry code that calls those on `undefined`/`null` keeps working
    // (Perry-ism — Node throws there too, but tightening that breaks
    // unrelated callers; the typo case below is what we want to surface).
    if jsval().is_undefined() || jsval().is_null() {
        let is_null_u32 = if jsval().is_null() { 1u32 } else { 0u32 };
        crate::error::js_throw_type_error_property_access(
            is_null_u32,
            method_name.as_ptr(),
            method_name.len(),
        );
    }
    // #9675: no BARE-heap-pointer recovery here: reboxing any word whose magnitude looks like a
    // heap address would dispatch a genuine subnormal double as an object. The decision lives at
    // this function's ENTRY, where an owner is asked before the first probe runs: a vouched bare
    // pointer is reboxed under its true tag AND rooted, and an unvouched one is dispatched as the
    // number it is. Nothing address-shaped reaches this point. See `bare_receiver`.
    let primitive_kind: Option<&'static str> = if jsval().is_any_string() {
        Some("string")
    } else if jsval().is_number() {
        Some("number")
    } else if jsval().is_bool() {
        Some("boolean")
    } else if jsval().is_bigint() {
        Some("bigint")
    } else {
        None
    };
    if let Some(kind) = primitive_kind {
        let builtin_name = match kind {
            "string" => Some(b"String".as_slice()),
            "number" => Some(b"Number".as_slice()),
            "boolean" => Some(b"Boolean".as_slice()),
            "bigint" => Some(b"BigInt".as_slice()),
            _ => None,
        };
        if let Some(name) = builtin_name {
            if let Some(result) = call_primitive_builtin_prototype_method(
                object(),
                name,
                method_name,
                args_ptr,
                args_len,
            ) {
                return result;
            }
        }
        // NOTE: a bare member READ `str.length` mis-lowered to a 0-arg method
        // call is recovered in `js_native_call_method_nullsafe` (the entrypoint
        // codegen emits for the native-instance member-read fallback), NOT here:
        // this plain entrypoint serves genuine `("abc" as any).length()` calls,
        // which must keep throwing the spec-required TypeError.
        throw_member_not_a_function(&key, kind, method_name);
    }

    // Issue #648: real-object receivers also throw when the method
    // doesn't exist anywhere in the dispatch chain (no field-stored
    // closure, no class vtable entry, no prototype walk hit). Pre-fix
    // this catch-all returned `NULL_OBJECT_BYTES` so codegen wouldn't
    // SIGSEGV when it NaN-unboxed the result and dereferenced it as a
    // pointer — but that masked typo'd method calls as silent no-ops
    // and was the single largest source of cascading parity failures
    // (`test_parity_timers` hung waiting on `timers.setTimeout` which
    // silently no-op'd; many other parity tests truncated mid-script
    // when an unimplemented binding's method silently no-op'd inside
    // the surrounding async path). Now we throw the standard `<prop>
    // is not a function` TypeError, which `try`/`catch` catches (per
    // #596's exception-routing fix).
    // Even though this path throws a catchable TypeError, frameworks with broad
    // `try`/`catch` (effect's fiber runtime) swallow it into a die defect that
    // surfaces far downstream as a stray `{}` — hiding the real call site. Print
    // a located report first so `PERRY_DISPATCH_DIAG=1` names the missing
    // method+receiver before the throw is caught.
    // `class X extends Promise`: inherited `then`/`catch`/`finally` dispatch
    // against the hidden backing Promise cell. A subclass override (own field /
    // vtable / prototype method) has already been consulted above, so only a
    // genuinely inherited builtin reaches here. Pass the instance as `this` so
    // the reified thunk unwraps the backing cell and species-chains via
    // `receiver.constructor`. (Covers the `X.resolve().finally().then()` chains
    // that codegen dispatches straight through `js_native_call_method`.)
    if jsval().is_pointer() && matches!(method_name, "then" | "catch" | "finally") {
        if crate::promise::subclass_backing_promise(object()).is_some() {
            #[cfg(feature = "native-host-objects")]
            let method = if crate::gc::host_active() {
                Some(
                    crate::object::global_this::host_promise_intrinsics::property(
                        object(),
                        method_name,
                    ),
                )
            } else {
                crate::promise::promise_proto_method(method_name)
            };
            #[cfg(not(feature = "native-host-objects"))]
            let method = crate::promise::promise_proto_method(method_name);
            if let Some(m) = method {
                let args = refreshed_args();
                return crate::closure::native_call_value_this(
                    m,
                    crate::closure::JsThis::from_f64(object()),
                    args.as_ptr(),
                    args.len(),
                );
            }
        }
    }

    // A native-base subclass instance (`class X extends Response`, a Temporal
    // subclass, an inherits-pattern alias): every user-defined layer (own
    // fields, vtable, prototype walk) has missed, so only an inherited
    // built-in reaches here, and it runs on the instance's native backing.
    {
        let args = refreshed_args();
        if let Some(result) = proto_dispatch::call_on_native_backing(object(), method_name, &args) {
            return result;
        }
    }

    // Exotic receivers (RegExp / Date / Error) with a user-assigned own
    // property that is a callable: `var r = /x/; r.f = function(){...}; r.f()`
    // and `String.prototype.toLowerCase.call`-style borrows like
    // `reg.toLowerCase = String.prototype.toLowerCase; reg.toLowerCase()`
    // (test262 String/prototype/{toLowerCase,toUpperCase,...}/*_A1_T14). These
    // objects store dynamic props in the exotic-expando side table, not the
    // ObjectHeader field map, so the field/vtable/prototype dispatch above
    // never sees them. Look the name up there; if it is a callable, invoke it
    // with the receiver as `this` (matching the closure-field dispatch path
    // above).
    if jsval().is_pointer() {
        if let Some((addr, kind)) = super::exotic_expando::exotic_expando_kind_of_value(object()) {
            if let Some(bits) = super::exotic_expando::value_lookup(kind, addr, method_name) {
                let candidate = f64::from_bits(bits);
                if crate::collection_iter::is_callable(candidate) {
                    let result = crate::closure::native_call_value_this(
                        candidate,
                        crate::closure::JsThis::from_f64(object()),
                        args_ptr,
                        args_len,
                    );
                    return result;
                }
            }
        }
    }

    #[cfg(feature = "native-host-objects")]
    if let Some(value) = host_method_fallback::call(object(), method_name, refreshed_args) {
        return value;
    }
    crate::object::class_registry::report_dispatch_miss(
        "call-method (no method/field/proto match)",
        object(),
        method_name,
        "throws \"<m> is not a function\"",
    );
    throw_member_not_a_function(&key, "", method_name);
}

/// Preserve the exact property key for method calls whose UTF-8 byte spelling
/// contains a WTF-8 surrogate. The general dispatch tower below is optimized
/// around Rust `str`; converting such a key lossily changes it to U+FFFD before
/// the ordinary class/prototype lookup can answer it.
///
/// Valid UTF-8 names keep using the existing specialized tower. For a pointer
/// receiver and invalid UTF-8 key, do the equivalent `Get(receiver, key)` and
/// call the resolved value with the original receiver as `this`.
///
/// # Safety
/// The method-name and argument slices are readable for their supplied
/// lengths.
unsafe fn call_invalid_utf8_method_exact(
    receiver: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if method_name_ptr.is_null() || method_name_len == 0 {
        return None;
    }
    let name_bytes = std::slice::from_raw_parts(method_name_ptr.cast::<u8>(), method_name_len);
    if std::str::from_utf8(name_bytes).is_ok() {
        return None;
    }
    // Keep a stable copy before rooting/allocating anything; the source pointer
    // can refer to storage owned by a moving JS string.
    let name_bytes = name_bytes.to_vec();
    let receiver = canonicalize_bare_gc_receiver(receiver);
    let args = if args_len != 0 && !args_ptr.is_null() {
        std::slice::from_raw_parts(args_ptr, args_len).to_vec()
    } else {
        Vec::new()
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let args = scope.root_nanbox_f64_slice(&args);
    let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
        name_bytes.as_ptr(),
        name_bytes.len() as u32,
    ));
    let key_value = scope.root_nanbox_f64(
        key.with_const_ptr::<crate::StringHeader, _>(crate::value::nanbox_string_key),
    );
    let value = crate::object::js_object_get_index_polymorphic(
        receiver.get_nanbox_u64() as i64,
        key_value.get_nanbox_f64(),
    );
    let value = scope.root_nanbox_u64(value.to_bits());
    let rebound = crate::closure::clone_closure_rebind_this(
        value.get_nanbox_u64(),
        receiver.get_nanbox_f64(),
    );
    let rebound = scope.root_nanbox_u64(rebound);
    // Rebinding can allocate. Refresh both the receiver and arguments only
    // after the callee has been rooted, immediately before entering user code.
    let this_value = receiver.get_nanbox_f64();
    let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    Some(crate::closure::native_call_value_this(
        f64::from_bits(rebound.get_nanbox_u64()),
        crate::closure::JsThis::from_f64(this_value),
        args.as_ptr(),
        args.len(),
    ))
}

#[cfg(test)]
mod undefined_fallback_tests {
    //! Regression: a method call that falls through to a "no dispatcher →
    //! return undefined" path must hand back JS `undefined`
    //! (`TAG_UNDEFINED` = 0x7FFC_..._0001), NOT the bit pattern
    //! 0x7FF8_..._0001. The latter is a *signaling NaN* — i.e. a JS *number* —
    //! so it slips past every "is this an object?" check. In a `for…of` loop
    //! the lazy desugar validates each `iter.next()` result with
    //! `js_iterator_result_validate`; an sNaN there is reported as the
    //! confusing `TypeError: Iterator result is not an object`. This bit
    //! ~9 fallback returns across `native_call_method.rs` and the stdlib handle
    //! dispatcher; the test pins the JS-handle arm (its dispatcher is null in
    //! unit tests, so the fallback is taken deterministically).

    #[test]
    fn js_handle_method_with_no_dispatcher_returns_real_undefined() {
        // A JS-handle-tagged receiver. `JS_HANDLE_CALL_METHOD` is unset in the
        // test process, so `js_native_call_method` takes the no-dispatcher
        // fallback, which must not return an sNaN.
        let handle = f64::from_bits(crate::value::JS_HANDLE_TAG | 7);
        let method = b"next";
        let result = unsafe {
            super::js_native_call_method(
                handle,
                method.as_ptr() as *const i8,
                method.len(),
                std::ptr::null(),
                0,
            )
        };

        // Must be exactly JS `undefined`, and crucially must NOT be a number —
        // an sNaN would pass `is_number()` and masquerade as a value.
        assert_eq!(
            result.to_bits(),
            crate::value::TAG_UNDEFINED,
            "no-dispatcher handle method call must return TAG_UNDEFINED, got {:#018x}",
            result.to_bits()
        );
        assert!(
            !crate::value::JSValue::from_bits(result.to_bits()).is_number(),
            "fallback result must not classify as a JS number (sNaN regression)"
        );

        // And it must satisfy the iterator-result validator's object check the
        // same way real `undefined` does (i.e. it is correctly *rejected* as a
        // non-object, rather than crashing or being misread as a value).
        assert_ne!(
            result.to_bits(),
            0x7FF8_0000_0000_0001,
            "must not be the signaling-NaN sentinel that tripped for…of"
        );
    }
}

#[cfg(test)]
mod primitive_dataprop_recovery_tests {
    //! Regression: a bare `str.length` member READ can be mis-lowered to a 0-arg
    //! `NativeMethodCall` when the HIR mis-classifies the receiver as a
    //! native-instance type (stale/aliased class tag — e.g. wrap-ansi's
    //! per-character `.length` inside an inlined string-width loop). Codegen
    //! emits that fallback through `js_native_call_method_nullsafe`, where the
    //! runtime receiver is really a string with no callable `length` method. `length` on a
    //! string is a data property, so the nullsafe (member-read fallback) entrypoint returns its
    //! value (UTF-16 length) instead of throwing `(string).length is not a function`.
    //! The plain `js_native_call_method` entrypoint, which serves genuine
    //! `("abc" as any).length()` calls, keeps throwing the spec TypeError.

    fn string_value(bytes: &[u8]) -> f64 {
        let s = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        f64::from_bits(crate::value::STRING_TAG | (s as u64 & crate::value::POINTER_MASK))
    }

    #[test]
    fn nullsafe_string_length_member_read_returns_length() {
        let recv = string_value(b"hello\xC3\xA9"); // "helloé" → 6 UTF-16 code units
        let method = b"length";
        let result = unsafe {
            super::js_native_call_method_nullsafe(
                recv,
                method.as_ptr() as *const i8,
                method.len(),
                std::ptr::null(),
                0,
            )
        };
        assert_eq!(
            result, 6.0,
            "string.length member-read recovery must return UTF-16 length"
        );
    }
}

#[cfg(test)]
mod receiver_repr_guard_tests {
    use super::*;

    /// An unarmed ledger must stop at each funnel's single guard. The
    /// diagnostic helper increments a test-only entry counter before doing any
    /// classification, so removing any guard below makes this test fail.
    #[test]
    fn receiver_repr_unarmed_funnels_never_enter_classification() {
        crate::hot_diag::receiver_repr_test_reset();
        crate::hot_diag::receiver_repr_test_arm(false);

        unsafe {
            assert!(gc_pointer_and_type_from_value(1.25).is_none());
            let scope = crate::gc::RuntimeHandleScope::new();
            let object = scope.root_nanbox_f64(1.25);
            assert!(primitive_methods::dispatch_primitive(
                &scope,
                &object,
                &[],
                1.25,
                "receiver_repr_miss",
                std::ptr::null(),
                0,
                std::ptr::null(),
                0,
            )
            .is_none());
        }
        assert_eq!(
            crate::object::prototype_chain::object_static_prototype(1),
            None
        );
        assert_eq!(
            crate::object::field_get_set::get_field_by_name_object_tail(
                std::ptr::null(),
                std::ptr::null(),
            )
            .bits(),
            crate::value::TAG_UNDEFINED,
        );
        assert_eq!(
            crate::object::field_get_set::get_field_miss(std::ptr::null(), std::ptr::null())
                .to_bits(),
            crate::value::TAG_UNDEFINED,
        );

        assert_eq!(
            crate::hot_diag::receiver_repr_test_classification_entries(),
            0,
            "an unarmed funnel entered receiver-representation classification"
        );
    }
}

pub(crate) mod compiled_target;

#[cfg(any(test, target_os = "wasi"))]
pub(crate) use namespace_override::namespace_override_restore_depth;
