//! get_field_by_name_f64, IC-miss slow path, and private-brand guards.
//! Pure relocation out of field_get_set.rs (issue #1103 split).

use super::*;
use crate::codegen_abi::LayoutWord;
use crate::object::class_registry::dispatch::MethodParams;
use crate::object::descriptor_state::KeyTarget;

/// Get a field by its string key name, returned as f64 (raw JSValue bits)
/// This preserves the NaN-boxing for strings and other pointer types
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_field_by_name_f64(
    obj: *const ObjectHeader,
    key: *const crate::StringHeader,
) -> f64 {
    if !cannot_be_private_member_name(key)
        && let Some(value) = private_member_get_by_name(obj, key)
    {
        return value;
    }
    if (obj as usize) > 0
        && (obj as usize) < 0x10000
        && !key.is_null()
        && let Some(name) = unsafe { super::super::has_own_helpers::str_from_string_header(key) }
    {
        let class_id = obj as usize as u32;
        if name == "name"
            && !super::super::class_registry::class_static_key_deleted(class_id, name)
            && let Some(cname) = super::super::class_registry::class_name_for_id(class_id)
        {
            let s = crate::string::js_string_from_bytes(cname.as_ptr(), cname.len() as u32);
            return crate::js_nanbox_string(s as i64);
        }
    }
    // date-fns `constructFrom`: `new date.constructor(value)`. A Date is a
    // NaN-boxed `DateCell` pointer (#2089); `js_object_get_field_by_name`
    // routes `.constructor` to the global Date constructor closure and every
    // other key to `undefined` without derefing the small cell as an object.
    // Only an ordinary object carries an alias. It is asked before the read:
    // the read can run a getter, or build a function-kind intrinsic, and
    // collect, and `obj` and `key` are raw.
    // The address is boxed here; any other word is the value itself, which can
    // be a Number.
    let receiver = match obj as u64 >> 48 {
        0 => crate::value::js_nanbox_pointer(obj as i64),
        _ => f64::from_bits(obj as u64),
    };
    if !key.is_null()
        && super::super::native_this_alias::alias_handle_for_object(receiver).is_some()
    {
        return aliased_get_field_by_name(obj, key);
    }
    f64::from_bits(js_object_get_field_by_name(obj, key).bits())
}

/// #4973: inherits-pattern instances (`http.Server.call(this, …)`): a read
/// that missed every layer forwards to the aliased native handle so
/// `server.listen` / `server.address` resolve to bound callables on the
/// codegen static-typed read-then-call path.
#[cold]
#[inline(never)]
fn aliased_get_field_by_name(obj: *const ObjectHeader, key: *const crate::StringHeader) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        (obj as u64 & crate::value::POINTER_MASK) as i64,
    ));
    let key_root = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    let value = js_object_get_field_by_name(obj, key);
    if value.bits() == crate::value::TAG_UNDEFINED {
        let key =
            (key_root.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::StringHeader;
        if let Some(name) = unsafe { super::super::has_own_helpers::str_from_string_header(key) }
            && let Some(fwd) = super::super::native_this_alias::alias_forward_property_read(
                receiver.get_nanbox_f64(),
                name,
            )
        {
            return fwd;
        }
    }
    f64::from_bits(value.bits())
}

/// Read a field by name from a *boxed* receiver, returning `undefined` when the
/// receiver is not an object.
///
/// `js_object_get_field_by_name_f64` takes an already-unboxed `*const
/// ObjectHeader` and dereferences it on faith. That is fine when codegen has
/// proven the receiver is an object, but `Response.json(data, init)` reads its
/// fields off a *runtime* `init` value that can be anything — a number, a
/// string, a symbol. A non-integer double like `3.14` unboxes to a bit pattern
/// squarely inside the heap-pointer magnitude window, so the raw read SIGSEGVs
/// (observed on `Response.json(x, 3.14)`).
///
/// This wrapper applies the same handle-band / `is_valid_obj_ptr` guard the
/// runtime fetch-option reader uses, so a non-object `init` yields `undefined`
/// fields instead of dereferencing a forged pointer. Codegen calls this with
/// the boxed value rather than re-implementing the pointer checks in IR.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_field_by_name_boxed(
    receiver: f64,
    key: *const crate::StringHeader,
) -> f64 {
    let value = crate::value::JSValue::from_bits(receiver.to_bits());
    // A reference, not only a heap pointer: a native handle (`HANDLE_TAG`) is
    // read through the handle property dispatch below.
    if !value.is_reference() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let raw = crate::value::js_nanbox_get_pointer(receiver);
    if raw == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // A handle-band id (a `Response`/`Request` forwarded as init) is not a heap
    // ObjectHeader; `js_object_get_field_by_name_f64` routes it through the
    // handle property dispatch, so hand it over directly.
    if crate::value::addr_class::is_handle_band(raw as usize) {
        return js_object_get_field_by_name_f64(raw as *const ObjectHeader, key);
    }
    if raw < 0x10000 || !crate::value::addr_class::is_valid_obj_ptr(raw as *const u8) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    js_object_get_field_by_name_f64(raw as *const ObjectHeader, key)
}

/// #2058: the universal `Object.prototype` methods inherited by every value,
/// including primitive numbers. Read as a property *value* (e.g.
/// `const f = n.toString`, `typeof n.isPrototypeOf`), these resolve to real
/// callable functions in Node — Perry binds them lazily via
/// `js_class_method_bind` so the value is both `typeof "function"` and
/// dispatchable through `js_native_call_method` (every name here has a
/// corresponding dispatch arm). `constructor` is excluded: it is a property
/// holding the `Number` function, not a bound method.
pub(crate) fn primitive_proto_method_name_static(key: &[u8]) -> Option<&'static [u8]> {
    match key {
        b"toString" => Some(b"toString"),
        b"valueOf" => Some(b"valueOf"),
        b"hasOwnProperty" => Some(b"hasOwnProperty"),
        b"isPrototypeOf" => Some(b"isPrototypeOf"),
        b"propertyIsEnumerable" => Some(b"propertyIsEnumerable"),
        b"toLocaleString" => Some(b"toLocaleString"),
        _ => None,
    }
}

/// Bind a primitive receiver's inherited method without allowing the closure
/// to retain the caller's key storage. Both finite-number guards route through
/// this helper so the pointer-lifetime rule has a single implementation.
pub(crate) unsafe fn bind_primitive_proto_method_static(
    receiver: f64,
    key: &[u8],
) -> Option<JSValue> {
    let method = primitive_proto_method_name_static(key)?;
    let result = super::super::js_class_method_bind(receiver, method.as_ptr(), method.len());
    Some(JSValue::from_bits(result.to_bits()))
}

/// Static-name lowering traffics in immutable AOT descriptors instead of
/// thread-local heap pointers. APIs below this wrapper still consume a
/// `StringHeader*`, so descriptors are lazily interned once per runtime thread.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_field_by_property_id_f64(
    obj: *const ObjectHeader,
    property_id: i64,
) -> f64 {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(key_ref) = crate::string::perry_string_ref_from_dispatch_id(property_id, &mut scratch)
    else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let key = crate::string::materialize_dispatch_key(key_ref);
    js_object_get_field_by_name_f64(obj, key)
}

/// By-id sibling of `js_object_set_field_by_name`. See
/// `js_object_get_field_by_property_id_f64` for descriptor materialization.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_set_field_by_property_id(
    obj: *mut ObjectHeader,
    property_id: i64,
    value: f64,
) {
    #[cfg(debug_assertions)]
    super::field_ops::debug_assert_one_number_encoding(value.to_bits());
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(key_ref) = crate::string::perry_string_ref_from_dispatch_id(property_id, &mut scratch)
    else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_u64(obj as u64);
    let value = scope.root_nanbox_f64(value);
    let key = crate::string::materialize_dispatch_key(key_ref);
    js_object_set_field_by_name(
        obj.get_nanbox_u64() as *mut ObjectHeader,
        key,
        value.get_nanbox_f64(),
    );
}

