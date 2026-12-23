//! `delete obj.x` and object-rest (`{...rest}`) semantics:
//! `js_object_delete_field`, `js_object_delete_dynamic`, `js_object_rest`.
//!
//! Split out of `object.rs` (issue #1103). Pure relocation.

use super::*;

/// Box a `delete` operation's success bit into a JS boolean, throwing a
/// `TypeError` in strict mode when the delete was refused (`deleted == 0`,
/// i.e. the property exists and is non-configurable). Per spec, a strict-mode
/// `delete` whose `[[Delete]]` returns `false` throws; sloppy mode yields
/// `false`. `deleted != 0` always yields `true`.
#[unsafe(no_mangle)]
pub extern "C" fn js_delete_result(deleted: i32, strict: i32) -> f64 {
    if deleted == 0 {
        if strict != 0 {
            let message = "Cannot delete property";
            let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
            crate::exception::throw_core(crate::error::CoreError::type_error(msg));
        }
        return f64::from_bits(crate::value::TAG_FALSE);
    }
    f64::from_bits(crate::value::TAG_TRUE)
}

/// Delete a field from an object by its string key name
/// Returns 1 if the field was deleted (or didn't exist), 0 otherwise
#[unsafe(no_mangle)]
pub extern "C" fn js_object_delete_field(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) -> i32 {
    #[cfg(feature = "native-host-objects")]
    if let Some(target) = crate::object::host_objects::boxed_native_object(obj) {
        return i32::from(
            crate::object::host_mutation::delete(
                target,
                crate::value::js_nanbox_string(key as i64),
            )
            .unwrap()
            .to_bits()
                == crate::value::TAG_TRUE,
        );
    }

    #[cfg(perry_contract_checks)]
    crate::contracts::hard_ptr(obj, "delete");
    if obj.is_null() || key.is_null() {
        return 1;
    }
    super::builtin_proto::note_write_addr(
        (obj as u64 & crate::value::POINTER_MASK) as usize,
        super::builtin_proto::Mutation::Delete(super::builtin_proto::Key::Str(key)),
        "delete",
    );
    if !key.is_null() {
        unsafe {
            let bytes = std::slice::from_raw_parts(
                crate::string::string_data(key),
                (*key).byte_len as usize,
            );
            let owner = (obj as u64 & crate::value::POINTER_MASK) as usize;
            crate::typedarray_named::note_named_mutation(owner, bytes);
        }
    }
    // A plain object's index key is an element of its store: deleting it
    // leaves a hole (its layout names no index key).
    if let Some(view) = unsafe { crate::array::subclass_elements::own_elements(obj as usize) }
        .filter(|view| view.plain)
    {
        if let Some(elements_key @ crate::array::subclass_elements::ElementsKey::Index(_)) =
            unsafe { crate::array::subclass_elements::key_of_header(key) }
        {
            return unsafe { crate::array::subclass_elements::delete_key(view, elements_key) };
        }
    }
    if let Some(result) = crate::web_storage::storage_delete_field(obj, key) {
        return result;
    }
    if let Some(result) = crate::process::process_env_delete_field(obj, key) {
        return result;
    }
    // A delete can rewrite key→slot mappings in place (same keys_array
    // address), so cached (keys_array, key)→index plans must be flushed
    // (`object::prop_plan` read-plan cache).
    super::prop_plan::prop_plan_epoch_bump_for_owner(obj as usize);
    // A Proxy is a small registered id in the proxy id band, not a heap
    // ObjectHeader. Dereferencing it below (GC header / keys_array reads) would
    // segfault. Route `delete proxy.k` / `delete proxy[k]` through the proxy
    // `deleteProperty` trap. (#2846-family Proxy crash cluster.)
    {
        let addr = obj as u64;
        if crate::value::addr_class::is_proxy_cell(addr as usize) {
            let boxed = f64::from_bits(crate::value::POINTER_TAG | (addr & 0x0000_FFFF_FFFF_FFFF));
            if crate::proxy_hooks::proxy_is_proxy(boxed) != 0 {
                let key_f64 = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
                let r = crate::proxy_hooks::proxy_delete(boxed, key_f64);
                return if crate::value::js_is_truthy(r) != 0 {
                    1
                } else {
                    0
                };
            }
        }
    }
    // The hand-typed 0x10000 floor here was an order of magnitude below the real
    // boundary (HANDLE_BAND_MAX = 0x200000), so the fetch (0x40000..0xE0000) and
    // zlib (0xE0000..0xF0000) handle bands fell through to the heap path below
    // and got dereferenced -> SIGSEGV on Linux. Use the centralized predicate.
    if crate::value::addr_class::is_handle_band(obj as usize) {
        unsafe {
            if let Some(name) = super::has_own_helpers::str_from_string_header(key) {
                let class_id = obj as usize as u32;
                // A class's `prototype` is non-configurable (ClassDefinitionEvaluation).
                if super::class_registry::class_name_for_id(class_id).is_some()
                    && (name == "prototype" || class_delete_own_key(class_id, name) == 0)
                {
                    return 0;
                }
                // #6363: a native HANDLE's own properties are its user expandos.
                // `delete` used to unconditionally report success while LEAVING
                // the property in place — `delete headers.foo` returned true and
                // `headers.foo` still read back its old value. Actually remove
                // it, and reject (false) a non-configurable one, matching
                // ordinary `[[Delete]]`. An absent key still reports true, which
                // is what `delete request.__nope` must do (Node: true).
                return i32::from(super::handle_expando::handle_expando_delete(
                    obj as usize as i64,
                    name,
                ));
            }
        }
        return 1;
    }
    unsafe {
        if let Some(addr) =
            crate::typedarray_props::typed_array_addr_from_value(f64::from_bits(obj as u64))
        {
            return crate::typedarray_props::typed_array_delete_own_property(
                addr as *mut crate::typedarray_hook_slots::TypedArrayHeader,
                key,
            );
        }
        // ArrayBuffer / SharedArrayBuffer / DataView are registered
        // BufferHeaders with ordinary named expandos.  They must not fall
        // through to the ObjectHeader keys-array walk.
        if crate::buffer::is_registered_buffer(obj as usize) {
            if let Some(name) = super::has_own_helpers::str_from_string_header(key) {
                if let Some(attrs) = get_property_attrs(obj as usize, name) {
                    if !attrs.configurable() {
                        return 0;
                    }
                }
                crate::buffer::buffer_delete_own_prop(obj as usize, name);
                super::clear_accessor_descriptor(obj as usize, name);
                super::clear_property_attrs(obj as usize, name);
            }
            return 1;
        }
        if let Some(result) = super::arguments_object_before_delete(obj, key) {
            return result;
        }
        // Date / RegExp / Error exotic instances: expando props live in side
        // tables; the keys_array scan below would bit-cast the cell. Builtin
        // own slots (`lastIndex`) are non-configurable → delete fails.
        if let Some(kind) = super::exotic_expando::exotic_expando_kind(obj as usize) {
            use super::exotic_expando::ExoticKind;
            if let Some(name) = super::has_own_helpers::str_from_string_header(key) {
                if let Some(attrs) = get_property_attrs(obj as usize, name) {
                    if !attrs.configurable() {
                        return 0;
                    }
                }

                super::exotic_expando::value_remove(kind, obj as usize, name);
                if kind == ExoticKind::Error {
                    crate::error::js_error_delete_builtin_own_property(
                        obj as *mut crate::error::ErrorHeader,
                        name,
                    );
                }
                super::clear_accessor_descriptor(obj as usize, name);
                super::clear_property_attrs(obj as usize, name);
            }
            return 1;
        }
        if (obj as usize) >= crate::gc::GC_HEADER_SIZE + 0x1000 {
            let gc_header =
                (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            if (*gc_header).obj_type == crate::gc::GC_TYPE_LAZY_ARRAY {
                // A delete on a lazy JSON array is an own-property write, so it
                // takes the array funnel, which materializes the value in place
                // (the same object, now an Array) and the Array arm below runs.
                // Before, the lazy header fell through to the ordinary-object
                // path and panicked reading a shape it does not have. The
                // materialization allocates, so the key is rooted across it.
                let scope = crate::gc::RuntimeHandleScope::new();
                let key_h = scope.root_string_ptr(key);
                let arr = crate::array::clean_arr_ptr_mut(obj as *mut crate::array::ArrayHeader);
                let key = key_h.with_const_ptr::<crate::StringHeader, _>(|key_h_ptr| key_h_ptr);
                if arr.is_null()
                    || crate::json_tape::is_lazy_array(
                        arr as *const crate::json_tape::LazyArrayHeader,
                    )
                {
                    return 1;
                }
                return js_object_delete_field(arr as *mut ObjectHeader, key);
            }
            if crate::gc_type_is_array!((*gc_header).obj_type) {
                let obj = super::array_object_ops::array_header(obj) as *mut ObjectHeader;
                if let Some(name) = super::has_own_helpers::str_from_string_header(key) {
                    // An Array's `length` is a non-configurable exotic own
                    // property with no descriptor-table entry, so the
                    // `get_property_attrs` check below misses it. `delete
                    // arr.length` must report failure (throws in strict mode).
                    if name == "length" {
                        return 0;
                    }
                    if let Some(attrs) = get_property_attrs(obj as usize, name) {
                        if !attrs.configurable() {
                            return 0;
                        }
                    }
                    if let Some(index) = super::canonical_array_index(name) {
                        return crate::array::js_array_delete(
                            obj as *mut crate::array::ArrayHeader,
                            index,
                        );
                    }
                    // Named (non-index) property: drop the value-store entry AND
                    // any accessor / attribute side-table state. A named
                    // accessor (`Object.defineProperty(arr, "p", {get})`) lives
                    // ONLY in the side tables, so without these clears the
                    // delete was a no-op and `hasOwnProperty("p")` stayed true
                    // (test262 verifyProperty's configurable check deletes then
                    // asserts the key is gone).
                    crate::array::array_named_property_delete(
                        obj as *const crate::array::ArrayHeader,
                        key,
                    );
                    super::clear_accessor_descriptor(obj as usize, name);
                    super::clear_property_attrs(obj as usize, name);
                    return 1;
                }
                crate::array::array_named_property_delete(
                    obj as *const crate::array::ArrayHeader,
                    key,
                );
                return 1;
            }
            // A deferred namespace (#14421): decided once the header read
            // proved an object, never on the raw receiver word.
            if crate::gc_type_is_object!((*gc_header).obj_type)
                && (*obj).class_id == super::deferred_namespace::DEFERRED_NAMESPACE_CLASS_ID
            {
                if let Some((target, key)) = super::deferred_namespace::string_key_target(obj, key)
                {
                    return js_object_delete_field(
                        JSValue::from_bits(target.to_bits()).as_pointer::<ObjectHeader>()
                            as *mut ObjectHeader,
                        key,
                    );
                }
            }
        }
        // #3655: `delete fn.name` / `delete fn.userProp`. Functions/closures
        // aren't `ObjectHeader`s — reading `keys_array` off one is out of
        // bounds. The built-in `name`/`length` slots are `configurable:true`,
        // so a delete records the key in the closure deleted-key side table
        // (consulted by hasOwnProperty/getOwnProperty*/value reads);
        // user-attached props are dropped from the dynamic-prop table outright.
        if crate::closure::is_closure_ptr(obj as usize) {
            if let Some(name) = super::has_own_helpers::str_from_string_header(key) {
                // A function's own `prototype` (a constructor's, a class's, a
                // generator's) is non-configurable from birth, materialized
                // or not (ECMA-262 MakeConstructor, ClassDefinitionEvaluation):
                // the delete fails. A function without one (arrow, method,
                // async, bound, builtin) has nothing to delete. The intrinsic's
                // presence: a bag-less function's family record, else the
                // function's kind (a user `prototype` on an arrow is configurable).
                // (test262 Proxy/deleteProperty/*-target-is-proxy exercise
                // `delete funcProxy.prototype` in strict mode.)
                if name == "prototype"
                    && super::has_own_helpers::family_key_present(obj as usize, name)
                        .unwrap_or_else(|| {
                            super::class_registry::function_would_have_own_prototype(
                                crate::value::js_nanbox_pointer(obj as i64),
                            )
                        })
                {
                    return 0;
                }
                // A class constructor: [[Delete]] on its own property.
                if let Some(class_id) = crate::object::class_value::class_closure_id(obj as usize) {
                    return class_delete_own_key(class_id, name);
                }
                // A non-configurable slot — e.g. a constructor's `prototype`,
                // which #3655 registers as `{configurable:false}` — can't be
                // deleted: leave it intact and report failure (strict mode
                // throws on the `false` return; sloppy mode no-ops).
                if let Some(attrs) = get_property_attrs(obj as usize, name) {
                    if !attrs.configurable() {
                        return 0;
                    }
                }
                crate::closure::closure_delete_own_dynamic_prop(obj as usize, name);
                crate::closure::closure_mark_key_deleted(obj as usize, name);
            }
            return 1;
        }
        if super::string_wrapper::has_index_key(obj as usize, key) {
            return 0;
        }
        // Once #9064's stable marker is installed, this receiver has already
        // been proved to be an ordinary non-prototype object with no
        // descriptors. Avoid decoding the same dynamic key and scanning the
        // class-prototype registries on every subsequent delete. Installing a
        // descriptor sets OBJ_FLAG_HAS_DESCRIPTORS, which re-opens the full
        // semantic checks below before the property can be deleted.
        let stable_plain_data = crate::value::addr_class::try_read_gc_header(obj as usize)
            .is_some_and(|header| {
                crate::gc_type_is_object!(header.obj_type)
                    && header._reserved
                        & (crate::gc::OBJ_FLAG_STABLE_TOMBSTONES
                            | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS)
                        == crate::gc::OBJ_FLAG_STABLE_TOMBSTONES
            });

        // An accessor-ONLY property (defineProperty get/set with no data
        // slot) has no keys_array entry — the scan below would "succeed
        // vacuously" while leaving the descriptor in the side table, so
        // `delete obj[1]` left a ghost accessor behind (test262
        // map/15.4.4.19-8-b-8: a getter deletes a sibling accessor
        // mid-iteration and HasProperty must turn false).
        if !stable_plain_data {
            if let Some(name) = super::has_own_helpers::str_from_string_header(key) {
                if get_accessor_descriptor(obj as usize, name).is_some() {
                    if let Some(attrs) = get_property_attrs(obj as usize, name) {
                        if !attrs.configurable() {
                            return 0;
                        }
                    }
                    super::clear_accessor_descriptor(obj as usize, name);
                    super::clear_property_attrs(obj as usize, name);
                    // defineProperty may ALSO have planted a keys_array
                    // placeholder entry for the key — fall through to the scan
                    // below so hasOwnProperty / Object.keys stop seeing it.
                }
            }
        }
        // A class-declaration prototype object: instance accessors (`get x()`)
        // live ONLY in the class vtable, so the scan below would "succeed
        // vacuously" while the accessor stayed visible to hasOwnProperty /
        // getOwnPropertyDescriptor. Record the key as deleted so those
        // reflective paths agree it is gone (test262 verifyProperty's
        // `configurable` check: `delete obj[name]` then assert the key absent —
        // class/definition/{getters,setters}-prop-desc).
        //
        // Instance METHODS are different: `install_class_decl_prototype_method_fields`
        // plants each one as a REAL keys_array data field on the prototype
        // object (writable:true, enumerable:false, configurable:true). Marking
        // the vtable key deleted is necessary but NOT sufficient — we must also
        // fall through to the keys scan to drop that real field, or
        // hasOwnProperty keeps finding the method via `own_key_present` and
        // verifyProperty fails "m descriptor should be configurable" (#5441,
        // ~760 generated language/{statements,expressions}/class tests).
        if !stable_plain_data {
            if let Some(cid) =
                super::class_registry::class_id_for_decl_prototype_object(obj as usize)
            {
                if let Some(name) = super::has_own_helpers::str_from_string_header(key) {
                    // #10480: a ClassBody accessor redefined non-configurable
                    // (S2: its attributes live with its physical key).
                    if super::key_attrs::object_key_entry(obj, name.as_bytes())
                        & super::key_attrs::ENTRY_NON_CONFIGURABLE
                        != 0
                    {
                        return 0;
                    }
                    // An evaluation owns physical keys on this object. It
                    // must not query or materialize the canonical holder of
                    // its template merely to delete one of those keys.
                    if super::field_get_set::class_evaluation_prototype_class_id(obj as usize)
                        .is_none()
                        && (name == "constructor"
                            || super::key_attrs::object_key_entry(obj, name.as_bytes())
                                & super::key_attrs::ENTRY_ACCESSOR
                                != 0
                            || super::native_module::class_has_own_method(cid, name))
                    {
                        // The member's storage is this object's key (removed
                        // by the scan below) plus, for a runtime prototype
                        // assignment, its dispatch entry: remove both. One
                        // evaluation's prototype (`ClassExprFresh`) owns its
                        // members alone: the template's records belong to
                        // every evaluation, so they stay.
                        // The shared class may itself be the first
                        // evaluation (#11759 c′). Its live key is deleted,
                        // but later evaluations still start from ClassBody.
                        if !super::class_value::class_value_is_first_evaluation(cid) {
                            super::class_registry::invalidate_class_string_member_order(
                                cid, name, false,
                            );
                        }
                        crate::typed_feedback::invalidate_method_change(cid);
                        // Methods and (S2) accessors are physical keys: fall
                        // through so the scan below removes the key.
                    }
                }
            }
        }
        let bytes = crate::string::OwnedStringBytes::copy_of_key(key);
        super::overflow::delete(obj, bytes.as_bytes()) as i32
    }
}

/// True when `value` is a heap object the delete path may dereference (object,
/// array, function, string, class-ref, proxy, …) — i.e. a NaN-boxed pointer.
/// Primitive numbers/booleans are NOT pointers; unboxing their bits as an
/// `ObjectHeader*` yields a garbage address that crashes when the GC/kind header
/// at `[ptr-8]` is read.
#[inline]
/// An object receiver: a heap object (`POINTER_TAG`) or a native registry
/// id (`HANDLE_TAG`, whose own properties are its expandos). A Symbol is a
/// `POINTER_TAG` cell but a primitive: its header is no `ObjectHeader`.
fn delete_receiver_is_pointer(obj_value: f64) -> bool {
    let value = crate::value::JSValue::from_bits(obj_value.to_bits());
    value.is_reference() && unsafe { crate::symbol::js_is_symbol(obj_value) } == 0
}

/// `[[Delete]]` of `key` on ToObject(`obj_value`), a primitive receiver
/// (ECMA-262 13.5.1.2: the base is converted, its wrapper discarded). A
/// String wrapper owns `length` and one index key per UTF-16 code unit, all
/// non-configurable: `0` (`false`, a TypeError in strict code through
/// `js_delete_result`). A Symbol, Number, Boolean or BigInt wrapper owns no
/// property: `1`.
fn primitive_receiver_delete(obj_value: f64, key: f64) -> i32 {
    use crate::value::JSValue;
    if !JSValue::from_bits(obj_value.to_bits()).is_any_string() {
        return 1;
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let len = match crate::string::str_bytes_from_jsvalue(obj_value, &mut scratch) {
        Some((ptr, blen)) if !ptr.is_null() => crate::string::compute_utf16_len(ptr, blen),
        _ => 0,
    };
    let k = JSValue::from_bits(key.to_bits());
    if k.is_any_string() {
        let mut key_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let Some(bytes) = (unsafe { crate::string::js_string_key_bytes(k, &mut key_buf) }) else {
            return 1;
        };
        let own = bytes == b"length"
            || super::field_get_set::canonical_array_index_bytes(bytes).is_some_and(|i| i < len);
        return i32::from(!own);
    }
    if k.is_number() {
        // ToPropertyKey: an integral Number in range names an index (`-0` is "0").
        let n = k.to_number();
        return i32::from(!(n >= 0.0 && n.fract() == 0.0 && n < f64::from(len)));
    }
    1
}

/// `[[Delete]]` of class `class_id`'s own string key `name` (the class
/// constructor's own property): `0` when it is non-configurable.
fn class_delete_own_key(class_id: u32, name: &str) -> i32 {
    if crate::object::class_value::class_static_own_accessor(class_id, name)
        .is_some_and(|(_, _, configurable)| !configurable)
    {
        return 0;
    }
    super::class_registry::class_delete_own_dynamic_prop(class_id, name);
    crate::object::class_value::note_static_key_deleted(class_id, name);
    if !super::class_value::class_value_is_first_evaluation(class_id) {
        super::class_registry::invalidate_class_string_member_order(class_id, name, true);
    }
    1
}

/// `delete prim.field` (static key): once RequireObjectCoercible has rejected
/// null/undefined, a primitive receiver (number/boolean/…) has no deletable own
/// property, so `delete` is a no-op that evaluates to `true` (spec ToObject of a
/// primitive produces a throwaway wrapper). Takes the RAW NaN-boxed receiver so
/// the pointer/primitive tag survives; the previous codegen unboxed primitives
/// to a garbage `ObjectHeader*` → EXC_BAD_ACCESS in `js_object_delete_field`.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_delete_field_value(
    obj_value: f64,
    key: *const crate::StringHeader,
) -> i32 {
    #[cfg(perry_contract_checks)]
    crate::contracts::hard_value(obj_value, "delete");
    // A class reference (`delete C.m` for a `static m()`) is INT32-tagged, so
    // `is_pointer` is false and the guard below would no-op it. But a static
    // member delete must still unregister the method/field. `js_object_delete_field`
    // already treats a sub-0x10000 "pointer" as a class id, so forward the id
    // there. (#5579: #5490 rerouted `delete` through this value-form wrapper,
    // whose primitive guard silently dropped class-ref receivers → static
    // `delete C.m` became a vacuous no-op and verifyProperty's configurable
    // check failed "m descriptor should be configurable".)
    if let Some(class_id) = super::native_module::class_ref_id(obj_value) {
        return js_object_delete_field(class_id as usize as *mut ObjectHeader, key);
    }
    if !delete_receiver_is_pointer(obj_value) {
        if key.is_null() {
            return 1;
        }
        let key_value = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
        return primitive_receiver_delete(obj_value, key_value);
    }
    let obj = crate::value::js_nanbox_get_pointer(obj_value) as *mut ObjectHeader;
    if !key.is_null() {
        // The key the receiver added last: the rollback edge (an admitted
        // receiver is no namespace and has no meta record, so neither arm
        // below has anything to say about it).
        let key_value = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
        if let Some(result) =
            unsafe { super::delete_last_key::try_delete_last_added_dynamic(obj, key_value) }
        {
            return result;
        }
        // A native namespace's members live in its module tables and the
        // override table, not in its keys.
        if let Some(result) = unsafe { super::nm_delete_member(obj_value, key_value) } {
            return result;
        }
    }
    js_object_delete_field(obj, key)
}

/// `delete o.k` / `delete o["k"]`: a key the program text names. An admitted
/// plain receiver takes the shape step (`shapes_delete_step`); everything
/// else is [`js_object_delete_field_value`].
#[unsafe(no_mangle)]
pub extern "C" fn js_object_delete_named_value(
    obj_value: f64,
    key: *const crate::StringHeader,
) -> i32 {
    if !key.is_null() && crate::value::JSValue::from_bits(obj_value.to_bits()).is_pointer() {
        let obj = crate::value::js_nanbox_get_pointer(obj_value) as *mut ObjectHeader;
        use super::shapes::shapes_last_key_rollback::{try_delete_named_step, NamedDelete};
        match unsafe { try_delete_named_step(obj, key) } {
            NamedDelete::Done(result) => return result,
            NamedDelete::Declined => {}
            NamedDelete::Moved(obj, key) => {
                return js_object_delete_field_value(
                    crate::value::js_nanbox_pointer(obj as i64),
                    key,
                );
            }
        }
    }
    js_object_delete_field_value(obj_value, key)
}

/// `delete prim[key]` (dynamic key) — same primitive-receiver no-op guard as
/// `js_object_delete_field_value`, delegating real objects to the dynamic path.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_delete_dynamic_value(obj_value: f64, key: f64) -> i32 {
    // A native namespace's members live in its module tables and the
    // override table, not in its keys.
    if let Some(result) = unsafe { super::nm_delete_member(obj_value, key) } {
        return result;
    }
    delete_dynamic_value(obj_value, key)
}

