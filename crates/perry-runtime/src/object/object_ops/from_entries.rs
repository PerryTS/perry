//! `Object.fromEntries` and its iterable-materialization helpers.
use super::*;

fn throw_from_entries_type_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn throw_from_entries_not_iterable() -> ! {
    throw_from_entries_type_error(b"undefined is not iterable")
}

fn throw_from_entries_non_object_entry() -> ! {
    throw_from_entries_type_error(b"Iterator value is not an entry object")
}

unsafe fn object_from_entries_gc_type(raw_ptr: i64) -> Option<u8> {
    if raw_ptr < crate::gc::GC_HEADER_SIZE as i64 + 0x1000
        || crate::value::addr_class::is_handle_band(raw_ptr as usize)
    {
        return None;
    }
    let addr = raw_ptr as usize;
    if crate::symbol::is_registered_symbol(addr) {
        return None;
    }
    if crate::set::is_registered_set(addr) {
        return Some(crate::gc::GC_TYPE_SET);
    }
    if crate::map::is_registered_map(addr) {
        return Some(crate::gc::GC_TYPE_MAP);
    }
    let ptr = raw_ptr as *const u8;
    if !crate::object::is_valid_obj_ptr(ptr) {
        return None;
    }
    let gc_header = ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    Some((*gc_header).obj_type)
}

unsafe fn object_from_entries_array_ptr(value: f64) -> *mut ArrayHeader {
    let raw = crate::value::js_nanbox_get_pointer(value);
    let gc_type = object_from_entries_gc_type(raw);
    if gc_type != Some(crate::gc_array_type_pat!())
        && gc_type != Some(crate::gc::GC_TYPE_LAZY_ARRAY)
    {
        throw_from_entries_not_iterable();
    }
    raw as *mut ArrayHeader
}

unsafe fn object_from_entries_has_iterator(value: f64, raw: i64, gc_type: Option<u8>) -> bool {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if jv.is_any_string() {
        return true;
    }
    match gc_type {
        Some(crate::gc_array_type_pat!())
        | Some(crate::gc::GC_TYPE_LAZY_ARRAY)
        | Some(crate::gc::GC_TYPE_MAP)
        | Some(crate::gc::GC_TYPE_SET) => return true,
        Some(crate::gc::GC_TYPE_OBJECT) => {
            let obj = raw as *mut ObjectHeader;
            #[cfg(feature = "url-engine")]
            if crate::url_hooks::try_read_as_search_params(obj).is_some() {
                return true;
            }
            if !obj.is_null() && (*obj).class_id == crate::array::ARRAY_ITERATOR_CLASS_ID {
                return true;
            }
        }
        _ => {}
    }

    let iter_sym = crate::symbol::well_known_symbol("iterator");
    if !iter_sym.is_null() {
        let sym_value =
            f64::from_bits(crate::value::JSValue::pointer(iter_sym as *const u8).bits());
        let iter_fn = crate::symbol::js_object_get_symbol_property(value, sym_value);
        let iter_fn_ptr = crate::value::js_nanbox_get_pointer(iter_fn);
        if iter_fn_ptr != 0 && crate::closure::is_closure_ptr(iter_fn_ptr as usize) {
            return true;
        }
    }

    crate::array::has_iterator_next(value)
}

unsafe fn object_from_entries_materialize_entries(entries_value: f64) -> *mut ArrayHeader {
    let jv = crate::value::JSValue::from_bits(entries_value.to_bits());
    if jv.is_null() || jv.is_undefined() || jv.is_bool() || jv.is_number() {
        throw_from_entries_not_iterable();
    }
    if jv.is_bigint() {
        throw_from_entries_not_iterable();
    }

    if jv.is_handle() {
        let symbol = crate::symbol::well_known_symbol("iterator");
        let symbol = crate::value::js_nanbox_pointer(symbol as i64);
        if let Some(method) = crate::symbol::own_symbol_property(entries_value, symbol) {
            let iterator = crate::symbol::iterator_from_method(entries_value, method)
                .unwrap_or_else(|| throw_from_entries_not_iterable());
            return crate::array::js_iterator_to_array(iterator);
        }
    }
    if let Some(entries) = crate::array::entries_array_for_small_handle_value(entries_value) {
        return entries;
    }

    let raw = crate::value::js_nanbox_get_pointer(entries_value);
    let gc_type = object_from_entries_gc_type(raw);

    if !jv.is_any_string() && raw == 0 {
        throw_from_entries_not_iterable();
    }

    if !object_from_entries_has_iterator(entries_value, raw, gc_type) {
        throw_from_entries_not_iterable();
    }

    if gc_type == Some(crate::gc::GC_TYPE_MAP) {
        return crate::map::js_map_entries(raw as *const crate::map::MapHeader);
    }

    // The whole arm exists to serve `URLSearchParams`, so it goes with the
    // feature rather than leaving `obj` bound for a body that isn't compiled.
    #[cfg(feature = "url-engine")]
    if gc_type == Some(crate::gc::GC_TYPE_OBJECT) {
        let obj = raw as *mut ObjectHeader;
        if crate::url_hooks::try_read_as_search_params(obj).is_some() {
            let boxed = crate::url_hooks::url_search_params_entries_arr(obj);
            return object_from_entries_array_ptr(boxed);
        }
    }

    let boxed = crate::array::js_for_of_to_array(entries_value);
    object_from_entries_array_ptr(boxed)
}