/// A `Timeout` / `Immediate` handle method key, as a `'static` byte string:
/// the literal out of this list, never a borrow of `key`.
///
/// #8133: every caller derives `key` as `key_string + size_of::<StringHeader>()` — the
/// interior of a movable GC heap string that is unreachable the moment the read returns —
/// and `js_class_method_bind` captures the pointer it is given into the bound closure for
/// `dispatch_bound_method` to re-read at CALL time. So that pointer must be a `'static`
/// literal, never a borrow of `key` (#7747 is the same case on the Buffer path).
///
/// Returning the literal rather than answering `bool` is deliberate: a caller has nothing
/// to pair with its own pointer, so the obvious code cannot hold a stale one. Same shape as
/// `buffer_method_name_static` (#7747).
///
/// Bit flipped into the ShapeId a compact MRU word publishes when the key is
/// SPILL-located. **Must equal `PACKED_SPILL_FLIP` in perry-codegen.**
///
/// ShapeIds live in [0x8000_0000, 0xC000_0000), so flipping the TOP TWO bits
/// lands a spill entry in [0x4000_0000, 0x8000_0000) — the one u32 band that
/// is neither a ShapeId, nor a synthetic class id (at or above 0x8000_0000
/// today, [0xC000_0000, 0xFFFF_0000) under #10824), nor reachable by an
/// ordinary HIR class id without ~2^30 classes. Flipping only bit 30 would
/// land it in [0xC000_0000, 2^32), which #10824 turns into the synthetic
/// class-id range — a receiver carrying one would then take the inline load
/// with a spill index, silently.
/// The emitted hit path's plain compare therefore declines a spill entry for
/// free, which is what let the overflow-bit test (a 10-byte `movabs`, a `test`
/// and a branch) leave the hit path of every site, including the ones whose
/// field is inline and could never see the bit.
pub(crate) const PACKED_SPILL_FLIP: u32 = 0xC000_0000;

/// Does this heap property key have exactly these bytes?
///
/// Length first, so a mismatched key costs one `u32` load and a compare — the
/// point is to keep the fast-path probe cheaper than the ladder it skips.
///
/// # Safety
/// `key` must be null or a live heap `StringHeader` (the same contract every
/// other key read in this file relies on — property-name literals are interned
/// as heap strings, never SSO immediates).
#[inline]
unsafe fn key_bytes_are(key: *const crate::StringHeader, want: &[u8]) -> bool {
    if key.is_null() || (*key).byte_len as usize != want.len() {
        return false;
    }
    let p = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    std::slice::from_raw_parts(p, want.len()) == want
}
#[path = "ic_miss/class_field_chain.rs"]
mod class_field_chain;
#[path = "ic_miss/class_field_define_fast.rs"]
mod class_field_define_fast;

/// The complete read of `key` on a receiver the probe declined or never
/// sees: the exotic receivers' spec paths (a Proxy, a native-alias object, an
/// Array subclass's elements and `length`, an Array's `length`, a closure's
/// own properties, a Buffer, a typed array, a small native handle); every
/// other receiver takes the complete by-name operation. Nothing is learned.
pub(crate) fn get_field_miss(obj: *const ObjectHeader, key: *const crate::StringHeader) -> f64 {
    let mut obj = obj;
    let mut key = key;
    if !key.is_null() {
        let obj_bits = obj as u64;
        if crate::value::is_short_string_bits(obj_bits) {
            let v = js_object_get_field_by_name(obj, key);
            return f64::from_bits(v.bits());
        }
    }
    if obj.is_null() || key.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // A Proxy is a small fake pointer in its own band; route it before any
    // header read (#2846).
    {
        let addr = obj as u64;
        if crate::value::addr_class::is_proxy_cell(addr as usize) {
            let boxed = f64::from_bits(crate::value::POINTER_TAG | (addr & 0x0000_FFFF_FFFF_FFFF));
            if crate::proxy_hooks::proxy_is_proxy(boxed) != 0 {
                let key_f64 = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
                return crate::proxy_hooks::proxy_get(boxed, key_f64);
            }
        }
    }
    unsafe { crate::object::field_rep_store::migrate_on_miss(obj as usize) };
    let gc_header = unsafe { crate::value::addr_class::try_read_gc_header(obj as usize) };
    let gc_kind = gc_header.map(|h| h.obj_type);
    // A module namespace: `crypto.randomUUID` answers from the last complete
    // read of it (#17617).
    use crate::object::native_module::WebCryptoRead;
    let mut unread = None;
    if gc_kind == Some(crate::gc::GC_TYPE_OBJECT)
        && unsafe { (*obj).class_id } == crate::object::native_module::NATIVE_MODULE_CLASS_ID
    {
        match unsafe { crate::object::native_module::web_crypto_read(obj, key) } {
            WebCryptoRead::Method(value) => return value,
            WebCryptoRead::Unread(index, name) => unread = Some((index, name)),
            WebCryptoRead::Complete => {}
        }
    }
    if gc_kind == Some(crate::gc::GC_TYPE_OBJECT)
        && unsafe { super::super::native_this_alias::object_alias(obj) }.is_some()
    {
        return js_object_get_field_by_name_f64(obj, key);
    }
    if crate::value::addr_class::is_above_handle_band(obj as usize) {
        if gc_kind == Some(crate::gc::GC_TYPE_OBJECT) {
            if let Some(elements_key) =
                unsafe { crate::array::subclass_elements::key_of_header(key) }
                && let Some(view) =
                    unsafe { crate::array::subclass_elements::own_elements(obj as usize) }
                && let Some(value) =
                    unsafe { crate::array::subclass_elements::get_by_key(view, elements_key) }
            {
                return value;
            }
            if unsafe { key_bytes_are(key, b"length") } {
                let receiver = crate::value::js_nanbox_pointer(obj as i64);
                if let Some(length) = crate::array::array_subclass_fast_length(receiver) {
                    return length;
                }
            }
        } else {
            // An array is answered by its complete reader (`length` first).
            if gc_kind.is_some_and(|kind| crate::gc_type_is_array!(kind)) {
                return unsafe {
                    f64::from_bits(super::array_canonical_read::get(obj, key).bits())
                };
            }
            unsafe {
                let mut addr = obj as usize;
                let read = closure_dynamic_prop_by_key(&mut addr, &mut key);
                obj = addr as *const ObjectHeader;
                if let Some(val) = read {
                    return val;
                }
                if super::has_property::closure_get_is_complete(obj as usize, key) {
                    return f64::from_bits(crate::value::TAG_UNDEFINED);
                }
                if gc_kind == Some(crate::gc::GC_TYPE_SYMBOL) {
                    let receiver = crate::value::js_nanbox_pointer(obj as i64);
                    return super::primitive_canonical_get(
                        receiver,
                        crate::value::js_nanbox_string(key as i64),
                        "Symbol",
                    );
                }
                let binary_receiver =
                    crate::typedarray_hook_slots::is_offheap_sidetable_alloc(obj as usize);
                if binary_receiver
                    && (crate::buffer::is_registered_buffer(obj as usize)
                        || crate::typedarray_hook_slots::lookup_typed_array_kind(obj as usize)
                            .is_some())
                {
                    let value = js_object_get_field_by_name(obj, key);
                    return f64::from_bits(value.bits());
                }
            }
        }
    }
    if crate::value::addr_class::is_small_handle(obj as usize) {
        {
            let boxed =
                f64::from_bits(crate::value::POINTER_TAG | ((obj as u64) & 0x0000_FFFF_FFFF_FFFF));
            if crate::proxy_hooks::proxy_is_proxy(boxed) != 0 {
                let key_f64 = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
                return crate::proxy_hooks::proxy_get(boxed, key_f64);
            }
        }
        unsafe {
            let key_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
            let key_len = (*key).byte_len as usize;
            let key_bytes = std::slice::from_raw_parts(key_ptr, key_len);
            if key_bytes == b"constructor" {
                if let Some(ctor) = crate::object::fetch_handle_constructor_value(obj as usize) {
                    return f64::from_bits(ctor.bits());
                }
                let dispatched = match handle_property_dispatch() {
                    Some(dispatch) => dispatch(obj as i64, key_ptr, key_len),
                    None => f64::from_bits(crate::value::TAG_UNDEFINED),
                };
                let constructor = crate::object::http_handle_prototype::constructor_or_stub(
                    obj as usize,
                    dispatched,
                );
                return f64::from_bits(constructor.bits());
            }
        }
        if let Some(dispatch) = handle_property_dispatch() {
            unsafe {
                let key_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
                let key_len = (*key).byte_len as usize;
                let bits = dispatch(obj as i64, key_ptr, key_len);
                if bits.to_bits() == crate::value::TAG_UNDEFINED
                    && let Some(v) = crate::object::prototype_chain::object_static_prototype(
                        obj as usize,
                    )
                    .and(
                        crate::object::prototype_chain::resolve_inherited_field(obj as usize, key),
                    )
                    && v.bits() != crate::value::TAG_UNDEFINED
                {
                    return f64::from_bits(v.bits());
                }
                return bits;
            }
        }
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    if (obj as usize) < 0x10000 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    if let Some((index, name)) = unread {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_raw_const_ptr(obj);
        let value = super::get_field_by_name::get_field_by_name_after_site_miss(obj, key);
        receiver.with_const_ptr(|obj| unsafe {
            crate::object::native_module::note_web_crypto_read(obj, index, name, value.bits())
        });
        return f64::from_bits(value.bits());
    }
    let value = super::get_field_by_name::get_field_by_name_after_site_miss(obj, key);
    f64::from_bits(value.bits())
}

// Polymorphic numeric-key get/set (`js_object_get_index_polymorphic` /
// `js_object_set_index_polymorphic`) live in `polymorphic_index.rs`:
// they dispatch by GC type (array vs object vs closure vs buffer) rather
// than touching object field storage directly, so they were split out
// of this module. See `polymorphic_index.rs` for the implementations
// and the #471 fix notes.

#[cfg(test)]
mod ladder_skip_tests {
    //! The receiver-classification ladder (closure / buffer / typed-array
    //! probes) runs only for receivers that are NOT `GC_TYPE_OBJECT`. The
    //! typed-array registry counts its probes per thread, so "the ladder was
    //! skipped" is directly observable — and the Array receiver case pins that
    //! the counter still moves when the ladder does run, so this cannot pass
    //! by the counter having stopped counting.
    use crate::object::ObjectHeader;

    fn key_of(bytes: &[u8]) -> *const crate::StringHeader {
        crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
    }

    #[test]
    fn an_object_miss_does_not_consult_the_typed_array_registry() {
        let _lock = crate::gc::global_side_table_test_lock();
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 4));
        let present = scope.root_string_ptr(key_of(b"ladder_present"));
        let absent = scope.root_string_ptr(key_of(b"ladder_absent"));
        obj.with_mut_ptr(|o| {
            present.with_const_ptr(|k| crate::object::js_object_set_field_by_name(o, k, 3.0))
        });

        // The OWN-key miss — the read every megamorphic site takes, and the
        // one the ladder skip was measured on. It resolves in the keys scan
        // and returns before the handler's by-name tail.
        let before = crate::typedarray_hook_slots::test_typed_array_registry_probe_count();
        let hit = obj.with_mut_ptr(|o: *mut ObjectHeader| {
            present.with_const_ptr(|k| super::get_field_miss(o, k))
        });
        assert_eq!(hit, 3.0, "test premise: the own key is answered");
        assert_eq!(
            crate::typedarray_hook_slots::test_typed_array_registry_probe_count(),
            before,
            "a GC_TYPE_OBJECT receiver must skip the closure/buffer/typed-array \
             ladder: its kind byte already rules all three out (#10828, rule 3)"
        );
        // An ABSENT key falls through to `js_object_get_field_by_name`, whose
        // own dispatch still probes the registries for an object receiver (8
        // probes, measured) — a separate ladder this change does not touch,
        // so its count is deliberately not asserted here.
        let missing = obj.with_mut_ptr(|o: *mut ObjectHeader| {
            absent.with_const_ptr(|k| super::get_field_miss(o, k))
        });
        assert_eq!(missing.to_bits(), crate::value::TAG_UNDEFINED);

        // The ladder still runs for a receiver that is not an object: a dense
        // array asked for a non-`length` key reaches the typed-array probe.
        let arr = crate::array::js_array_alloc(2);
        let before = crate::typedarray_hook_slots::test_typed_array_registry_probe_count();
        let v = absent.with_const_ptr(|k| super::get_field_miss(arr as *const ObjectHeader, k));
        assert_eq!(v.to_bits(), crate::value::TAG_UNDEFINED);
        assert!(
            crate::typedarray_hook_slots::test_typed_array_registry_probe_count() > before,
            "test premise: a non-object receiver still walks the ladder, so the \
             counter this test reads is live"
        );
    }
}

