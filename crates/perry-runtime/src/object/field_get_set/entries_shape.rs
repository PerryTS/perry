//! `Object.entries` over the shape alone.
//!
//! Split out of `enumeration.rs` to keep it under the 2000-line size gate.

use super::enumeration::*;
use super::*;

/// [`js_object_entries`] over the shape alone.
pub(super) fn js_object_entries_shape(obj: *const ObjectHeader) -> *mut ArrayHeader {
    // #8149: a registered BUFFER receiver — node `Buffer`, `Uint8Array`,
    // `ArrayBuffer`, `SharedArrayBuffer` or `DataView`. Asked FIRST, above the
    // `is_valid_obj_ptr` guard: a `BufferHeader` is not an `ObjectHeader`, and
    // the generic walk below reads its payload bytes as `keys_array` — `[]`
    // when they are zero, SIGBUS in `js_array_length` when they are not.
    // See `registered_buffer_own_keys`.
    if let Some(result) = registered_buffer_enum(strip_nanbox_addr(obj), MapSetEnum::Entries) {
        return result;
    }
    let stripped = {
        let bits = obj as u64;
        let top16 = bits >> 48;
        if top16 == 0x7FFD || top16 >= 0x7FF8 {
            (bits & 0x0000_FFFF_FFFF_FFFF) as *const ObjectHeader
        } else {
            obj
        }
    };
    // Map/Set receiver → no own enumerable properties; see the matching
    // guard in `js_object_keys` for the rationale.
    if crate::map::is_registered_map(stripped as usize)
        || crate::set::is_registered_set(stripped as usize)
    {
        return map_set_exotic_enum(stripped, MapSetEnum::Entries);
    }
    if let Some(addr) =
        crate::typedarray_props::typed_array_addr_from_value(f64::from_bits(obj as u64))
    {
        return unsafe {
            crate::typedarray_props::typed_array_own_enumerable_entries(
                addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
            )
        };
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(stripped as usize).is_some() {
        return unsafe {
            crate::typedarray_props::typed_array_own_enumerable_entries(
                stripped as *const crate::typedarray_hook_slots::TypedArrayHeader,
            )
        };
    }
    // Arrays: emit [index, value] pairs for present elements, then named props.
    // `js_object_entries` has no `ArrayHeader` layout, so the generic object
    // path below would read an array's body as object fields and crash; handle
    // arrays explicitly (mirrors the `js_object_keys` / `js_object_values`
    // array branches).
    if !stripped.is_null() && (stripped as usize) >= crate::gc::GC_HEADER_SIZE + 0x1000 {
        unsafe {
            let gc_header = (stripped as *const u8).sub(crate::gc::GC_HEADER_SIZE)
                as *const crate::gc::GcHeader;
            if crate::gc_type_is_array!((*gc_header).obj_type) {
                let arr = crate::array::clean_arr_ptr(stripped as *const crate::array::ArrayHeader);
                return array_own_enumerable(arr, ArrayEnum::Entries);
            }
        }
    }
    if obj.is_null() || !is_valid_obj_ptr(obj as *const u8) {
        // Issue #893 lineage: chalk's `Object.entries(ansiStyles)` passed a
        // value whose unboxed low-48 bits weren't a real heap pointer
        // (cross-module import where the default-export wrapper hasn't
        // finished initializing). Pre-fix the `crate::object::object_keys_array(obj)` deref
        // SIGSEGV'd at 0x14; now we return an empty array so the user's
        // `for (const [k, v] of Object.entries(undefined)) {}` no-ops the
        // way the spec's "abstract conversion to object" path would for
        // an unrecognized receiver. Real JS throws TypeError here; we
        // prefer the empty-array fallback because Perry doesn't have a
        // clean "throw at codegen-call boundaries" path for these
        // pointer-typed entry points and a segfault is strictly worse
        // for the caller.
        return crate::array::js_array_alloc(0);
    }
    unsafe {
        if let Some(result) = super::super::string_wrapper::enumerate(
            obj,
            super::super::string_wrapper::Enumeration::Entries,
        ) {
            return result;
        }
        if (*obj).class_id == NATIVE_MODULE_CLASS_ID {
            if let Some(result) = native_module_enum(obj, MapSetEnum::Entries) {
                return result;
            }
        }
        let keys_view = crate::object::object_keys(obj);
        let keys = keys_view.arr();
        // Iterate up to keys_len (the logical property count), not
        // field_count. Parser-built and dict-built objects with ≥9
        // fields cap field_count at the inline alloc_limit (8) and
        // store overflow values in OVERFLOW_FIELDS — for those,
        // field_count under-counts the actual property count by N-8.
        // Without this fix, `Object.entries(obj)` on a 50-key dict
        // returned only the first 8 entries (silent data loss).
        // Mirrors the same fix in `js_object_keys` and the
        // `actual_fields = keys_len` line in `json.rs::stringify_object`.
        let count = if !keys.is_null() {
            keys_view.count() as usize
        } else {
            crate::object::object_live_slot_count(obj) as usize
        };
        own_enumerable_by_key_words(obj, count, true)
    }
}

/// The generic EnumerableOwnProperties of `Object.entries` (`pairs`) and
/// `Object.values` over an object's own key list (`count` = its logical key
/// count), for the receivers the structural fronts do not prove (a table, a
/// non-enumerable, optional or attributed key, an own accessor, a refused
/// class instance).
///
/// Spec: the own key list is determined ONCE up front, then `[[Get]]` runs per
/// key. A getter that adds, removes or hides a future key must not change the
/// set reported (test262 entries/getter-adding-key, getter-removing-future-key,
/// getter-making-future-key-nonenumerable), so each key is re-checked at read
/// time: still own ([`own_key_present`]) and still enumerable
/// ([`descriptor_marks_non_enumerable`]).
///
/// The snapshot is the key list's own key WORDS (PCL3 #8 ENUM-E), copied into
/// one fresh GC array rooted here with the receiver and the result: a key
/// string is used as the lookup key and as the pair's key as it is, never
/// copied to bytes and re-allocated. Only a short-string word is materialised
/// (the by-name reads take a `StringHeader`). Symbols are skipped. A key a
/// getter deletes stays alive in the snapshot; one it adds is not visited.
///
/// # Safety
/// `obj` is a live ordinary object (validated by the caller).
pub(super) unsafe fn own_enumerable_by_key_words(
    obj: *const ObjectHeader,
    count: usize,
    pairs: bool,
) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_const_ptr(obj);
    let obj = || obj_h.with_const_ptr::<ObjectHeader, _>(|o| o);
    let result_h = scope.root_raw_mut_ptr(crate::array::js_array_alloc(count as u32));
    // The snapshot's birth comes before the key list is read: the fill below
    // allocates nothing, so the view, the order and the hidden-key answers
    // stay current. A young birth that cannot collect is filled in place (no
    // barrier, as `values_young`); a refused one takes the collecting birth
    // and the push.
    let young = crate::array::js_array_try_alloc_tag_scanned_unfilled(count as u32);
    let snapshot_h = scope.root_raw_mut_ptr(if young.is_null() {
        crate::array::js_array_alloc(count as u32)
    } else {
        young
    });
    {
        let obj = obj();
        let keys_view = crate::object::object_keys(obj);
        let keys = keys_view.arr();
        // #2438: OrdinaryOwnPropertyKeys order (array-index keys first,
        // ascending; then string keys in insertion order).
        let order = ecma_own_key_order(keys_view);
        // The shape answers for every key at once: an own key is hidden only
        // when the receiver is a class instance or its shape has a private
        // entry (#11791), and no key of this snapshot becomes one.
        let hide_private = own_keys_may_hide(obj);
        let mut snapshot: *mut ArrayHeader = snapshot_h.with_mut_ptr(|p| p);
        let mut taken = 0u32;
        for j in 0..count {
            let i = match &order {
                Some(ord) => ord[j],
                None => j as u32,
            };
            if keys.is_null() || i >= keys_view.count() {
                continue;
            }
            let key_val = keys_view.get(i);
            if hide_private && own_slot_hidden(obj, i, key_val) {
                continue;
            }
            if !key_val.is_string() && !key_val.is_short_string() {
                continue;
            }
            if young.is_null() {
                // Within the birth's capacity: no allocation.
                snapshot =
                    crate::array::js_array_push_f64(snapshot, f64::from_bits(key_val.bits()));
            } else {
                // GC_STORE_AUDIT(INIT): young snapshot before its length is
                // published.
                crate::array::array_elements_ptr(snapshot)
                    .add(taken as usize)
                    .write(key_val.bits());
                taken += 1;
            }
        }
        if !young.is_null() {
            (*snapshot).length = taken;
            crate::array::fill_capacity_with_holes_from(snapshot, taken);
        }
        snapshot_h.set_raw_mut_ptr(snapshot);
    }
    let taken = snapshot_h.with_mut_ptr(|p: *mut ArrayHeader| (*p).length);
    // The current key, rooted across the reads and the pair birth.
    let key_h = scope.root_nanbox_f64(0.0);
    let key = || {
        crate::value::js_nanbox_get_pointer(key_h.get_nanbox_f64()) as *const crate::StringHeader
    };
    for idx in 0..taken {
        let word = snapshot_h.with_mut_ptr(|p: *mut ArrayHeader| {
            JSValue::from_bits(
                *(crate::array::array_elements_ptr(p) as *const u64).add(idx as usize),
            )
        });
        let key_str = if word.is_string() {
            word.as_string_ptr()
        } else {
            let mut key_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            match crate::string::js_string_key_bytes(word, &mut key_buf) {
                Some(bytes) => {
                    crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
                }
                None => continue,
            }
        };
        if key_str.is_null() {
            continue;
        }
        key_h.set_nanbox_f64(crate::value::nanbox_string_key(key_str));
        if !super::super::own_key_present(obj() as *mut ObjectHeader, key()) {
            continue;
        }
        if descriptor_marks_non_enumerable(obj(), JSValue::string_ptr(key() as *mut _)) {
            continue;
        }
        // The name-keyed `[[Get]]` fires an own accessor's getter (test262
        // entries/getter-adding-key expects the getter's "B").
        let value = js_object_get_field_by_name(obj(), key());
        let word = if pairs {
            pair_of(key_h.get_nanbox_f64(), value)
        } else {
            f64::from_bits(value.bits())
        };
        let grown = result_h
            .with_mut_ptr(|out: *mut ArrayHeader| crate::array::js_array_push_f64(out, word));
        result_h.set_raw_mut_ptr(grown);
    }
    result_h.with_mut_ptr(|p| p)
}