unsafe fn object_from_entries_entry_values(entry_val: f64) -> (f64, f64) {
    let jv = crate::value::JSValue::from_bits(entry_val.to_bits());
    if jv.is_null()
        || jv.is_undefined()
        || jv.is_bool()
        || jv.is_number()
        || jv.is_any_string()
        || jv.is_bigint()
    {
        throw_from_entries_non_object_entry();
    }

    let raw = crate::value::js_nanbox_get_pointer(entry_val);
    let gc_type = object_from_entries_gc_type(raw);
    if raw == 0 {
        throw_from_entries_non_object_entry();
    }

    if gc_type == Some(crate::gc_array_type_pat!())
        || gc_type == Some(crate::gc::GC_TYPE_LAZY_ARRAY)
    {
        let arr = raw as *const ArrayHeader;
        return (
            crate::array::js_array_get_f64(arr, 0),
            crate::array::js_array_get_f64(arr, 1),
        );
    }

    let obj = raw as *const ObjectHeader;
    if obj.is_null() {
        throw_from_entries_non_object_entry();
    }
    let key0 = crate::string::js_string_from_bytes(b"0".as_ptr(), 1);
    let key1 = crate::string::js_string_from_bytes(b"1".as_ptr(), 1);
    (
        js_object_get_field_by_name_f64(obj, key0),
        js_object_get_field_by_name_f64(obj, key1),
    )
}

/// Object.fromEntries(entries) — build an object from iterable [key, value] entries.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_from_entries(entries_value: f64) -> f64 {
    unsafe {
        let arr_ptr = object_from_entries_materialize_entries(entries_value);
        let length = crate::array::js_array_length(arr_ptr) as usize;

        // #6943: the entry key coercion (ToPropertyKey) allocates for every
        // non-heap-string shape and runs a user `toString` / `valueOf` for an
        // object key, so it can trigger a GC that **evacuates**. The result
        // object (the receiver), `val_val` (the value being written INTO it)
        // and `arr_ptr` (the entry source re-read every iteration) were all raw
        // Rust locals across the call — a stale receiver drops the write on a
        // forwarding stub and a stale value plants a dangling pointer inside a
        // live object. The per-entry handle is allocated once and rewritten per
        // iteration so a long entry list doesn't grow the handle stack.
        //
        // `arr_ptr` is rooted BEFORE the result allocation: `js_object_alloc`
        // is itself GC-capable, so rooting the entry array after it would root
        // an already-stale pointer.
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr_handle = scope.root_raw_mut_ptr(arr_ptr as *mut crate::array::ArrayHeader);

        // Allocate empty object — class_id 0 = generic object
        let obj_handle = scope.root_raw_mut_ptr(js_object_alloc(0, length as u32));
        if obj_handle.get_raw_mut_ptr::<ObjectHeader>().is_null() {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        let val_handle = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
        for i in 0..length {
            let entry_val = crate::array::js_array_get_f64(
                arr_handle.get_raw_const_ptr::<crate::array::ArrayHeader>(),
                i as u32,
            );
            let (key_val, val_val) = object_from_entries_entry_values(entry_val);
            val_handle.set_nanbox_f64(val_val);
            // ECMA-262 20.1.2.7: each entry is CreateDataPropertyOnObject
            // (ToPropertyKey, then CreateDataPropertyOrThrow), never [[Set]]:
            // a `"__proto__"` key is an own data property and leaves the
            // result's [[Prototype]] alone, a symbol key stays a symbol, and an
            // `Object.prototype` accessor for the key does not run. That is the
            // computed-key definition of an object literal.
            crate::object::js_object_literal_set_computed(
                crate::value::js_nanbox_pointer(
                    obj_handle.get_raw_mut_ptr::<ObjectHeader>() as i64,
                ),
                key_val,
                val_handle.get_nanbox_f64(),
            );
        }

        crate::value::js_nanbox_pointer(obj_handle.get_raw_mut_ptr::<ObjectHeader>() as i64)
    }
}