/// `js_object_delete_dynamic_value` for the runtime's own deletes, which never
/// name a namespace member (the program-level entry adds that arm).
#[inline(never)]
pub(crate) fn delete_dynamic_value(obj_value: f64, key: f64) -> i32 {
    #[cfg(feature = "native-host-objects")]
    if let Some(value) = crate::object::host_mutation::delete(obj_value, key) {
        return i32::from(value.to_bits() == crate::value::TAG_TRUE);
    }

    #[cfg(perry_contract_checks)]
    crate::contracts::hard_value(obj_value, "delete");
    // Class-ref receiver (`delete C["m"]`): see `js_object_delete_field_value`.
    if let Some(class_id) = super::native_module::class_ref_id(obj_value) {
        // A symbol key is an own symbol property of the class function object.
        if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
            return unsafe {
                crate::symbol::js_object_delete_symbol_property(
                    super::class_value::class_value(class_id),
                    key,
                )
            };
        }
        return js_object_delete_dynamic(class_id as usize as *mut ObjectHeader, key);
    }
    if !delete_receiver_is_pointer(obj_value) {
        return primitive_receiver_delete(obj_value, key);
    }
    let obj = crate::value::js_nanbox_get_pointer(obj_value) as *mut ObjectHeader;
    js_object_delete_dynamic(obj, key)
}