#[cfg(test)]
mod sso_tests_1781 {
    use super::super::*;

    #[test]
    fn object_keys_values_entries_on_string_do_not_crash() {
        // Regression: Object.keys/values/entries on a string segfaulted
        // (the value was deref'd as an ObjectHeader; SSO strings aren't even
        // pointers). Now they yield index keys / chars / [index,char].
        let heap = crate::string::js_string_from_bytes(b"abc".as_ptr(), 3);
        let v = crate::value::js_nanbox_string(heap as i64);
        assert_eq!(crate::array::js_array_length(js_object_keys_value(v)), 3);
        assert_eq!(crate::array::js_array_length(js_object_values_value(v)), 3);
        assert_eq!(crate::array::js_array_length(js_object_entries_value(v)), 3);
        // SSO string (<= 5 bytes) — the non-pointer case that crashed hardest.
        let sso = crate::value::JSValue::try_short_string(b"hi").unwrap();
        assert_eq!(
            crate::array::js_array_length(js_object_keys_value(f64::from_bits(sso.bits()))),
            2
        );
        // Number / boolean primitives → empty array (no own enumerable keys).
        assert_eq!(crate::array::js_array_length(js_object_keys_value(42.0)), 0);
    }

    /// #1781: `"id" in obj` for a key <= 5 bytes — the lookup key arrives as
    /// an inline SSO value (tag 0x7FF9). `is_string()` (STRING_TAG-only)
    /// rejected it, so `js_object_has_property` returned false even though the
    /// object had the key (stored keys are always heap, so materializing the
    /// SSO lookup key lets js_string_equals match).
    #[test]
    fn in_operator_finds_object_key_via_sso_lookup() {
        {
            let obj = crate::object::js_object_alloc(0, 0);
            let key = crate::string::js_string_from_bytes(b"id".as_ptr(), 2);
            crate::object::js_object_set_field_by_name(obj, key, 42.0);

            let obj_box = crate::value::js_nanbox_pointer(obj as i64);
            let sso = crate::value::JSValue::try_short_string(b"id").unwrap();
            assert!(sso.is_short_string());
            let present = js_object_has_property(obj_box, f64::from_bits(sso.bits()));
            assert_ne!(
                crate::value::js_is_truthy(present),
                0,
                "SSO key 'id' should be found via `in`"
            );

            let missing = crate::value::JSValue::try_short_string(b"zz").unwrap();
            let absent = js_object_has_property(obj_box, f64::from_bits(missing.bits()));
            assert_eq!(
                crate::value::js_is_truthy(absent),
                0,
                "absent SSO key 'zz' should not be found"
            );
        }
    }
}

/// The ClassDefinitionEvaluation captured by the currently executing
/// method function. Each vtable call pushes one entry, including an
/// `undefined` delimiter for ordinary classes, so a nested call never
/// inherits its caller's private-name environment by accident.
///
/// An entry is the brand and the receiver the method runs on (0: not
/// recorded). A direct call of a compiled body pushes nothing, so the receiver
/// tells such a body from the method that pushed the entry.
///
/// A field of the per-thread record of frame-marked stacks
/// ([`crate::exception::marks::CatchStacks`]).
static PRIVATE_LEXICAL_BRAND_STACK: crate::exception::marks::CatchStackKey<LexicalBrand> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.private_lexical_brand);

use crate::exception::marks::LexicalBrand;

/// `entered` of an entry that a body pushed for a class around its own.
const ENTERED_OUTER: u64 = 2;

/// The entry under the one at `height` when both are of one activation: one
/// frame pushed them, or a body pushed the upper one for a class around its own
/// and the lower one is that body's.
#[inline(always)]
fn entry_under(
    stack: &crate::exception::marks::CatchStack<LexicalBrand>,
    height: usize,
) -> Option<LexicalBrand> {
    let (mark, [_, receiver, entered]) = stack.at_height(height)?;
    let (under, entry) = stack.at_height(height - 1)?;
    (mark == under || entered == ENTERED_OUTER && receiver != 0 && receiver == entry[1])
        .then_some(entry)
}

/// Push the lexical brand for the calling frame's dispatch.
#[cfg(test)]
#[inline(always)]
pub(crate) fn private_lexical_brand_push(value: f64) {
    private_lexical_brand_push_at(crate::exception::frame_mark(), value);
}

/// Push the lexical brand for the dispatch the frame `mark` names.
#[inline]
pub(crate) fn private_lexical_brand_push_at(mark: usize, value: f64) {
    push_lexical_brand(mark, value, [0, 0]);
}

/// [`private_lexical_brand_push_at`] for a method that runs on `receiver`.
#[inline]
pub(crate) fn private_lexical_brand_push_for(mark: usize, value: f64, receiver: f64) {
    push_lexical_brand(mark, value, [receiver.to_bits(), 0]);
}

/// [`private_lexical_brand_push_for`] for a static method, whose body is never
/// a direct call's: a member that `this` runs directly is another body.
pub(crate) fn static_lexical_brand_push(mark: usize, value: f64, this: f64, class_id: u32) {
    if !super::super::class_registry::is_class_object_value(this)
        && super::super::class_registry::borrowed_method::is_instance_of_first_evaluation(
            this, class_id,
        )
    {
        note_borrowed_receiver(this, value);
    }
    push_lexical_brand(mark, value, [this.to_bits(), 1]);
}

/// `super()` returned another object: the constructor that runs on `this` goes
/// on with `replacement`.
pub(crate) fn private_lexical_brand_rebind(this: f64, replacement: f64) {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        if let Some([_, receiver, _]) = stack.borrow_mut().last_mut()
            && *receiver == this.to_bits()
        {
            *receiver = replacement.to_bits();
        }
    });
}

#[inline]
fn push_lexical_brand(mark: usize, value: f64, [receiver, entered]: [u64; 2]) {
    let entry = [value.to_bits(), receiver, entered];
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| stack.borrow_mut().push(mark, entry));
}