/// A fresh `[key, value]` pair, NaN-boxed: a young birth that cannot collect,
/// written in place; a refused one roots both words across the collecting
/// birth.
#[inline]
unsafe fn pair_of(key: f64, value: JSValue) -> f64 {
    let pair = crate::array::js_array_try_alloc_tag_scanned_unfilled(2);
    if !pair.is_null() {
        let pd = crate::array::array_elements_ptr(pair);
        // GC_STORE_AUDIT(INIT): young pair before its length is published.
        pd.write(key.to_bits());
        pd.add(1).write(value.bits());
        (*pair).length = 2;
        crate::array::fill_capacity_with_holes_from(pair, 2);
        return crate::value::js_nanbox_pointer(pair as i64);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let key_h = scope.root_nanbox_f64(key);
    let value_h = scope.root_nanbox_f64(f64::from_bits(value.bits()));
    let pair = crate::array::js_array_alloc(2);
    let pair = crate::array::js_array_push_f64(pair, key_h.get_nanbox_f64());
    let pair = crate::array::js_array_push_f64(pair, value_h.get_nanbox_f64());
    crate::value::js_nanbox_pointer(pair as i64)
}

/// What [`array_own_enumerable`] collects of each own enumerable property.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ArrayEnum {
    Keys,
    Values,
    Entries,
}