/// Delete an SSO-named own data property from an already-private stable
/// tombstone receiver without materialising the key or repeating the exotic
/// object ladder in `js_object_delete_field`.
///
/// This is deliberately an admission-only helper. Any receiver that can carry
/// descriptors, prototype-method side effects, typed layout, URL semantics,
/// or a shared keys edge declines to the ordinary path. The amortized squeeze
/// also declines so its load-bearing publication/compaction ordering remains
/// centralized in `js_object_delete_field`.
pub(crate) unsafe fn try_delete_stable_sso(obj: *mut ObjectHeader, key: JSValue) -> Option<i32> {
    if obj.is_null() || !key.is_short_string() {
        return None;
    }
    let gc = crate::value::addr_class::try_read_gc_header(obj as usize)?;
    const BLOCKING_FLAGS: u16 = crate::gc::OBJ_FLAG_FROZEN
        | crate::gc::OBJ_FLAG_SEALED
        | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS
        | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO;
    // The flag is admitted by the complete delete path only for class-less or
    // registered anonymous-shape ordinary objects, so class declaration
    // prototypes cannot enter this lane.
    if crate::gc_type_is_not_object!(gc.obj_type)
        || gc.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || gc._reserved & crate::gc::OBJ_FLAG_STABLE_TOMBSTONES == 0
        || gc._reserved & BLOCKING_FLAGS != 0
        || !super::object_is_regular(obj)
        || crate::array::object_prototype_addr_matches(obj as usize)
        || ((*obj).class_id == 0 && crate::object::url_layout::is_url_object_shape(obj))
    {
        return None;
    }

    let shape = super::shapes::object_shape_descriptor(obj)?;
    if !shape.object_kind.is_ordinary_layout() {
        return None;
    }
    // FAM-SLOT: this lane tombstones by key position and squeezes the list;
    // an object that keeps fixed slots takes the hole through its overflow.
    if super::layout_desc::object_keeps_fixed_slots(obj) {
        return None;
    }
    let keys = shape.keys as usize as *mut crate::ArrayHeader;
    // Tombstones hole slots by key position; keys with their own storage
    // slots take the ordered overflow table.
    if keys.is_null()
        || shape.logical_key_count == 0
        || shape.logical_key_count > 16
        || super::key_attrs::keys_have_slots(keys, shape.logical_key_count)
    {
        return None;
    }
    super::key_attrs::debug_assert_positional(keys, shape.logical_key_count);
    let keys_gc = crate::value::addr_class::try_read_gc_header(keys as usize)?;
    if crate::gc_type_is_not_array!(keys_gc.obj_type)
        || keys_gc.gc_flags & (crate::gc::GC_FLAG_FORWARDED | crate::gc::GC_FLAG_SHAPE_SHARED) != 0
    {
        return None;
    }

    let mut key_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let key_bytes = crate::string::js_string_key_bytes(key, &mut key_buf)?;
    let elements = crate::array::array_elements_ptr(keys as *const crate::ArrayHeader) as *mut f64;
    // The one-live-key cycle appends its sole live key at the tail. Validate
    // that constructive position directly; broader small receivers retain
    // the byte-lookup fallback.
    let tail = shape.logical_key_count - 1;
    let slot = if shape.hole_count + 1 == shape.logical_key_count
        && (*elements.add(tail as usize)).to_bits() == key.bits()
    {
        tail
    } else if let Some(slot) = super::keys_find_property_slot_by_bytes(
        shape.keys_view(),
        shape.logical_key_count,
        key_bytes,
    ) {
        slot
    } else {
        return Some(1);
    };
    let next_holes = shape.hole_count + 1;
    if shape.logical_key_count >= 16 && next_holes * 2 > shape.logical_key_count {
        // The one-live-key lane reaches the threshold with every earlier slot
        // already tombstoned and the sole live SSO key at the tail. Squeeze
        // that state to logical length zero, but rekey the detached boxed
        // descriptor instead of allocating/indexing a replacement record.
        // The new token still retires every generated cache entry, which is
        // mandatory because slot zero will name a different key next epoch.
        if next_holes == shape.logical_key_count && slot == tail {
            let alloc_limit = crate::object::object_inline_capacity(obj);
            let fields =
                (obj as *mut u8).add(std::mem::size_of::<ObjectHeader>()) as *mut crate::JSValue;
            let old_value = if slot < alloc_limit {
                (*fields.add(slot as usize)).bits()
            } else {
                overflow_get(obj as usize, slot as usize)?
            };

            super::prop_plan::prop_plan_epoch_bump();
            crate::gc::runtime_store_external_jsvalue_slot(
                keys as usize,
                elements.add(slot as usize) as usize,
                crate::value::TAG_HOLE,
            );
            if slot < alloc_limit {
                crate::gc::runtime_store_object_jsvalue_slot(
                    obj as usize,
                    fields.add(slot as usize) as usize,
                    slot as usize,
                    crate::value::TAG_HOLE,
                );
            } else {
                overflow_set(obj as usize, slot as usize, crate::value::TAG_HOLE);
            }
            (*keys).length = 0;
            crate::array::ek_lower_prefix(keys, 0);
            super::rebuild_array_layout_from_slots(keys);
            if super::shapes::rekey_stable_tombstone_shape_after_squeeze(
                obj,
                shape,
                0,
                shape.live_inline_slot_count,
                0,
            )
            .is_some()
            {
                return Some(1);
            }

            // A failed admission has not changed the descriptor. Restore the
            // receiver byte-for-byte and let the complete squeeze own it.
            (*keys).length = shape.logical_key_count;
            crate::gc::runtime_store_external_jsvalue_slot(
                keys as usize,
                elements.add(slot as usize) as usize,
                key.bits(),
            );
            super::rebuild_array_layout_from_slots(keys);
            if slot < alloc_limit {
                crate::gc::runtime_store_object_jsvalue_slot(
                    obj as usize,
                    fields.add(slot as usize) as usize,
                    slot as usize,
                    old_value,
                );
            } else {
                overflow_set(obj as usize, slot as usize, old_value);
            }
        }
        return None;
    }

    super::prop_plan::prop_plan_epoch_bump();
    // A delete MOVES the shape word, exactly as in `js_object_delete_field`:
    // keeping the id here would leave this lane — the SSO dynamic-key delete
    // — as the one hole in that guarantee, and a `(shape, key)` entry primed
    // for the deleted key would still match the receiver afterwards.
    //
    // The publish mints/rekeys a DESCRIPTOR, which is a Rust-side table
    // update, not a heap allocation: it cannot collect, so `obj` and `keys`
    // remain valid across the structural update below, which is what the
    // id-preserving helpers were relied on for.
    let published = super::shapes::publish_object_shape_delete_transition(
        obj,
        crate::object::key_bytes_hash(key_bytes.as_ptr(), key_bytes.len()),
        slot,
        next_holes,
    );
    (published != 0).then_some(published)?;
    crate::gc::runtime_store_external_jsvalue_slot(
        keys as usize,
        elements.add(slot as usize) as usize,
        crate::value::TAG_HOLE,
    );
    let live_slots = crate::object::object_inline_capacity(obj);
    if slot < live_slots {
        let fields =
            (obj as *mut u8).add(std::mem::size_of::<ObjectHeader>()) as *mut crate::JSValue;
        crate::gc::runtime_store_object_jsvalue_slot(
            obj as usize,
            fields.add(slot as usize) as usize,
            slot as usize,
            crate::value::TAG_HOLE,
        );
    } else {
        overflow_set(obj as usize, slot as usize, crate::value::TAG_HOLE);
    }
    Some(1)
}