pub(crate) fn private_lexical_brand_pop() {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        stack.borrow_mut().pop();
    });
}

pub(crate) fn private_lexical_brand_unwind_to(sp: usize) {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        stack.borrow_mut().unwind_to(sp);
    });
}

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) fn private_lexical_brand_restore_depth(depth: usize) {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        stack.borrow_mut().restore_depth(depth);
    });
}

pub(crate) fn private_lexical_brand_check_marks(sp: usize) {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        crate::exception::marks::check_marks(stack.borrow().marks(), sp, "private_lexical_brand")
    });
}

pub(crate) fn private_lexical_brand_depth() -> usize {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| stack.borrow().len())
}

/// Drop the brands at or above `depth` (a scope's own exit; idempotent after
/// a landing pad already popped them).
pub(crate) fn private_lexical_brand_truncate(depth: usize) {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| stack.borrow_mut().truncate(depth));
}

pub(crate) fn scan_private_lexical_brand_roots_mut(
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        for bits in stack.borrow_mut().iter_mut().flatten() {
            visitor.visit_nanbox_u64_slot(bits);
        }
    });
    scan_private_member_access_hint_roots_mut(visitor);
}

/// The evaluation of `declaring_class_id` that the running code belongs to:
/// the first one the entries of the innermost activation name. A body that reads the
/// private names of several classes around it pushes one entry for each.
fn current_private_lexical_brand(declaring_class_id: u32) -> Option<u64> {
    running_evaluation(declaring_class_id, None)
}

/// [`current_private_lexical_brand`] for a body that runs on `this`. This is
/// the one rule for every kind of call: a call through a function object pushes
/// an entry with its receiver, a direct call of a compiled body pushes none. An
/// entry of another receiver is then the caller's, and `this` answers when it
/// is an instance of the class.
fn running_evaluation(declaring_class_id: u32, this: Option<f64>) -> Option<u64> {
    let (bits, receiver) = PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        let stack = stack.borrow();
        let mut depth = stack.len();
        let mut entry = stack.last().copied();
        while let Some([bits, receiver, _]) = entry {
            let value = f64::from_bits(bits);
            // Ordinary inherited dispatch can publish the most-derived
            // evaluation. Resolve the declaring template on that pinned chain;
            // an explicitly bound ancestor method already starts at its exact
            // lexical owner.
            if let Some(owner) = instance_ancestor_evaluation_brand(value, declaring_class_id) {
                return Some((owner, receiver));
            }
            // The template's own class value is its first evaluation, which no
            // pinned chain walk can name.
            if super::super::class_ref_id(value) == Some(declaring_class_id) {
                return Some((bits, receiver));
            }
            // The entry of a body called directly: those below are of its
            // callers, in whose frame it may run.
            if bits == crate::value::TAG_UNDEFINED && receiver != 0 {
                break;
            }
            entry = entry_under(&stack, depth);
            depth -= 1;
        }
        None
    })?;
    let direct = this.is_some_and(|this| {
        receiver != 0
            && receiver != this.to_bits()
            && (private_evaluation_brand(this, declaring_class_id).is_some()
                || super::super::class_registry::borrowed_method::inherits_first_evaluation(
                    this,
                    declaring_class_id,
                ))
    });
    (!direct).then_some(bits)
}

/// Whether `this` is an ordinary instance that `evaluation` itself built. GC
/// leaf; `false` proves nothing (an instance of a derived class).
#[inline]
pub(crate) fn is_built_by_evaluation(this: f64, evaluation: f64) -> bool {
    let object = |value: f64| {
        crate::value::addr_class::pointer_value_header(value.to_bits())
            .filter(|header| {
                !crate::gc_type_is_not_object!(header.obj_type)
                    && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            })
            .map(|_| (value.to_bits() & crate::value::POINTER_MASK) as *const ObjectHeader)
    };
    let (Some(this), Some(class)) = (object(this), object(evaluation)) else {
        return false;
    };
    unsafe {
        // A1_UNPROVEN: record-first: ic_miss entry (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(this as *mut _));
        if !meta.is_null() && (*meta).private_evaluation_brand != 0 {
            return (*meta).private_evaluation_brand == evaluation.to_bits();
        }
        crate::object::shapes::object_evaluation_is(this, class)
    }
}

/// The innermost entry when no other of its activation can answer: `Some(None)`
/// for none, `None` when there are several.
#[inline(always)]
fn sole_lexical_brand() -> Option<Option<LexicalBrand>> {
    PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        let stack = stack.borrow();
        let top = stack.last().copied();
        (top.is_none_or(|[bits, ..]| bits == crate::value::TAG_UNDEFINED)
            || entry_under(&stack, stack.len()).is_none())
        .then_some(top)
    })
}

/// Whether the entries of the innermost frame leave a body on `this` to be
/// answered by `this`: there is none, or its one entry names nothing or is of
/// another receiver.
pub(crate) fn receiver_answers_without_entry(this: f64) -> bool {
    sole_lexical_brand().is_some_and(|top| {
        top.is_none_or(|[bits, receiver, _]| {
            bits == crate::value::TAG_UNDEFINED || receiver != 0 && receiver != this.to_bits()
        })
    })
}

/// Whether some member has run on a receiver that its evaluation did not
/// build. It never returns to 0; compiled members test it
/// (`codegen/direct_body.rs`).
#[unsafe(no_mangle)]
pub static PERRY_BORROWED_RECEIVER: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

/// Whether some template has been evaluated a second time.
static TEMPLATE_EVALUATED_AGAIN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Whether the evaluation that built `this` extends the evaluation `home`, by
/// the prototypes of the class objects. GC leaf; `false` proves nothing.
fn evaluation_extends(this: f64, home: f64) -> bool {
    let Some(mut class) = private_evaluation_brand_value(this) else {
        return false;
    };
    for _ in 0..8 {
        let object = JSValue::from_bits(class.to_bits()).as_pointer::<ObjectHeader>();
        let parent = unsafe { crate::object::shapes::object_prototype_word(object) };
        if parent == home.to_bits() {
            return true;
        }
        class = f64::from_bits(parent);
        if !super::super::class_registry::is_class_object_value(class) {
            break;
        }
    }
    false
}

/// Whether some template has several evaluations, so that a receiver may be of
/// another one than the member that runs on it.
#[inline]
pub(crate) fn template_evaluated_again() -> bool {
    TEMPLATE_EVALUATED_AGAIN.load(std::sync::atomic::Ordering::Relaxed)
}

/// A member at home in `home` (`undefined`: in the evaluation of `this`) is
/// about to run on `this`.
#[inline]
pub(crate) fn note_borrowed_receiver(this: f64, home: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    if home.to_bits() != crate::value::TAG_UNDEFINED
        && template_evaluated_again()
        && PERRY_BORROWED_RECEIVER.load(Relaxed) == 0
        && !is_built_by_evaluation(this, home)
        && !evaluation_extends(this, home)
    {
        PERRY_BORROWED_RECEIVER.store(1, Relaxed);
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_DIRECT_BODY_ENTER: extern "C" fn(f64, u32) -> i32 = js_direct_body_enter;

/// Compiled code: a member body starts on `this`. The first body after an entry
/// is the one the entry was pushed for. A later one on the same receiver was
/// called directly, so it pushes an entry that lets `this` answer. Returns the
/// height [`js_direct_body_leave`] restores, plus one, or 0 for no entry: the
/// body then runs as it is. `lexical`: a private member, which its caller's
/// evaluation resolved.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_direct_body_enter(this: f64, lexical: u32) -> i32 {
    let caller = PRIVATE_LEXICAL_BRAND_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        let height = stack.len();
        let [brand, receiver, entered] = stack.last_mut()?;
        if *receiver != this.to_bits() || *brand == crate::value::TAG_UNDEFINED {
            return None;
        }
        let first = *entered == 0;
        if first {
            *entered = 1;
        }
        (!first && lexical == 0).then_some((height, *brand))
    });
    let Some((height, brand)) = caller else {
        return 0;
    };
    if private_evaluation_brand_value(this).is_some_and(|own| own.to_bits() == brand) {
        return 0;
    }
    // Inlined, the body shares its caller's frame, whose pads drop the entry.
    let mark = crate::exception::caller_frame_mark() - 1;
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    push_lexical_brand(mark, undefined, [this.to_bits(), 1]);
    height as i32 + 1
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_DIRECT_BODY_LEAVE: extern "C" fn(i32) = js_direct_body_leave;

/// Drops the entry that [`js_direct_body_enter`] pushed.
#[unsafe(no_mangle)]
pub extern "C" fn js_direct_body_leave(entered: i32) {
    private_lexical_brand_truncate(entered as usize - 1);
}