/// `Object.keys` / `Object.values` / `Object.entries` of a plain Array:
/// EnumerableOwnProperties in OrdinaryOwnPropertyKeys order. The present index
/// elements ascending (the store's, then the far ones a sparse Array keeps in
/// its named layout), then the enumerable named keys in insertion order; each
/// value by `Get`. No slot past the store is read, and the length of the Array
/// does not limit the answer. Whether a key is enumerable is asked when the
/// loop reaches it, because an earlier getter may have changed it. The
/// receiver, the result and each pair under construction are rooted: a getter
/// and every allocation here can collect.
///
/// # Safety
/// `arr` is a live, forwarding-resolved plain Array.
pub(super) unsafe fn array_own_enumerable(
    arr: *const crate::array::ArrayHeader,
    mode: ArrayEnum,
) -> *mut crate::array::ArrayHeader {
    use crate::array::{clean_arr_ptr, ArrayHeader};
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_raw_const_ptr(arr);
    let result = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    let dense = (*arr).length.min((*arr).capacity);
    let (mut far, named): (Vec<String>, Vec<String>) =
        crate::array::array_named_property_enumeration_names(arr, true, dense)
            .into_iter()
            .partition(|name| crate::object::canonical_array_index(name).is_some());
    crate::cold_sort::sort_by_dyn(&mut far, &mut |a, b| {
        crate::object::canonical_array_index(a).cmp(&crate::object::canonical_array_index(b))
    });
    let push = |value: f64| {
        let grown = result.with_mut_ptr(|out| crate::array::js_array_push_f64(out, value));
        result.set_raw_mut_ptr(grown);
    };
    let emit = |key: &str, value: f64| {
        if mode == ArrayEnum::Values {
            push(value);
            return;
        }
        if mode == ArrayEnum::Keys {
            let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
            push(f64::from_bits(JSValue::string_ptr(key).bits()));
            return;
        }
        // One scope per pair: the handles of a pair die with it.
        let pair_scope = crate::gc::RuntimeHandleScope::new();
        let value_h = pair_scope.root_nanbox_f64(value);
        let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
        let key_h = pair_scope.root_nanbox_f64(f64::from_bits(JSValue::string_ptr(key).bits()));
        let pair = crate::array::js_array_alloc(2);
        let pair = crate::array::js_array_push_f64(pair, key_h.get_nanbox_f64());
        let pair = crate::array::js_array_push_f64(pair, value_h.get_nanbox_f64());
        push(crate::value::js_nanbox_pointer(pair as i64));
    };
    let hidden = |live: *const ArrayHeader, key: &str| {
        super::super::get_property_attrs(live as usize, key).is_some_and(|a| !a.enumerable())
    };
    // Asked once: the answer can cost a walk over the named keys. Without
    // element attributes no element is an accessor, so no code runs here that
    // could add one.
    let with_attributes = source.with_const_ptr::<ArrayHeader, _>(|source_ptr| {
        crate::array::array_has_element_descriptors(source_ptr)
    });
    let mut index = 0u32;
    loop {
        let live = source.with_const_ptr::<ArrayHeader, _>(|source_ptr| clean_arr_ptr(source_ptr));
        if index >= dense.min((*live).length).min((*live).capacity) {
            break;
        }
        let slot = *(crate::array::array_elements_ptr(live) as *const u64).add(index as usize);
        // A slot holds an element whatever its attributes are; those are with
        // its key in the named layout.
        let key = index.to_string();
        if slot != crate::value::TAG_HOLE && !(with_attributes && hidden(live, &key)) {
            // `Get` only when the value is wanted: a getter runs for
            // values / entries, never for keys.
            let value = if with_attributes
                && mode != ArrayEnum::Keys
                && super::super::get_accessor_descriptor(live as usize, &key).is_some()
            {
                f64::from_bits(crate::array::js_array_get(live, index).bits())
            } else {
                f64::from_bits(slot)
            };
            emit(&key, value);
        }
        index += 1;
    }
    for name in far.iter().chain(named.iter()) {
        let live = source.with_const_ptr::<ArrayHeader, _>(|source_ptr| clean_arr_ptr(source_ptr));
        if hidden(live, name) {
            continue;
        }
        if let Some(value) = crate::array::array_named_property_get_by_name(live, name) {
            emit(name, value);
        } else if mode == ArrayEnum::Keys && crate::object::canonical_array_index(name).is_none() {
            emit(name, 0.0);
        }
    }
    result.with_mut_ptr::<ArrayHeader, _>(|result_ptr| result_ptr)
}