/// Delete a field from an object using a dynamic key (could be string or number index)
/// Returns 1 if successful, 0 otherwise
#[unsafe(no_mangle)]
pub extern "C" fn js_object_delete_dynamic(obj: *mut ObjectHeader, key: f64) -> i32 {
    super::builtin_proto::note_write_addr(
        (obj as u64 & crate::value::POINTER_MASK) as usize,
        super::builtin_proto::Mutation::Delete(super::builtin_proto::Key::Value(key)),
        "delete",
    );
    #[cfg(perry_contract_checks)]
    crate::contracts::hard_ptr(obj, "delete");
    if let Some(result) = unsafe { super::delete_last_key::try_delete_last_added_dynamic(obj, key) }
    {
        return result;
    }
    if let Some(view) = unsafe { crate::array::subclass_elements::own_elements(obj as usize) } {
        if let Some(elements_key) = crate::array::subclass_elements::key_of_value(key)
            .filter(|k| view.admits(*k) && !unsafe { view.keyed(*k) })
        {
            return unsafe { crate::array::subclass_elements::delete_key(view, elements_key) };
        }
    }
    // Proxy receiver (small registered id) — route through the proxy
    // `deleteProperty` trap before any key coercion that would deref the fake
    // pointer. Handles symbol keys too (the string path also funnels into
    // `js_object_delete_field`, which has its own guard).
    {
        let addr = obj as u64;
        if crate::value::addr_class::is_proxy_cell(addr as usize) {
            let boxed = f64::from_bits(crate::value::POINTER_TAG | (addr & 0x0000_FFFF_FFFF_FFFF));
            if crate::proxy_hooks::proxy_is_proxy(boxed) != 0 {
                let r = crate::proxy_hooks::proxy_delete(boxed, key);
                return if crate::value::js_is_truthy(r) != 0 {
                    1
                } else {
                    0
                };
            }
        }
    }
    let key_val = JSValue::from_bits(key.to_bits());
    if key_val.is_short_string() {
        if let Some(result) = unsafe { try_delete_stable_sso(obj, key_val) } {
            return result;
        }
    }

    // An ordinary bag with an overflow table: the key's atom names the
    // entry, as for a keyed read (`layout_probe::probe_delete_keyed`).
    if key_val.is_any_string() {
        if let Some(deleted) =
            unsafe { super::shapes::layout_probe::probe_delete_keyed(obj, key.to_bits()) }
        {
            return i32::from(deleted);
        }
    }

    // If the key is a string, use js_object_delete_field. #1781: accept
    // inline SSO short keys — `delete obj["abc"]` for a <=5-char key arrives
    // as a SHORT_STRING_TAG value that is_string() rejects, so the delete
    // silently no-op'd (fell through to "succeeds vacuously"). Materialize
    // the key to a heap header so js_object_delete_field can match it.
    if key_val.is_any_string() {
        let key_str =
            crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
        return js_object_delete_field(obj, key_str);
    }

    // #6935: the string-key case returned above, so `key` here is a number, a
    // BigInt, a boolean, `null`/`undefined` — or an OBJECT, whose
    // `Symbol.toPrimitive` / `toString` / `valueOf` runs user JS. Either way
    // `js_to_property_key` allocates and can trigger a GC that **evacuates**
    // the receiver, and `obj` is a bare Rust local across it. Root it and read
    // it back through the handle for both the symbol and string delete arms.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let property_key = unsafe { js_to_property_key(key) };
    let obj = obj_handle.with_mut_ptr::<ObjectHeader, _>(|obj_handle_ptr| obj_handle_ptr);
    if unsafe { crate::symbol::js_is_symbol(property_key) } != 0 {
        // Symbol-keyed delete (`delete obj[Symbol.iterator]`): route to the symbol
        // property table delete, which honors the configurable attribute.
        let obj_f64 = crate::value::js_nanbox_pointer(obj as i64);
        return unsafe { crate::symbol::js_object_delete_symbol_property(obj_f64, property_key) };
    }
    let property_key_handle = scope.root_nanbox_f64(property_key);
    let key_str = crate::value::js_jsvalue_to_string(property_key_handle.get_nanbox_f64());
    if !key_str.is_null() {
        return obj_handle.with_mut_ptr::<ObjectHeader, _>(|obj_handle_ptr| {
            js_object_delete_field(obj_handle_ptr, key_str as *const crate::StringHeader)
        });
    }

    // For other types, delete succeeds vacuously
    1
}