/// [`running_evaluation`] as a value.
pub(crate) fn running_evaluation_value(declaring_class_id: u32, this: f64) -> Option<f64> {
    running_evaluation(declaring_class_id, Some(this)).map(f64::from_bits)
}

/// The class-definition evaluation `value` belongs to for members of
/// `declaring_class_id`: a class object of that template is its own, and an
/// instance's is its recorded brand's ancestor for that template.
pub(crate) fn class_evaluation_of(value: f64, declaring_class_id: u32) -> Option<f64> {
    private_evaluation_brand(value, declaring_class_id).map(f64::from_bits)
}

pub(crate) fn current_private_lexical_brand_value(declaring_class_id: u32) -> Option<f64> {
    current_private_lexical_brand(declaring_class_id).map(f64::from_bits)
}

/// Record the owner of a `ClassExprFresh` instance or evaluation prototype.
/// Prototypes carry lexical ownership only; private access still separately
/// requires an initialized instance element. The brand lives in the
/// shared evaluation holder named by the ordinary instance's birth shape.
/// Replacement receivers and lexical prototypes keep their per-object record.
pub(crate) unsafe fn stamp_private_evaluation_brand(obj: *mut ObjectHeader, class_value: f64) {
    if obj.is_null() || !super::super::class_registry::is_class_object_value(class_value) {
        return;
    }
    // A1_UNPROVEN: record-first: ic_miss entry (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
    if (meta.is_null() || (*meta).private_evaluation_brand == 0)
        && crate::object::shapes::object_evaluation_brand(obj) == class_value.to_bits()
    {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let class_handle = scope.root_nanbox_f64(class_value);
    let (meta, _) =
        // A1_UNPROVEN: instance from a JS value, no type test (kind-A/B question for S0b-S0e).
        obj_handle.across_mut::<ObjectHeader, _>(|| crate::object::object_meta_ensure(crate::meta_obj_runtime_born!(obj), crate::object::MetaReason::EvalBrand));
    let brand = class_handle.get_nanbox_f64().to_bits();
    crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).private_evaluation_brand));
    (*meta).private_evaluation_brand = brand;
    crate::gc::runtime_write_barrier_slot(
        meta as usize,
        &(*meta).private_evaluation_brand as *const u64 as usize,
        brand,
    );
}

/// Record an evaluation on a fresh class receiver's shape. This also serves
/// static subclass births and class-env stamps, whose actual prototype may
/// differ from the evaluation holder. Return-override stamps use the metadata
/// helper above instead.
pub(crate) unsafe fn stamp_private_birth_evaluation_brand(
    obj: *mut ObjectHeader,
    class_value: f64,
) {
    if obj.is_null() || !super::super::class_registry::is_class_object_value(class_value) {
        return;
    }
    crate::object::shapes::stamp_evaluation_holder(obj, class_value.to_bits());
}

/// Return the per-evaluation brand carried by `value`, provided it belongs to
/// `declaring_class_id`'s compile-time template. A fresh class object is its
/// own static brand; instances name it through their shape's evaluation holder.
fn private_evaluation_brand(value: f64, declaring_class_id: u32) -> Option<u64> {
    if declaring_class_id == 0 {
        return None;
    }
    let value_is_class_object = super::super::class_registry::is_class_object_value(value);
    if value_is_class_object {
        let object = JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>();
        if !object.is_null() && js_object_get_class_id(object) == declaring_class_id {
            return Some(value.to_bits());
        }
    }
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let object = value.as_pointer::<ObjectHeader>();
    let brand = unsafe {
        if object.is_null() || !crate::object::object_is_shaped(object) {
            return None;
        }
        f64::from_bits(private_receiver_evaluation_bits(object))
    };
    if !value_is_class_object {
        // #11127/#11131: an instance carries its MOST-DERIVED evaluation; an
        // ancestor's brand is that evaluation's pinned heritage chain. An
        // instance of a declaration that extends an evaluation carries none:
        // the heritage of its class names it.
        if !super::super::class_registry::is_class_object_value(brand) {
            return super::super::class_env::subclass_instance_evaluation(
                f64::from_bits(value.bits()),
                declaring_class_id,
            );
        }
        return instance_ancestor_evaluation_brand(brand, declaring_class_id);
    }
    if !super::super::class_registry::is_class_object_value(brand) {
        return None;
    }
    let object = JSValue::from_bits(brand.to_bits()).as_pointer::<ObjectHeader>();
    (!object.is_null() && js_object_get_class_id(object) == declaring_class_id)
        .then_some(brand.to_bits())
}

/// Per-object brands cover replacement receivers and lexical prototypes;
/// ordinary instances carry their evaluation on the shape.
#[inline]
unsafe fn private_receiver_evaluation_bits(object: *const ObjectHeader) -> u64 {
    // A1_UNPROVEN: record-first: ic_miss entry (kind-A/B question for S0f).
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(object as *mut _));
    if !meta.is_null() && (*meta).private_evaluation_brand != 0 {
        return (*meta).private_evaluation_brand;
    }
    crate::object::shapes::object_evaluation_brand(object)
}

/// Return the fresh ClassDefinitionEvaluation object carried by a constructor
/// or instance/prototype. Unlike `private_evaluation_brand`, this does not require the
/// caller to know the compile-time template id; method dispatch uses it to
/// establish the callee's lexical private-name environment.
pub(crate) fn private_evaluation_brand_value(value: f64) -> Option<f64> {
    if super::super::class_registry::is_class_object_value(value) {
        return Some(value);
    }
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let object = value.as_pointer::<ObjectHeader>();
    let brand = unsafe {
        if object.is_null() || !crate::object::object_is_shaped(object) {
            return None;
        }
        f64::from_bits(private_receiver_evaluation_bits(object))
    };
    super::super::class_registry::is_class_object_value(brand).then_some(brand)
}

include!("ic_miss/private_member_access.rs");
include!("ic_miss/private_guard_fast.rs");
include!("ic_miss/private_evaluation_cache.rs");

/// The object that holds `value`'s private elements (#11791): `value`
/// itself when it is a shaped object, or its own property bag when it is a
/// function, an exotic cell (Map, Set, Date, Error, Promise, Temporal — the
/// instances `class X extends Map { #k = ... }` constructs) or a native
/// handle (the instance `class X extends http.Agent { #m() {} }` constructs).
/// A Proxy holds none of its target's private elements, and a primitive holds
/// none at all.
///
/// # Safety
/// Reads only headers; `value` may be any NaN-boxed value.
unsafe fn private_element_holder(value: f64) -> Option<KeyTarget> {
    if let Some(bag) = handle_private_holder(value) {
        return Some(KeyTarget::Object(bag));
    }
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let object = value.as_pointer::<ObjectHeader>() as *mut ObjectHeader;
    let header = crate::value::addr_class::try_read_gc_header(object as usize)?;
    if header.obj_type == crate::gc::GC_TYPE_CLOSURE {
        // A function is addressed by its closure: its store stays behind the
        // `closure::props` private leaves.
        let p = object as usize;
        return crate::closure::props::fn_has_key_store(p).then_some(KeyTarget::Function(p));
    }
    // An Array subclass instance keeps its private elements in the array's
    // named-property object, which growth carries to the new head.
    if crate::gc_type_is_array!(header.obj_type) {
        let bag = crate::array::array_property_bag(object as *const crate::array::ArrayHeader);
        return (!bag.is_null()).then_some(KeyTarget::Object(bag));
    }
    if crate::object::exotic_expando::exotic_kind_of_gc_type(header.obj_type).is_some() {
        let bag = crate::object::exotic_expando::property_bag(object as usize);
        return (!bag.is_null()).then_some(KeyTarget::Object(bag));
    }
    (crate::value::addr_class::is_plausible_heap_addr(object as usize)
        && crate::object::object_is_shaped(object))
    .then_some(KeyTarget::Object(object))
}

/// The property bag holding a native handle's private elements: a handle is
/// not a heap object, so a by-name access on the handle value never reaches
/// its bag; the field's storage key is read and written on the bag itself,
/// where its definition put it. `None` for any other value.
///
/// # Safety
/// `value` may be any NaN-boxed value.
unsafe fn handle_private_holder(value: f64) -> Option<*mut ObjectHeader> {
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_handle() {
        return None;
    }
    let bag = crate::object::handle_expando::handle_property_bag(value.as_handle() as i64);
    (!bag.is_null()).then_some(bag)
}