unsafe fn copy_rest_symbol_properties(
    src_handle: &crate::gc::RuntimeHandle<'_>,
    exclude_handle: &crate::gc::RuntimeHandle<'_>,
    rest_handle: &crate::gc::RuntimeHandle<'_>,
) {
    // `src_boxed` re-derives the NaN-boxed receiver from the ROOT every time
    // it is called. A single boxed copy taken up front would be a raw address
    // held across `js_object_get_own_property_symbols` and every getter below
    // (#7341); the closure keeps the read ordered after the last collection
    // point instead.
    let src_boxed = || {
        src_handle.with_const_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64))
    };
    // Snapshot [[OwnPropertyKeys]] before running any getters. The returned
    // array is a GC object, so keep it rooted while each property read may run
    // arbitrary user code and collect.
    let symbols = crate::symbol::js_object_get_own_property_symbols(src_boxed())
        as *mut crate::array::ArrayHeader;
    let scope = crate::gc::RuntimeHandleScope::new();
    let symbols_handle = scope.root_raw_mut_ptr(symbols);
    let symbol_count = symbols_handle
        .with_const_ptr::<crate::array::ArrayHeader, _>(|p| crate::array::js_array_length(p));
    let exclude_count = exclude_handle.with_const_ptr::<crate::array::ArrayHeader, _>(|p| {
        if p.is_null() {
            0
        } else {
            crate::array::js_array_length(p)
        }
    });

    for i in 0..symbol_count {
        let symbol = symbols_handle
            .with_const_ptr::<crate::array::ArrayHeader, _>(|p| crate::array::js_array_get(p, i));
        let symbol_bits = symbol.bits();
        // `js_array_get` cannot collect, so one scoped read of the exclude
        // array covers the whole scan.
        let excluded = exclude_handle.with_const_ptr::<crate::array::ArrayHeader, _>(|ex| {
            (0..exclude_count).any(|j| crate::array::js_array_get(ex, j).bits() == symbol_bits)
        });
        if excluded {
            continue;
        }

        let iter_scope = crate::gc::RuntimeHandleScope::new();
        let symbol_handle = iter_scope.root_nanbox_u64(symbol_bits);
        let symbol_value = symbol_handle.get_nanbox_f64();
        let symbol_key = (symbol_value.to_bits() & crate::value::POINTER_MASK) as usize;

        // CopyDataProperties rechecks the descriptor after collecting keys:
        // an earlier getter may have deleted this key, and non-enumerable
        // symbols must not appear in the rest object.
        let Some(slot) = crate::symbol::own_symbol_slot(src_boxed(), symbol_value) else {
            continue;
        };
        let enumerable = src_handle.with_const_ptr::<ObjectHeader, _>(|p| {
            crate::symbol::symbol_property_is_enumerable(p as usize, symbol_key)
        });
        if !enumerable {
            continue;
        }

        // `slot.read` may invoke an accessor and therefore collect, so the
        // rest receiver is re-read from its root afterwards.
        let value_handle = iter_scope.root_nanbox_f64(slot.read(src_boxed()));
        // CreateDataProperty semantics: install a fresh enumerable data
        // property without invoking an inherited setter on Object.prototype.
        rest_handle.with_mut_ptr::<ObjectHeader, _>(|rest| {
            crate::symbol::define_symbol_data_property(
                crate::value::js_nanbox_pointer(rest as i64),
                symbol_handle.get_nanbox_f64(),
                value_handle.get_nanbox_f64(),
            )
        });
    }
}

/// The rest object of an exotic-expando source: its own enumerable expandos
/// outside `exclude_keys`, read with [[Get]] (an accessor expando runs its
/// getter, so the source and the rest object are re-read from their roots).
unsafe fn exotic_rest(
    kind: super::exotic_expando::ExoticKind,
    src_raw: usize,
    exclude_keys: *const ArrayHeader,
) -> *mut ObjectHeader {
    use super::exotic_expando::{exotic_get_own_property, exotic_own_keys};
    let scope = crate::gc::RuntimeHandleScope::new();
    let source_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(src_raw as i64));
    let exclude_h = scope.root_raw_const_ptr(exclude_keys);
    let rest_h = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    for name in exotic_own_keys(kind, src_raw, true) {
        let excluded = !exclude_keys.is_null()
            && exclude_h.with_const_ptr::<ArrayHeader, _>(|ex| {
                (0..crate::array::js_array_length(ex)).any(|j| {
                    crate::string::js_string_key_matches_bytes(
                        crate::array::js_array_get(ex, j),
                        name.as_bytes(),
                    )
                })
            });
        if excluded {
            continue;
        }
        let receiver = source_h.get_nanbox_f64();
        let src_now = (receiver.to_bits() & crate::value::POINTER_MASK) as usize;
        let Some(value) = exotic_get_own_property(src_now, kind, &name, receiver) else {
            continue;
        };
        let value_h = scope.root_nanbox_f64(value);
        let key_ptr = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        rest_h.with_mut_ptr::<ObjectHeader, _>(|rest| {
            super::assign::object_assign_set_string_key(
                true,
                rest,
                false,
                key_ptr,
                value_h.get_nanbox_f64(),
            )
        });
    }
    rest_h.with_mut_ptr::<ObjectHeader, _>(|rest_h_ptr| rest_h_ptr)
}