/// [`private_element_holder`] for a definition (a private field, or the
/// class brand of its private methods): a function, array, exotic cell or
/// native handle gets its property bag allocated on the first private element, as
/// on the first named property. May allocate; callers root `value` and read the holder
/// only after this returns.
///
/// # Safety
/// As [`private_element_holder`].
unsafe fn private_element_holder_for_definition(value: f64) -> Option<KeyTarget> {
    let boxed = JSValue::from_bits(value.to_bits());
    if boxed.is_handle() {
        let handle = boxed.as_handle() as i64;
        // Only a live native owner record has a bag word; any other handle
        // holds no private elements, and the definition throws below.
        if crate::object::class_handles::native_property_bag_access(handle, 0, 0).is_some() {
            crate::object::handle_expando::handle_property_bag_ensure(handle);
        }
    } else if boxed.is_pointer() {
        let addr = boxed.as_pointer::<ObjectHeader>() as usize;
        if crate::closure::is_closure_ptr(addr) {
            crate::closure::props::ensure_key_store(addr);
        } else if crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|header| crate::gc_type_is_array!(header.obj_type))
        {
            crate::array::array_property_bag_ensure(addr as *mut crate::array::ArrayHeader);
        } else if crate::object::exotic_expando::exotic_expando_kind(addr).is_some() {
            crate::object::exotic_expando::property_bag_ensure(addr);
        }
    }
    private_element_holder(value)
}

// Instance evaluation brands never grant access to static private elements.
fn private_static_receiver_is_constructor(value: f64) -> bool {
    super::super::class_value::class_value_id(value).is_some()
        || super::super::class_registry::is_class_object_value(value)
}

/// The private brand of class `class_id` in evaluation `evaluation_id`
/// (#11791): the class id for the shared evaluation, the evaluation's scalar
/// id (`private_storage_evaluation_id`) with the top bit set for a fresh one,
/// so the two spaces never meet. Scalars: a brand retains no class object.
#[inline]
fn private_brand_id(class_id: u32, evaluation_id: u64) -> u64 {
    if evaluation_id == PRIVATE_TEMPLATE_EVALUATION_ID {
        u64::from(class_id)
    } else {
        PRIVATE_FRESH_EVALUATION_BRAND | evaluation_id
    }
}

/// Marks a brand that names a fresh evaluation rather than a class id.
pub(crate) const PRIVATE_FRESH_EVALUATION_BRAND: u64 = 1 << 63;

/// Is private element `name` (`kind` 0 = field, else a method or accessor,
/// which the class brand covers) of `declaring_class_id` present on
/// `storage`, in the evaluation the access resolves to?
fn private_instance_element_is_present(
    storage: f64,
    declaring_class_id: u32,
    field_name_ptr: *const u8,
    field_name_len: u32,
    kind: u32,
) -> bool {
    if field_name_ptr.is_null() || field_name_len == 0 {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts(field_name_ptr, field_name_len as usize) };
    let Some(name) = intern_private_name(bytes) else {
        return false;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let storage = scope.root_nanbox_f64(storage);
    let evaluation_id =
        private_storage_evaluation_id(declaring_class_id, Some(storage.get_nanbox_f64()), None);
    if kind == 0 {
        return private_storage_key_by_id(declaring_class_id, evaluation_id, name)
            .is_present(storage.get_nanbox_f64());
    }
    let brand = private_brand_id(declaring_class_id, evaluation_id);
    match unsafe { private_element_holder(storage.get_nanbox_f64()) } {
        Some(KeyTarget::Object(holder)) => unsafe {
            crate::object::shapes::object_has_brand(holder, brand)
        },
        Some(KeyTarget::Function(p)) => unsafe {
            crate::closure::props::fn_private_has_brand(p, brand)
        },
        None => false,
    }
}

/// The name a class takes in its brand-check messages.
fn private_class_display_name(class_id: u32) -> String {
    super::super::class_registry::class_name_for_id(class_id)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "anonymous".to_string())
}

/// Install one class's instance-private brand on `obj` (#11791): move `obj`
/// to the shape that also carries the brand.
///
/// A class contributes one brand regardless of how many private methods or
/// accessors it declares. Re-installing that brand on the same object is the
/// observable error PrivateMethodOrAccessorAdd requires (for example when a
/// base constructor returns an object that was already initialized by the
/// derived class once).
#[unsafe(no_mangle)]
pub extern "C" fn js_private_brand_add(obj: f64, declaring_class_id: u32) -> f64 {
    if declaring_class_id == 0 {
        return obj;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(obj);
    // Resolving the evaluation can allocate class metadata; the holder is
    // derived from the rooted value afterwards.
    let evaluation_id =
        private_storage_evaluation_id(declaring_class_id, Some(obj.get_nanbox_f64()), None);
    let brand = private_brand_id(declaring_class_id, evaluation_id);
    let Some(holder) = (unsafe { private_element_holder_for_definition(obj.get_nanbox_f64()) })
    else {
        throw_private_type_error(&format!(
            "Cannot initialize private methods of class {} on this object",
            private_class_display_name(declaring_class_id)
        ));
    };
    let added = match holder {
        KeyTarget::Object(holder) => unsafe {
            crate::object::shapes::transition_object_shape_add_brand(holder, brand)
        },
        KeyTarget::Function(p) => unsafe { crate::closure::props::fn_private_add_brand(p, brand) },
    };
    if !added {
        throw_private_type_error(&format!(
            "Cannot initialize private methods of class {} twice on the same object",
            private_class_display_name(declaring_class_id)
        ));
    }
    obj.get_nanbox_f64()
}

/// Define an instance private field (#11791): claim its qualified name as an
/// own `ENTRY_PRIVATE` entry and store the value. Never Proxy [[Set]] or
/// [[DefineOwnProperty]]: a private field is not a property.
#[unsafe(no_mangle)]
pub extern "C" fn js_private_field_add(
    obj: f64,
    declaring_class_id: u32,
    field_key: f64,
    value: f64,
) -> f64 {
    // A short-string key may be materialized here, so root every GC-managed
    // operand before asking for a StringHeader and use only refreshed handles
    // afterwards.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(obj);
    let field_key = scope.root_nanbox_f64(field_key);
    let value = scope.root_nanbox_f64(value);
    let field_key_ptr = crate::value::js_get_string_pointer_unified(field_key.get_nanbox_f64())
        as *const crate::StringHeader;
    if field_key_ptr.is_null() {
        throw_private_type_error("Invalid private field name");
    }
    let field_name_len = unsafe { (*field_key_ptr).byte_len };
    let field_name_ptr = crate::string::string_data(field_key_ptr);
    let field_name = intern_private_name(unsafe {
        std::slice::from_raw_parts(field_name_ptr, field_name_len as usize)
    })
    .unwrap_or_else(|| throw_private_type_error("Invalid private field name"));
    let storage =
        private_instance_value_name(declaring_class_id, field_name, obj.get_nanbox_f64(), None);
    if storage.is_present(obj.get_nanbox_f64()) {
        throw_private_type_error(&format!(
            "Cannot initialize {field_name} twice on the same object"
        ));
    }
    let Some(holder) = (unsafe { private_element_holder_for_definition(obj.get_nanbox_f64()) })
    else {
        throw_private_type_error(&format!("Cannot initialize {field_name} on this object"));
    };
    // A class family's layout lists the element (`ENTRY_OPTIONAL`): the
    // definition fills its slot. Allocation-free.
    if storage.fill_optional(obj.get_nanbox_f64(), value.get_nanbox_f64()) {
        return value.get_nanbox_f64();
    }
    // Otherwise the definition claims the element: the same body as a
    // runtime element's first set.
    match holder {
        KeyTarget::Object(holder) => unsafe {
            private_element_set_on(
                holder,
                &storage,
                false,
                obj.get_nanbox_f64(),
                value.get_nanbox_f64(),
            )
        },
        KeyTarget::Function(p) => unsafe {
            crate::closure::props::fn_private_set(
                p,
                &storage,
                false,
                obj.get_nanbox_f64(),
                value.get_nanbox_f64(),
            )
        },
    };
    value.get_nanbox_f64()
}

/// Runtime-internal state the runtime keeps on an ordinary object it does not
/// own as a property (a `class X extends Response` instance's native Fetch
/// handle): an own `ENTRY_PRIVATE` element spelled `spelling`, exactly like a
/// class's `#field` (`js_private_field_add`). The shape says it is not a
/// property, so no `[[Get]]`, `in`, `hasOwnProperty`, descriptor, `delete`,
/// key listing or JSON walk sees it, whatever the receiver's class; a program
/// key of the same spelling is a distinct public property.
pub(crate) struct RuntimePrivateElement(PrivateStorageKey);

impl RuntimePrivateElement {
    pub(crate) fn new(spelling: &str) -> Self {
        Self(PrivateStorageKey {
            spelling: spelling.to_owned(),
            slot: std::cell::Cell::new(None),
        })
    }

    /// The element's value on `receiver`, `None` when it has none.
    pub(crate) fn get(&self, receiver: f64) -> Option<f64> {
        if let Some(value) = self.0.get_cached(receiver) {
            return Some(value);
        }
        self.0.is_present(receiver).then(|| self.0.get(receiver))
    }

    /// Define (or overwrite) the element on `receiver`. `false` when
    /// `receiver` can hold no private element (a primitive or a Proxy).
    pub(crate) fn set(&self, receiver: f64, value: f64) -> bool {
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj = scope.root_nanbox_f64(receiver);
        let value = scope.root_nanbox_f64(value);
        let present = self.0.is_present(obj.get_nanbox_f64());
        let holder = if present {
            unsafe { private_element_holder(obj.get_nanbox_f64()) }
        } else {
            unsafe { private_element_holder_for_definition(obj.get_nanbox_f64()) }
        };
        let Some(holder) = holder else {
            return false;
        };
        match holder {
            KeyTarget::Object(holder) => unsafe {
                private_element_set_on(
                    holder,
                    &self.0,
                    present,
                    obj.get_nanbox_f64(),
                    value.get_nanbox_f64(),
                )
            },
            KeyTarget::Function(p) => unsafe {
                crate::closure::props::fn_private_set(
                    p,
                    &self.0,
                    present,
                    obj.get_nanbox_f64(),
                    value.get_nanbox_f64(),
                )
            },
        }
    }
}

/// [`RuntimePrivateElement::set`] and a private field's definition
/// ([`js_private_field_add`], `present` false) on `holder`, the object holding
/// `obj`'s private elements (a function's store reaches it through
/// `closure::props::fn_private_set`). `present`: the element is already defined.
///
/// # Safety
/// `holder` is live and holds `obj`'s private elements.
pub(crate) unsafe fn private_element_set_on(
    holder: *mut ObjectHeader,
    storage: &PrivateStorageKey,
    present: bool,
    obj: f64,
    value: f64,
) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(obj);
    let value = scope.root_nanbox_f64(value);
    let pred_rep = crate::object::shapes::shape_rep_of_receiver(unsafe {
        (crate::object::shapes::object_shape_stamp(holder)).0
    });
    let holder = scope.root_raw_mut_ptr(holder);
    if !present {
        holder.with_mut_ptr::<ObjectHeader, _>(|holder| unsafe {
            crate::object::key_attrs::apply_edits(
                holder,
                &[crate::object::key_attrs::AttrsEdit::Private(
                    storage.as_bytes(),
                )],
            )
        });
    }
    if !storage.set_cached(obj.get_nanbox_f64(), value.get_nanbox_f64()) {
        // A dictionary holder: its private list carries the entry, and the
        // generic store overwrites the claimed key in place.
        let key = scope.root_string_ptr(crate::string::intern_ascii_literal(storage.as_bytes()));
        holder.with_mut_ptr::<ObjectHeader, _>(|holder| {
            key.with_const_ptr::<crate::StringHeader, _>(|key| {
                js_object_set_field_by_name(holder, key, value.get_nanbox_f64())
            })
        });
        return true;
    }
    if !present {
        let slot = holder.with_mut_ptr::<ObjectHeader, _>(|holder| unsafe {
            let keys = crate::object::object_keys(holder);
            if keys.is_null() {
                None
            } else {
                crate::object::keys_find_private_slot_by_bytes(
                    keys,
                    keys.count(),
                    storage.as_bytes(),
                )
            }
        });
        if let Some(slot) = slot {
            let lanes = holder.with_mut_ptr::<ObjectHeader, _>(|holder| unsafe {
                crate::object::field_rep_store::private_field_lanes_target(holder, slot, pred_rep)
            });
            if let Some(lanes) = lanes {
                holder.with_mut_ptr::<ObjectHeader, _>(|holder| unsafe {
                    crate::object::field_rep_store::install_private_field_lanes(holder, slot, lanes)
                });
            }
        }
    }
    true
}