/// Create a rest object from destructuring: copies all own enumerable
/// properties from `src` except the explicitly destructured keys.
/// `exclude_keys` contains NaN-boxed strings and may also contain Symbols.
/// Returns a pointer to a new object with the remaining key-value pairs.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_rest(
    src: *const ObjectHeader,
    exclude_keys: *const ArrayHeader,
) -> *mut ObjectHeader {
    if src.is_null() {
        return js_object_alloc(0, 0);
    }
    // Date, Error, Map, Set, Promise and Temporal keep their own properties in
    // the exotic expando store, not in a key list: the rest copies them from
    // there, the same enumeration `{...x}` and Object.assign use.
    if let Some(kind) = super::exotic_expando::exotic_expando_kind(src as usize) {
        return unsafe { exotic_rest(kind, src as usize, exclude_keys) };
    }
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let src_handle = scope.root_raw_const_ptr(src);
        let exclude_handle = scope.root_raw_const_ptr(exclude_keys);

        if super::string_wrapper::length(src as usize).is_some() {
            let rest = src_handle.with_const_ptr::<ObjectHeader, _>(|src_ptr| {
                exclude_handle.with_const_ptr::<ArrayHeader, _>(|exclude_ptr| {
                    super::string_wrapper::rest(src_ptr, exclude_ptr)
                })
            });
            let rest_handle = scope.root_raw_mut_ptr(rest);
            // The symbol copy runs getters and allocates, so take the rest
            // object's address from its root AFTER that call, never before.
            let (_, rest_ptr) = rest_handle.across_mut::<ObjectHeader, _>(|| {
                copy_rest_symbol_properties(&src_handle, &exclude_handle, &rest_handle)
            });
            return rest_ptr;
        }
        // A native module's namespace holds only its `__module__` marker; its
        // members come from the module's tables, as for `{...ns}`.
        if (*src).class_id == super::native_module::NATIVE_MODULE_CLASS_ID {
            let rest_handle = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
            let excluded = |name: &str| {
                !exclude_keys.is_null()
                    && exclude_handle.with_const_ptr::<ArrayHeader, _>(|ex| {
                        (0..crate::array::js_array_length(ex)).any(|j| {
                            let key = crate::array::js_array_get(ex, j);
                            crate::string::js_string_key_matches_bytes(key, name.as_bytes())
                        })
                    })
            };
            let copied = src_handle.with_const_ptr::<ObjectHeader, _>(|src| {
                super::native_module::copy_native_module_exports(src, excluded, |key, value| {
                    rest_handle.with_mut_ptr::<ObjectHeader, _>(|rest| {
                        super::assign::object_define_string_key(rest, key, value)
                    })
                })
            });
            if copied {
                let (_, rest_ptr) = rest_handle.across_mut::<ObjectHeader, _>(|| {
                    copy_rest_symbol_properties(&src_handle, &exclude_handle, &rest_handle)
                });
                return rest_ptr;
            }
        }
        // `ObjectKeys` is a VIEW holding a raw `*mut ArrayHeader` (object_keys.rs:21),
        // so it must not be LIVE across an allocating call any more than a bare
        // pointer may be. Read it through the rooted receiver, take the array and
        // the shape-owned count out of it immediately, root the array, and never
        // touch the view again -- everything below uses `keys_handle`/`key_count`.
        // `count()` is 0 for a keyless receiver (`ObjectKeys::NONE`), which is the
        // same 0 the pre-`ObjectKeys` code computed with an explicit null test.
        // `process.env` holds no host data until enumerated: fill its own keys
        // from the live environment first (the rooted receiver follows a move).
        if crate::process::is_process_env_ptr(src as usize) {
            src_handle.with_const_ptr::<ObjectHeader, _>(|p| {
                crate::process::refresh_process_env(crate::value::js_nanbox_pointer(p as i64))
            });
        }
        let keys_view =
            src_handle.with_const_ptr::<ObjectHeader, _>(|p| crate::object::object_keys(p));
        let keys = keys_view.arr();
        let keys_handle = scope.root_raw_mut_ptr(keys);
        let key_count = keys_view.count() as usize;
        let exclude_count = if exclude_keys.is_null() {
            0
        } else {
            exclude_handle.with_const_ptr::<crate::array::ArrayHeader, _>(|p| {
                crate::array::js_array_length(p)
            }) as usize
        };

        // Collect present, enumerable keys outside the exclude list.
        // Read both source and excluded names through the SSO-aware key API.
        let mut include_indices: Vec<usize> = Vec::new();
        let mut src_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        for i in 0..key_count {
            let key_val = keys_handle.with_const_ptr::<crate::array::ArrayHeader, _>(|keys| {
                crate::array::js_array_get(keys, i as u32)
            });
            let key_bytes = match crate::string::js_string_key_bytes(key_val, &mut src_buf) {
                Some(b) => b.to_vec(),
                None => continue,
            };

            // CopyDataProperties copies enumerable properties only. A private
            // entry (a class's `#x` field, a runtime layout's internal slot)
            // is non-enumerable as well as never a property, so the entry at
            // the key's position drops both.
            let entry = keys_handle.with_const_ptr::<crate::array::ArrayHeader, _>(|keys| {
                crate::object::key_attrs::keys_entry(keys, i as u32)
            });
            if entry & crate::object::key_attrs::ENTRY_NON_ENUMERABLE != 0 {
                continue;
            }

            // Presence belongs to the key layout, not the value: a present
            // data property may contain undefined. Tombstoned key names were
            // skipped above; optional layout slots use the hole-aware view.
            if !src_handle.with_const_ptr::<ObjectHeader, _>(|obj| {
                super::key_view::KeyView::of(obj).present(i as u32)
            }) {
                continue;
            }

            // Neither the key read nor byte comparison can collect; one read of the
            // exclude array covers the whole scan.
            let excluded = exclude_handle.with_const_ptr::<crate::array::ArrayHeader, _>(|ex| {
                (0..exclude_count).any(|j| {
                    let ex_val = crate::array::js_array_get(ex, j as u32);
                    crate::string::js_string_key_matches_bytes(ex_val, &key_bytes)
                })
            });
            if !excluded {
                include_indices.push(i);
            }
        }

        let rest_count = include_indices.len() as u32;
        let rest_handle = scope.root_raw_mut_ptr(js_object_alloc(0, rest_count));

        let rest_keys_handle =
            scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(rest_count));
        // A fresh list, the rest object's own until it is published, so its
        // header length IS its count -- which is what `owned` asserts.
        rest_handle.with_mut_ptr::<ObjectHeader, _>(|rest| {
            rest_keys_handle.with_mut_ptr::<crate::array::ArrayHeader, _>(|rest_keys| {
                set_object_keys(rest, crate::object::ObjectKeys::owned(rest_keys))
            })
        });

        for (new_idx, &src_idx) in include_indices.iter().enumerate() {
            let key_val = keys_handle.with_const_ptr::<crate::array::ArrayHeader, _>(|keys| {
                crate::array::js_array_get(keys, src_idx as u32)
            });
            rest_keys_handle.with_mut_ptr::<crate::array::ArrayHeader, _>(|rest_keys| {
                crate::array::js_array_set(rest_keys, new_idx as u32, key_val)
            });

            let is_accessor = keys_handle.with_const_ptr::<crate::array::ArrayHeader, _>(|keys| {
                crate::object::key_attrs::key_is_accessor_at(keys, src_idx as u32)
            });
            let field_val = if is_accessor {
                // CopyDataProperties reads every key with [[Get]]: run the
                // getter. It is user code; every pointer is re-read after it.
                let key_ptr =
                    crate::value::js_get_string_pointer_unified(f64::from_bits(key_val.bits()))
                        as *const crate::StringHeader;
                let key_h = scope.root_string_ptr(key_ptr);
                // A self-rooting entry point: it runs the getter.
                let value = src_handle.with_const_ptr(|src: *const ObjectHeader| {
                    key_h.with_const_ptr(|key: *const crate::StringHeader| {
                        crate::object::js_object_get_field_by_name_f64(src, key)
                    })
                });
                crate::JSValue::from_bits(value.to_bits())
            } else {
                src_handle.with_const_ptr::<ObjectHeader, _>(|obj| {
                    crate::object::field_get_set::js_object_get_key_field(obj, src_idx as u32)
                })
            };
            rest_handle.with_mut_ptr::<ObjectHeader, _>(|rest| {
                js_object_set_field(rest, new_idx as u32, field_val)
            });
        }

        // As above: the symbol copy can collect, so the returned address comes
        // from the root after it, not from a pointer read before it.
        let (_, rest_ptr) = rest_handle.across_mut::<ObjectHeader, _>(|| {
            copy_rest_symbol_properties(&src_handle, &exclude_handle, &rest_handle)
        });
        rest_ptr
    }
}

#[cfg(test)]
#[path = "delete_rest/shape_transition_tests_6759.rs"]
mod shape_transition_tests_6759;

#[cfg(test)]
mod sso_tests_1781 {
    use super::*;

    /// #1781: `delete obj["id"]` for a key <= 5 bytes — the dynamic key
    /// arrives as an inline SSO value that `is_string()` (STRING_TAG-only)
    /// rejected, so the delete silently no-op'd (fell through to "succeeds
    /// vacuously") and the property stayed put.
    #[test]
    fn delete_dynamic_removes_property_via_sso_key() {
        {
            let obj = crate::object::js_object_alloc(0, 0);
            let key = crate::string::js_string_from_bytes(b"id".as_ptr(), 2);
            crate::object::js_object_set_field_by_name(obj, key, 42.0);

            let obj_box = crate::value::js_nanbox_pointer(obj as i64);
            let sso = crate::value::JSValue::try_short_string(b"id").unwrap();
            assert!(sso.is_short_string());
            // present before delete
            assert_ne!(
                crate::value::js_is_truthy(crate::object::js_object_has_property(
                    obj_box,
                    f64::from_bits(sso.bits())
                )),
                0
            );

            let ok = js_object_delete_dynamic(obj, f64::from_bits(sso.bits()));
            assert_eq!(ok, 1, "delete should report success");

            // gone after delete
            assert_eq!(
                crate::value::js_is_truthy(crate::object::js_object_has_property(
                    obj_box,
                    f64::from_bits(sso.bits())
                )),
                0,
                "SSO key should be removed after delete"
            );
        }
    }
}

#[cfg(test)]
mod descriptor_delete_tests_10840 {
    use super::*;

    #[test]
    fn deleting_configurable_read_only_data_allows_readding_the_key() {
        let _lock = crate::gc::global_side_table_test_lock();
        for enumerable in [true, false] {
            let obj = crate::object::js_object_alloc(0, 8);
            let a = crate::string::js_string_from_bytes(b"a".as_ptr(), 1);
            let b = crate::string::js_string_from_bytes(b"b".as_ptr(), 1);
            crate::object::js_object_set_field_by_name(obj, a, 1.0);
            crate::object::js_object_set_field_by_name(obj, b, 2.0);
            super::super::descriptor_state::set_property_attrs(
                obj as usize,
                "a".to_string(),
                super::super::descriptor_state::PropertyAttrs::new(false, enumerable, true),
            );

            assert_eq!(js_object_delete_field(obj, a), 1);
            assert!(
                super::super::descriptor_state::get_property_attrs(obj as usize, "a").is_none(),
                "a successful delete must discard the deleted key's attributes"
            );
            crate::object::js_object_set_field_by_name(obj, a, 9.0);
            assert_eq!(
                crate::object::js_object_get_field_by_name(obj, a).bits(),
                9.0f64.to_bits(),
                "assignment must recreate the deleted property"
            );
            assert_eq!(
                crate::object::js_object_get_field_by_name(obj, b).bits(),
                2.0f64.to_bits(),
                "deleting a must preserve b"
            );
            let keys = crate::object::js_object_keys(obj);
            assert_eq!(crate::array::js_array_length(keys), 2);
            assert!(unsafe {
                crate::string::js_string_key_matches(crate::array::js_array_get(keys, 0), b)
            });
            assert!(unsafe {
                crate::string::js_string_key_matches(crate::array::js_array_get(keys, 1), a)
            });
        }
    }

    #[test]
    fn deleting_nonconfigurable_read_only_data_keeps_the_descriptor() {
        let _lock = crate::gc::global_side_table_test_lock();
        let obj = crate::object::js_object_alloc(0, 8);
        let key = crate::string::js_string_from_bytes(b"locked".as_ptr(), 6);
        crate::object::js_object_set_field_by_name(obj, key, 7.0);
        super::super::descriptor_state::set_property_attrs(
            obj as usize,
            "locked".to_string(),
            super::super::descriptor_state::PropertyAttrs::new(false, true, false),
        );

        assert_eq!(js_object_delete_field(obj, key), 0);
        assert_eq!(
            crate::object::js_object_get_field_by_name(obj, key).bits(),
            7.0f64.to_bits()
        );
        let attrs = super::super::descriptor_state::get_property_attrs(obj as usize, "locked")
            .expect("refused delete must preserve the descriptor");
        assert!(!attrs.writable());
        assert!(!attrs.configurable());
    }
}

#[cfg(test)]
#[path = "rest_undefined_tests.rs"]
mod rest_undefined_tests;

#[cfg(test)]
#[path = "delete_rest/primitive_receiver_tests.rs"]
mod primitive_receiver_tests;