/// Define one public class field with DefineField/CreateDataProperty
/// semantics. In particular, inherited setters are bypassed and Proxy
/// receivers observe `defineProperty`, not `set`.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_field_add(mut receiver: f64, mut key: f64, mut value: f64) -> f64 {
    use crate::object::layout_desc::{DefinedFill, family_define_field};
    match unsafe { family_define_field(receiver, key, value) } {
        DefinedFill::Filled => return family_holder_built(receiver, value),
        DefinedFill::MoveLast { pos, slot } => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let owner = scope.root_nanbox_f64(receiver);
            let name = scope.root_nanbox_f64(key);
            let field = scope.root_nanbox_f64(value);
            let obj = (receiver.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader;
            let filled =
                unsafe { crate::object::shapes::fill_last(obj, pos, slot, value.to_bits()) };
            receiver = owner.get_nanbox_f64();
            value = field.get_nanbox_f64();
            if filled.is_ok() {
                return family_holder_built(receiver, value);
            }
            key = name.get_nanbox_f64();
        }
        DefinedFill::Declined => {}
    }
    if unsafe { class_field_chain::try_define(receiver, key, value) } {
        return value;
    }
    class_field_add_slow(receiver, key, value)
}

/// After a family object's field definition: a family constructor's run
/// proves its stores from the prototype chain's holders
/// (`layout_probe::perry_family_run_admits`), and a declared class's holder
/// is built on its first ordinary lookup, which a `[[Set]]` makes and
/// DefineField never does. Build the receiver's class holder when its word
/// still names the unbuilt surface, once per class, so the next run's chain
/// is readable. Returns `value`, which the build may move.
fn family_holder_built(receiver: f64, value: f64) -> f64 {
    let obj = (receiver.to_bits() & crate::value::POINTER_MASK) as *const crate::ObjectHeader;
    // SAFETY: `family_define_field` admitted `receiver` as a live family object.
    let class_id = unsafe { crate::object::class_registry::member_class_id((*obj).class_id) };
    if crate::object::class_registry::class_holder_word(class_id) != crate::value::TAG_UNDEFINED {
        return value;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    crate::object::class_registry::class_decl_prototype_value(class_id);
    value.get_nanbox_f64()
}

#[inline(never)]
fn class_field_add_slow(receiver: f64, key: f64, value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_f64(value);
    // A class object owns `prototype` without storing it: a static field with
    // that computed key cannot redefine it.
    if crate::object::property_ops::set::key_equals(key.get_nanbox_f64(), b"prototype")
        && crate::object::class_registry::is_class_object_value(receiver.get_nanbox_f64())
    {
        crate::object::object_ops::throw_object_type_error(
            b"Classes may not have a static property named 'prototype'",
        );
    }
    let predecessor = unsafe { class_field_chain::predecessor(receiver.get_nanbox_f64()) };
    let stored = unsafe {
        crate::object::define_own_data::define_own_data_from_shape(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
        )
    }
    .is_some();
    if !stored
        && !class_field_define_fast::try_define_new_class_field(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
        )
        && !crate::proxy::create_data_property(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
        )
    {
        unsafe {
            crate::object::object_ops::throw_definition_rejected(&scope, &receiver, &key);
        }
    }
    if predecessor != LayoutWord(0) {
        unsafe {
            class_field_chain::learn(predecessor, receiver.get_nanbox_f64(), key.get_nanbox_f64());
        }
    }
    value.get_nanbox_f64()
}

/// Brand + kind/op guard for a private member access `obj.#name`. Returns
/// the object the access reads or writes when it is legal (`obj` itself, or
/// for an instance FIELD of a native handle its property bag, which holds the
/// field: [`private_field_access_object`]); otherwise throws a `TypeError`.
///
/// The enclosing `PropertyGet` / `PropertySet` / method-call lowering operates
/// on the returned receiver, so this helper only enforces the two access
/// preconditions the spec attaches to a PrivateReference:
///   1. The receiver must carry the private brand (be an instance of the
///      declaring class). A plain object, or an instance of an unrelated /
///      enclosing class, throws.
///   2. The operation must match the member kind — reading a setter-only
///      accessor, or writing a getter-only accessor or a private method,
///      throws.
///
/// `kind`: 0=field, 1=method, 2=getter-only, 3=setter-only, 4=getter+setter.
/// `op`:   0=read, 1=write (instance); 2=read, 3=write (static).
///
/// For a STATIC private member the brand is identity-based: the receiver must
/// BE the declaring class constructor itself (static private elements are not
/// inherited, so a subclass constructor does not carry them). For an INSTANCE
/// member the receiver must be an instance of the declaring class (or a
/// subclass).
///
/// `declaring_class_id == 0` means codegen could not resolve the declaring
/// class (e.g. an unusual class-expression shape); the guard then degrades to
/// a no-op so it can never reject a legal access.
#[unsafe(no_mangle)]
pub extern "C" fn js_private_guard(
    obj: f64,
    brand_owner: f64,
    declaring_class_id: u32,
    _field_name_ptr: *const u8,
    _field_name_len: u32,
    kind: u32,
    op: u32,
) -> f64 {
    if declaring_class_id == 0 {
        return obj;
    }
    if _field_name_ptr.is_null() || _field_name_len == 0 {
        throw_private_type_error("Invalid private field name");
    }
    let field_name =
        unsafe { std::slice::from_raw_parts(_field_name_ptr, _field_name_len as usize) };
    // The member hint belongs to the compiled frame's access sequence: the
    // mark of this entry point lies just below that frame, so the frame's own
    // landing pad drops a hint whose access a throw skipped.
    private_guard_checked(
        obj,
        brand_owner,
        declaring_class_id,
        field_name,
        PrivateOp { kind, op },
        true,
        crate::exception::frame_mark(),
    )
}

/// The kind of member and what the access does.
struct PrivateOp {
    kind: u32,
    op: u32,
}

/// The body of [`js_private_guard`]. `record_hints == false` performs the same
/// checks and throws but leaves the member-hint stack alone, for a caller that
/// consumes the access itself (`js_private_method_guard`).
fn private_guard_checked(
    obj: f64,
    brand_owner: f64,
    declaring_class_id: u32,
    field_name_bytes: &[u8],
    PrivateOp { kind, op }: PrivateOp,
    record_hints: bool,
    mark: usize,
) -> f64 {
    let is_static = op >= 2;
    let is_write = op & 1 != 0;
    // #10501: settle the common instance access without spelling a marker.
    if !is_static
        && let Some(proof) = private_instance_access_is_proven(
            obj,
            brand_owner,
            declaring_class_id,
            field_name_bytes,
            kind,
        )
    {
        private_guard_record_access(
            declaring_class_id,
            proof.name,
            PrivateAccess {
                kind,
                is_static: false,
                is_write,
                on_constructor: false,
            },
            None,
            record_hints,
            mark,
        );
        return private_field_access_object(obj, kind, is_static);
    }
    // Interning also makes the name independent of the caller's buffer across
    // any allocation below (a first private-name lookup can allocate class
    // metadata). Only a non-UTF-8 spelling, which codegen never emits, keeps
    // the historical owned copy and the empty hint name.
    let interned = intern_private_name(field_name_bytes);
    let owned_name;
    let (_field_name_ptr, _field_name_len) = match interned {
        Some(name) => (name.as_ptr(), name.len() as u32),
        None => {
            owned_name = field_name_bytes.to_vec();
            (owned_name.as_ptr(), owned_name.len() as u32)
        }
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_root = scope.root_nanbox_f64(obj);
    let brand_owner_root = scope.root_nanbox_f64(brand_owner);
    let field_name = interned.unwrap_or("");
    if is_static
        && (crate::proxy_hooks::proxy_is_proxy(obj) != 0
            || !private_static_receiver_is_constructor(obj))
    {
        throw_private_brand_mismatch(
            obj,
            declaring_class_id,
            field_name,
            kind,
            is_static,
            is_write,
        );
    }
    let _owner = PrivateHintBrandScope::new(private_access_owner(brand_owner, declaring_class_id));
    let has_brand = if is_static {
        // Static elements require the exact constructor evaluation.
        private_evaluation_brand_matches(obj, brand_owner, declaring_class_id)
            .unwrap_or_else(|| static_template_brand(obj, declaring_class_id))
    } else {
        // An existing receiver can acquire elements from several evaluations
        // via constructor return overrides. Its installed shape entries decide
        // presence in the lexical namespace; its birth evaluation cannot deny it.
        private_instance_element_is_present(
            obj,
            declaring_class_id,
            _field_name_ptr,
            _field_name_len,
            kind,
        )
    };
    if !has_brand {
        throw_private_brand_mismatch(
            obj,
            declaring_class_id,
            field_name,
            kind,
            is_static,
            is_write,
        );
    }
    if is_static
        && kind == 0
        && !static_private_field_key(declaring_class_id, field_name)
            .is_present(obj_root.get_nanbox_f64())
    {
        throw_private_brand_mismatch(
            obj_root.get_nanbox_f64(),
            declaring_class_id,
            field_name,
            kind,
            true,
            is_write,
        );
    }
    let access_owner = private_access_owner(brand_owner_root.get_nanbox_f64(), declaring_class_id);
    private_guard_record_access(
        declaring_class_id,
        interned.unwrap_or(""),
        PrivateAccess {
            kind,
            is_static,
            is_write,
            on_constructor: private_static_receiver_is_constructor(obj_root.get_nanbox_f64()),
        },
        access_owner,
        record_hints,
        mark,
    );
    private_field_access_object(obj_root.get_nanbox_f64(), kind, is_static)
}

/// The object a legal private access reads or writes by its storage key. An
/// instance field of a native handle (`class X extends http.Agent { #n }`)
/// lives in the handle's property bag ([`handle_private_holder`]), where its
/// definition put it; a by-name access on the handle value itself never
/// reaches that bag. Every other access, and every method or accessor (whose
/// `this` is the receiver), keeps `obj`.
fn private_field_access_object(obj: f64, kind: u32, is_static: bool) -> f64 {
    if kind != 0 || is_static || !JSValue::from_bits(obj.to_bits()).is_handle() {
        return obj;
    }
    match unsafe { handle_private_holder(obj) } {
        Some(bag) => crate::value::js_nanbox_pointer(bag as i64),
        None => obj,
    }
}

/// Throw node's TypeError for a private access whose receiver lacks the
/// element (#11791): a field names the operation, a method or accessor names
/// the class the receiver must be an instance of. Diverges.
fn throw_private_brand_mismatch(
    receiver: f64,
    class_id: u32,
    name: &str,
    kind: u32,
    is_static: bool,
    is_write: bool,
) -> ! {
    let nullish = match receiver.to_bits() {
        crate::value::TAG_NULL => Some("null"),
        crate::value::TAG_UNDEFINED => Some("undefined"),
        _ => None,
    };
    let message = match (nullish, kind, is_write) {
        // A field (or a static field) names itself; an instance method or
        // accessor names its class, as V8 does.
        (Some(what), 0, false) => format!("Cannot read properties of {what} (reading '{name}')"),
        (Some(what), 0, true) => format!("Cannot set properties of {what} (setting '{name}')"),
        (Some(what), _, _) if !is_static => format!(
            "Cannot read properties of {what} (reading '{}')",
            private_class_display_name(class_id)
        ),
        _ => throw_private_receiver_mismatch(class_id, name, kind, is_static, is_write),
    };
    throw_private_type_error(&message)
}

fn throw_private_receiver_mismatch(
    class_id: u32,
    name: &str,
    kind: u32,
    is_static: bool,
    is_write: bool,
) -> ! {
    let message = match (kind, is_write) {
        (0, false) => {
            format!(
                "Cannot read private member {name} from an object whose class did not declare it"
            )
        }
        (0, true) => {
            format!(
                "Cannot write private member {name} to an object whose class did not declare it"
            )
        }
        _ if is_static => format!(
            "Receiver must be class {}",
            private_class_display_name(class_id)
        ),
        _ => format!(
            "Receiver must be an instance of class {}",
            private_class_display_name(class_id)
        ),
    };
    throw_private_type_error(&message)
}

#[cfg(test)]
mod private_evaluation_brand_tests {
    use super::*;

    #[test]
    fn stamping_a_fresh_brand_preserves_instance_shape_and_slots() {
        unsafe {
            const CID: u32 = 62_441;
            let class = crate::object::js_object_alloc(CID, 0);
            crate::object::class_registry::js_object_mark_class(class as i64);
            let class_value = crate::value::js_nanbox_pointer(class as i64);
            assert!(crate::object::class_registry::is_class_object_value(
                class_value
            ));

            let instance = crate::object::js_object_alloc(CID, 2);
            let shape_before = crate::object::shapes::object_layout_stamp(instance);
            let keys_before_view = crate::object::object_keys(instance);
            let keys_before = keys_before_view.arr();
            let slots_before = crate::object::object_live_slot_count(instance);

            stamp_private_evaluation_brand(instance, class_value);

            assert_eq!(
                crate::object::shapes::object_layout_stamp(instance),
                shape_before
            );
            assert_eq!(crate::object::object_keys(instance).arr(), keys_before);
            assert_eq!(
                crate::object::object_live_slot_count(instance),
                slots_before
            );
            assert_eq!(
                private_evaluation_brand(crate::value::js_nanbox_pointer(instance as i64), CID),
                Some(class_value.to_bits())
            );
        }
    }

    /// A frame entered at the template's own class value (a closure cell, not
    /// an evaluation object) names the first evaluation, whose private storage
    /// is the template's: the identity lookup must not read it as an object.
    #[test]
    fn the_templates_own_class_value_names_template_storage() {
        const CID: u32 = 62_442;
        {
            let mut guard = crate::object::REGISTERED_CLASS_IDS.write().unwrap();
            guard
                .get_or_insert_with(crate::fast_hash::new_ptr_hash_set)
                .insert(CID);
        }
        let first = crate::object::class_constructor_ref_value(CID);
        private_lexical_brand_push(first);
        let id = private_storage_evaluation_id(CID, None, None);
        private_lexical_brand_pop();
        assert_eq!(id, PRIVATE_TEMPLATE_EVALUATION_ID);
    }
}

#[cfg(test)]
#[path = "ic_miss/private_evaluation_cache_tests.rs"]
mod private_evaluation_cache_tests;
