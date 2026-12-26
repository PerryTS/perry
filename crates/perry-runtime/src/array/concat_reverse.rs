//! concat / reverse / fill.
use super::*;
use crate::JSValue;

fn fill_to_length(value: f64) -> i64 {
    // `ToLength` clamps to 2^53-1 (NOT u32::MAX — an array-like with
    // `length: Number.MAX_SAFE_INTEGER` must keep its near-limit indices
    // addressable; test262 fill/length-near-integer-limit).
    const MAX_LENGTH: f64 = 9_007_199_254_740_991.0;
    // Real ToNumber: fires `valueOf` on an object-valued length and throws
    // TypeError for Symbol/BigInt (fill/return-abrupt-from-this-length*).
    let number = crate::builtins::js_number_coerce(value);
    if number.is_nan() || number <= 0.0 {
        0
    } else if !number.is_finite() || number > MAX_LENGTH {
        MAX_LENGTH as i64
    } else {
        number as i64
    }
}

fn throw_fill_nullish_receiver() -> ! {
    crate::collection_iter::throw_type_error("Cannot convert undefined or null to object")
}

/// Append all elements from source array to destination array
/// Returns the (possibly reallocated) destination array pointer
#[unsafe(no_mangle)]
pub extern "C" fn js_array_concat(
    dest: *mut ArrayHeader,
    src: *const ArrayHeader,
) -> *mut ArrayHeader {
    let src = clean_arr_ptr(src);
    if src.is_null() {
        return dest;
    }
    // Detect non-array sources: Sets register themselves in
    // SET_REGISTRY; convert to array first so spread-into-array
    // `[...new Set(...)]` reads the right elements instead of the
    // SetHeader's raw memory.
    // One allocation-proven header read names the source's kind; an array
    // (the common source) never asks the collection brands.
    let kind = unsafe { crate::value::addr_class::try_read_tracked_gc_header(src as usize) }
        .map(|header| unsafe { header.as_ref().obj_type });
    if kind == Some(crate::gc::GC_TYPE_SET) && crate::set::is_registered_set(src as usize) {
        let arr = crate::set::js_set_to_array(src as *const crate::set::SetHeader);
        return js_array_concat(dest, arr);
    }
    // Same treatment for Maps — `[...map]` materializes [key, value]
    // pair Arrays. Without this branch, the loop below reads the
    // MapHeader's `size` field as `length` and pulls keys/values out of
    // the wrong offsets, producing garbage f64s (issue #540). The
    // companion `Array.from(map)` path goes through `js_array_clone`
    // which already has the matching Map arm.
    if kind == Some(crate::gc::GC_TYPE_MAP) && crate::map::is_registered_map(src as usize) {
        let arr = crate::map::js_map_entries(src as *const crate::map::MapHeader);
        return js_array_concat(dest, arr);
    }
    // Issue #578: typed-array source — materialize through the per-kind
    // accessor so `[...new Uint8Array([1,2,3])]` and `arr.concat(typedArr)`
    // see the byte values, not the byte buffer reinterpreted as f64.
    if crate::typedarray_hook_slots::lookup_typed_array_kind(src as usize).is_some() {
        let arr = crate::typedarray_hook_slots::typed_array_to_array(
            src as *const crate::typedarray_hook_slots::TypedArrayHeader,
        );
        return js_array_concat(dest, arr);
    }
    // Uint8Array (legacy Buffer-backed) source — materialize byte values.
    if crate::buffer::is_registered_buffer(src as usize) {
        let arr = crate::buffer::buffer_to_array(src as *const crate::buffer::BufferHeader);
        return js_array_concat(dest, arr);
    }
    unsafe {
        let src_len = (*src).length;
        if src_len == 0 {
            return dest;
        }

        let dest_resolved = clean_arr_ptr_mut(dest);

        // `a.push(...a)` reads the original prefix while growing the same
        // array. Re-resolve the rooted source for every read because a push
        // can replace the backing allocation and leave `src` as a forwarding
        // stub. The captured `src_len` keeps the newly appended suffix out of
        // the iteration, matching spread's pre-call argument materialization.
        if !dest_resolved.is_null() && std::ptr::eq(dest_resolved, src) {
            let scope = crate::gc::RuntimeHandleScope::new();
            let source_handle = scope.root_raw_const_ptr(src);
            let mut result = dest_resolved;
            for i in 0..src_len as usize {
                // Scope the source address to the non-allocating element read;
                // the push below can move it, so nothing outside holds it.
                let Some(source_value) =
                    source_handle.with_const_ptr(|source: *const ArrayHeader| {
                        let source = clean_arr_ptr(source);
                        if source.is_null() {
                            return None;
                        }
                        let source_elements =
                            crate::array::array_elements_ptr(source) as *const f64;
                        Some(*source_elements.add(i))
                    })
                else {
                    break;
                };
                let value = if source_value.to_bits() == crate::value::TAG_HOLE {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                } else {
                    source_value
                };
                result = js_array_push_f64(result, value);
            }
            return result;
        }

        // A statically array-shaped receiver can still be a Proxy or an
        // object-backed Array subclass. Preserve the public push dispatch for
        // those receivers so setters/traps and subclass storage remain live.
        if dest_resolved.is_null() {
            let scope = crate::gc::RuntimeHandleScope::new();
            let source_handle = scope.root_raw_const_ptr(src);
            let mut result = if dest.is_null() {
                js_array_alloc(src_len)
            } else {
                dest
            };
            for i in 0..src_len as usize {
                // Scope the source address to the non-allocating element read;
                // the push below can move it, so nothing outside holds it.
                let Some(source_value) =
                    source_handle.with_const_ptr(|source: *const ArrayHeader| {
                        let source = clean_arr_ptr(source);
                        if source.is_null() {
                            return None;
                        }
                        let source_elements =
                            crate::array::array_elements_ptr(source) as *const f64;
                        Some(*source_elements.add(i))
                    })
                else {
                    break;
                };
                let value = if source_value.to_bits() == crate::value::TAG_HOLE {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                } else {
                    source_value
                };
                result = js_array_push_f64(result, value);
            }
            return result;
        }

        if src_len >= (*dest_resolved).length
            && src_len <= (*src).capacity
            && kind == Some(crate::gc::GC_TYPE_ARRAY)
            && let Some(result) = append_dense_bulk(dest_resolved, src)
        {
            return result;
        }

        // Grow once, then publish only the newly appended slots through the
        // ordinary array store protocol. The destination's existing layout
        // and remembered-set coverage survive `js_array_grow`; rebuilding the
        // layout from slot zero after every fixed-size append made repeated
        // `push(...chunk)` scan the complete accumulated prefix and therefore
        // grow quadratically. Advancing `length` one slot at a time keeps the
        // all-pointer and homogeneous-element append proofs exact, while each
        // new edge receives its layout note and write barrier.
        let scope = crate::gc::RuntimeHandleScope::new();
        let source_handle = scope.root_raw_const_ptr(src);
        let dest_handle = scope.root_raw_mut_ptr(dest_resolved);
        let dest_len = (*dest_resolved).length;
        let dest_capacity = (*dest_resolved).capacity;
        let new_len = dest_len + src_len;
        // The grow allocates, so the source address is taken from its rooted
        // slot afterwards; the destination address is `js_array_grow`'s own
        // return, which is already the post-grow location.
        let (result, source) = source_handle.across_const::<ArrayHeader, _>(|| {
            dest_handle.with_mut_ptr(|dest: *mut ArrayHeader| {
                if new_len > dest_capacity {
                    js_array_grow(dest, new_len)
                } else {
                    dest
                }
            })
        });
        let source = clean_arr_ptr(source);
        if source.is_null() || result.is_null() {
            return result;
        }
        let source_elements = crate::array::array_elements_ptr(source) as *const f64;
        for i in 0..src_len as usize {
            let source_value = *source_elements.add(i);
            // Array iteration observes a hole as `undefined`; the internal
            // TAG_HOLE sentinel must not escape into the destination.
            let value = if source_value.to_bits() == crate::value::TAG_HOLE {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            } else {
                source_value
            };
            let index = (*result).length as usize;
            // GC_STORE_AUDIT(BARRIERED): note_array_slot records layout and
            // emits the write barrier before the slot becomes reachable.
            note_array_slot(result, index, value.to_bits());
            (*result).length += 1;
        }
        result
    }
}

/// Copy the whole of `src` behind `dest` and rebuild the metadata once. The
/// rebuild reads every slot of the result, so the caller admits only a source at
/// least as long as the destination: many short appends stay linear.
///
/// `None` with nothing changed for a destination that is not a plain extensible
/// Array without named properties.
///
/// # Safety
/// `dest` and `src` are distinct forwarding-resolved arrays, and every slot
/// below `src`'s length is inside its allocation.
unsafe fn append_dense_bulk(
    dest: *mut ArrayHeader,
    src: *const ArrayHeader,
) -> Option<*mut ArrayHeader> {
    let header = super::header::array_gc_header(dest)?;
    let integrity =
        crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND;
    if crate::gc_type_is_not_array!((*header).obj_type)
        || (*header)._reserved & integrity != 0
        || !(*dest).named.is_null()
    {
        return None;
    }
    let dest_len = (*dest).length;
    let src_len = (*src).length;
    let new_len = dest_len.checked_add(src_len)?;
    // The grow can collect and move the source; `js_array_grow` roots and
    // returns the destination itself.
    let scope = crate::gc::RuntimeHandleScope::new();
    let source_handle = scope.root_raw_const_ptr(src);
    let (dest, src) = source_handle.across_const::<ArrayHeader, _>(|| {
        if new_len > (*dest).capacity {
            js_array_grow(dest, new_len)
        } else {
            dest
        }
    });
    let src = clean_arr_ptr(src);
    if src.is_null() || dest.is_null() {
        return Some(dest);
    }
    let out = crate::array::array_elements_ptr(dest).add(dest_len as usize);
    // GC_STORE_AUDIT(BARRIERED): bulk copy, followed by the layout/barrier rebuild below.
    std::ptr::copy_nonoverlapping(crate::array::array_elements_ptr(src), out, src_len as usize);
    // Spread reads a hole as `undefined`; `[0, ek_prefix)` holds none.
    for i in (*src).ek_prefix.min(src_len) as usize..src_len as usize {
        if *out.add(i) == crate::value::TAG_HOLE {
            // GC_STORE_AUDIT(POINTER_FREE): an immediate replaces the hole word.
            *out.add(i) = crate::value::TAG_UNDEFINED;
        }
    }
    (*dest).length = new_len;
    crate::array::rebuild_array_layout(dest);
    Some(dest)
}

/// JS-semantic `Array.prototype.concat`: returns a NEW array with the
/// elements of both `arr` and `other`. Neither input is mutated. This is
/// what users get when they call `a.concat(b)`. `js_array_concat` above
/// mutates its first argument and is reserved for the internal
/// push-spread desugaring path.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_concat_new(
    arr: *const ArrayHeader,
    other: *const ArrayHeader,
) -> *mut ArrayHeader {
    let a = clean_arr_ptr(arr);
    let b = clean_arr_ptr(other);
    unsafe {
        let a_len = if a.is_null() { 0 } else { (*a).length };
        let b_len = if b.is_null() { 0 } else { (*b).length };
        let total = a_len + b_len;

        let mut result = js_array_alloc(total);
        if !a.is_null() && a_len > 0 {
            let src = crate::array::array_elements_ptr(a as *const ArrayHeader) as *const f64;
            for i in 0..a_len as usize {
                result = js_array_push_f64(result, *src.add(i));
            }
        }
        if !b.is_null() && b_len > 0 {
            let src = crate::array::array_elements_ptr(b as *const ArrayHeader) as *const f64;
            for i in 0..b_len as usize {
                result = js_array_push_f64(result, *src.add(i));
            }
        }
        result
    }
}

/// `Array.prototype.reverse` — reverses in place and returns the same pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_reverse(arr: *mut ArrayHeader) -> *mut ArrayHeader {
    // Borrowed array-like receiver (`obj.reverse = Array.prototype.reverse;
    // obj.reverse()`): the thunk hands this dense helper the plain object
    // pointer. `js_array_reverse_value` already implements the spec-generic
    // (live `Get`/`Set`/`Delete`) reversal, so delegate and return the original
    // pointer (reverse returns its receiver).
    if crate::array::plain_object_value(arr).is_some() {
        let recv = f64::from_bits(crate::value::JSValue::pointer(arr as *const u8).bits());
        // Accessors on the receiver may collect: return it from its root (#15217).
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_raw_mut_ptr(arr);
        let (_, arr) = receiver.across_mut(|| crate::array::js_array_reverse_value(recv));
        return arr;
    }
    // #3148/#2879: TypedArray receiver — reverse over element-typed storage.
    // Pre-clean for the reason `typed_array_receiver` documents.
    if let Some(ta) = typed_array_receiver(arr) {
        return crate::typedarray_hook_slots::js_typed_array_reverse(ta) as *mut ArrayHeader;
    }
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return arr;
    }
    unsafe {
        let len = (*arr).length as usize;
        if len <= 1 {
            return arr;
        }
        // A frozen, sealed or non-extensible Array, or a read-only `length`:
        // the spec steps (`generic_object::restricted_array_value`).
        if let Some(recv) = crate::array::restricted_array_value(arr) {
            // Accessors on the receiver may collect: return it from its root (#15217).
            let scope = crate::gc::RuntimeHandleScope::new();
            let receiver = scope.root_raw_mut_ptr(arr);
            let (_, arr) = receiver.across_mut(|| crate::array::generic_object_reverse(recv));
            return arr;
        }
        // A raw slot swap is only equivalent to Reverse when every index is
        // an ordinary dense own property. Holes can expose inherited
        // Array.prototype indices, and accessors may delete later indices
        // while Reverse is still observing them. Run the spec operation order
        // for those rare shapes; ordinary arrays retain the allocation-free
        // dense loop below.
        if crate::array::array_iteration_is_exotic(arr) {
            return reverse_array_spec_path(arr);
        }
        let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
        let mut i = 0usize;
        let mut j = len - 1;
        while i < j {
            let tmp = *elements.add(i);
            // GC_STORE_AUDIT(BARRIERED): reverse slot swap is followed by layout/barrier rebuild.
            *elements.add(i) = *elements.add(j);
            *elements.add(j) = tmp;
            i += 1;
            j -= 1;
        }
        // EK §3.1 `reverse`: a fully dense array stays dense; otherwise the
        // suffix holes move to the front.
        if (*arr).ek_prefix as usize != len {
            crate::array::ek_lower_prefix(arr, 0);
        }
        crate::array::ek_debug_verify(arr);
        rebuild_array_layout(arr);
        arr
    }
}

/// ECMA-262 Array.prototype.reverse for an exotic real-array receiver.
///
/// Each pair is observed in the specified order: Has/Get lower, then Has/Get
/// upper, followed by the corresponding Set/Delete operations. In particular,
/// a lower getter is allowed to truncate the array before the upper presence
/// check. The receiver and both read values stay rooted across every observable
/// operation because an accessor can allocate and move them.
unsafe fn reverse_array_spec_path(arr: *mut ArrayHeader) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let lower_value = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    let upper_value = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    let len = (*arr).length;

    let mut lower = 0u32;
    while lower < len / 2 {
        let upper = len - lower - 1;

        let lower_exists = arr_handle.with_mut_ptr::<ArrayHeader, _>(|current| {
            crate::array::array_spec_has_index(current, lower)
        });
        if lower_exists {
            let (value, _) = arr_handle.across_mut::<ArrayHeader, _>(|| {
                arr_handle.with_mut_ptr(|current| crate::array::array_spec_get(current, lower))
            });
            lower_value.set_nanbox_f64(value);
        }

        let upper_exists = arr_handle.with_mut_ptr::<ArrayHeader, _>(|current| {
            crate::array::array_spec_has_index(current, upper)
        });
        if upper_exists {
            let (value, _) = arr_handle.across_mut::<ArrayHeader, _>(|| {
                arr_handle.with_mut_ptr(|current| crate::array::array_spec_get(current, upper))
            });
            upper_value.set_nanbox_f64(value);
        }

        match (lower_exists, upper_exists) {
            (true, true) => {
                reverse_array_spec_set(&arr_handle, lower, &upper_value);
                reverse_array_spec_set(&arr_handle, upper, &lower_value);
            }
            (false, true) => {
                reverse_array_spec_set(&arr_handle, lower, &upper_value);
                reverse_array_spec_delete(&arr_handle, upper);
            }
            (true, false) => {
                reverse_array_spec_delete(&arr_handle, lower);
                reverse_array_spec_set(&arr_handle, upper, &lower_value);
            }
            (false, false) => {}
        }

        lower += 1;
    }

    arr_handle.with_mut_ptr(|arr: *mut ArrayHeader| arr)
}

fn reverse_array_spec_set(
    arr_handle: &crate::gc::RuntimeHandle<'_>,
    index: u32,
    value_handle: &crate::gc::RuntimeHandle<'_>,
) {
    let _ = arr_handle.across_mut::<ArrayHeader, _>(|| {
        // Reload after entering the potentially collecting operation. A raw
        // f64 copied out before this point would not be rewritten if it held a
        // pointer to an object moved while resolving Array.prototype.
        let value = value_handle.get_nanbox_f64();
        arr_handle.with_mut_ptr(|current| {
            // `Set(O, P, V, true)`: a read-only element or a getter without a
            // setter throws.
            crate::array::array_spec_set(current, index, value, true);
        });
    });
}

fn reverse_array_spec_delete(arr_handle: &crate::gc::RuntimeHandle<'_>, index: u32) {
    let (deleted, _) = arr_handle.across_mut::<ArrayHeader, _>(|| {
        arr_handle.with_mut_ptr(|current| crate::array::js_array_delete(current, index))
    });
    if deleted == 0 {
        reverse_throw_type_error(b"Cannot delete property");
    }
}

/// `Array.prototype.reverse.call(value)` for generic array-like receivers.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_reverse_value(receiver: f64) -> f64 {
    let receiver_js = crate::value::JSValue::from_bits(receiver.to_bits());
    if receiver_js.is_null() || receiver_js.is_undefined() {
        reverse_throw_type_error(b"Cannot convert undefined or null to object");
    }

    // #6908: a Proxy receiver routes every element move through its traps —
    // the polymorphic index reads/writes below don't decode handle-band ids.
    if crate::proxy_hooks::proxy_is_proxy(receiver) != 0 {
        if let Some(r) =
            super::push_pop::proxy_array_mutator(receiver, "reverse", std::ptr::null(), 0)
        {
            return r;
        }
    }

    // The `length` getter and the element accessors may collect: read the
    // object and the two moving values back from roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = scope.root_nanbox_f64(crate::object::js_object_coerce(receiver));
    let object = || object_handle.get_nanbox_f64();
    let handle = || object().to_bits() as i64;
    let len = reverse_length_of_array_like(object());
    if reverse_is_boxed_string(object()) && len > 1 {
        reverse_throw_type_error(b"Cannot assign to read only property");
    }
    if len <= 1 {
        return object();
    }

    let object_ptr =
        || crate::value::js_nanbox_get_pointer(object()) as *mut crate::object::ObjectHeader;
    let undefined = || f64::from_bits(crate::value::TAG_UNDEFINED);
    let mut lower = 0u64;
    let mut upper = len - 1;
    while lower < upper {
        let lower_exists = reverse_has_own_index(object(), lower);
        let upper_exists = reverse_has_own_index(object(), upper);
        let pair = crate::gc::RuntimeHandleScope::new();
        let lower_value = pair.root_nanbox_f64(if lower_exists {
            crate::object::js_object_get_index_polymorphic(handle(), lower as f64)
        } else {
            undefined()
        });
        let upper_value = pair.root_nanbox_f64(if upper_exists {
            crate::object::js_object_get_index_polymorphic(handle(), upper as f64)
        } else {
            undefined()
        });
        let (lower_value, upper_value) = (
            || lower_value.get_nanbox_f64(),
            || upper_value.get_nanbox_f64(),
        );

        match (lower_exists, upper_exists) {
            (true, true) => {
                crate::object::js_object_set_index_polymorphic(
                    handle(),
                    lower as f64,
                    upper_value(),
                );
                crate::object::js_object_set_index_polymorphic(
                    handle(),
                    upper as f64,
                    lower_value(),
                );
            }
            (false, true) => {
                crate::object::js_object_set_index_polymorphic(
                    handle(),
                    lower as f64,
                    upper_value(),
                );
                reverse_delete_index(object_ptr(), upper);
            }
            (true, false) => {
                reverse_delete_index(object_ptr(), lower);
                crate::object::js_object_set_index_polymorphic(
                    handle(),
                    upper as f64,
                    lower_value(),
                );
            }
            (false, false) => {}
        }

        lower += 1;
        upper -= 1;
    }
    object()
}

fn reverse_length_of_array_like(object: f64) -> u64 {
    let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
    let object_ptr =
        crate::value::js_nanbox_get_pointer(object) as *const crate::object::ObjectHeader;
    if object_ptr.is_null() {
        return 0;
    }
    reverse_to_length(crate::object::js_object_get_field_by_name_f64(
        object_ptr, key,
    ))
}

fn reverse_to_length(value: f64) -> u64 {
    let n = crate::builtins::js_number_coerce(value);
    if n.is_nan() || n <= 0.0 {
        0
    } else if n.is_infinite() || n >= (1u64 << 53) as f64 {
        (1u64 << 53) - 1
    } else {
        n.trunc() as u64
    }
}

fn reverse_is_boxed_string(object: f64) -> bool {
    crate::builtins::boxed_primitive_to_string_tag(object) == Some("String")
}

fn reverse_has_own_index(object: f64, index: u64) -> bool {
    let present = crate::object::js_object_has_own(object, index as f64);
    crate::value::js_is_truthy(present) != 0
}

fn reverse_delete_index(obj: *mut crate::object::ObjectHeader, index: u64) {
    if crate::object::js_object_delete_dynamic(obj, index as f64) == 0 {
        reverse_throw_type_error(b"Cannot delete property");
    }
}

fn reverse_throw_type_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}
/// EK §3.1 `fill(v, s, e)`: the slots `[s, e)` now hold `value`, so a range
/// that starts inside the prefix extends it to `e` (descriptor clamp inside).
unsafe fn ek_after_fill(arr: *mut ArrayHeader, value: f64, start: u32, end: u32) {
    let prefix = (*arr).ek_prefix;
    if value.to_bits() != crate::value::TAG_HOLE && start <= prefix && prefix < end {
        crate::array::ek_set_prefix(arr, prefix, end);
    }
    crate::array::ek_debug_verify(arr);
}

/// `fill` over an array that holds element descriptors: each index is the
/// spec's `Set(O, k, value, true)`, so an accessor's setter runs and a
/// read-only element throws, where a raw slot write would bypass both (EK
/// design §9). The strict store funnel keeps P (§3.1).
unsafe fn fill_through_set(
    mut arr: *mut ArrayHeader,
    value: f64,
    start: usize,
    end: usize,
) -> *mut ArrayHeader {
    // An element's setter can collect between two stores.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    for index in start..end {
        arr = super::indexing::js_array_set_f64_extend_strict(
            arr,
            index as u32,
            value.get_nanbox_f64(),
        );
    }
    arr
}

/// Whether a store in `arr` can fail or run a setter: an element has an
/// accessor or attributes, or the array is frozen, sealed or not extensible.
///
/// # Safety
/// `arr` is a live resolved head.
unsafe fn fill_needs_set(arr: *mut ArrayHeader) -> bool {
    crate::array::array_has_element_descriptors_resolved(arr)
        || super::generic_object::array_has_integrity_level(arr)
}

/// `Array.prototype.fill(value)` — fills every element (0..length) with
/// `value`. Returns the same array pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_fill(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    // #3148/#2879: TypedArray receiver — fill the whole array, element-typed.
    // Asked BEFORE `clean_arr_ptr_mut`, which rejects a `TypedArrayHeader`
    // outright (see `typed_array_receiver`); as a post-clean branch this was
    // unreachable and `ta.fill(v)` silently did nothing. Only the 1-/0-arg
    // form reaches here — codegen sends 2-/3-arg fills to
    // `js_array_fill_range`, which passes the real range on.
    if let Some(ta) = typed_array_receiver(arr) {
        return crate::typedarray_hook_slots::js_typed_array_fill(ta, value, 0, 0.0, 0, 0.0)
            as *mut ArrayHeader;
    }
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return arr;
    }
    unsafe {
        let len = (*arr).length as usize;
        if len == 0 {
            return arr;
        }
        if fill_needs_set(arr) {
            return fill_through_set(arr, value, 0, len);
        }
        fill_slots(arr, 0, len, value)
    }
}

/// Store `value` in `[start, end)` of a resolved array and return its head.
///
/// `end` may be past `capacity`: `new Array(n)` above a million elements is a
/// logical length over a small backing store (`js_array_constructor_single`),
/// and every index past that store is a hole. A write loop bounded by
/// `length` alone ran off the end of the allocation, on wasm32 until it left
/// linear memory. The range is made addressable first, which can replace the
/// head (the old one forwards to it), so the caller returns the head this gives
/// back.
///
/// The store is grown to `end` when that stays dense: the range starts within
/// the indexed-store gap limit of the store's end, or covers at least as many
/// slots as the gap it leaves. An index property past the store moves into its
/// slot when the growth covers it. Otherwise, and when growth is refused
/// (sealed, frozen, not extensible), each index goes through the ordinary
/// extending store, which keeps its sparse and integrity rules.
///
/// # Safety
/// `arr` is a live, forwarding-resolved array and `start <= end <= length`.
unsafe fn fill_slots(
    arr: *mut ArrayHeader,
    start: usize,
    end: usize,
    value: f64,
) -> *mut ArrayHeader {
    let mut arr = arr;
    let mut value = value;
    if end > (*arr).capacity as usize {
        // Growing allocates, so a heap value must stay rooted across it.
        let scope = crate::gc::RuntimeHandleScope::new();
        let value_handle = scope.root_nanbox_f64(value);
        let capacity = (*arr).capacity as usize;
        let gap = start.saturating_sub(capacity);
        if gap <= super::indexing_support::DENSE_ARRAY_GAP_LIMIT as usize || end - start >= gap {
            arr = clean_arr_ptr_mut(js_array_grow(arr, end as u32));
        }
        if end > (*arr).capacity as usize {
            for i in start..end {
                arr = js_array_set_f64_extend(arr, i as u32, value_handle.get_nanbox_f64());
            }
            return clean_arr_ptr_mut(arr);
        }
        value = value_handle.get_nanbox_f64();
    }
    let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;
    for i in start..end {
        // GC_STORE_AUDIT(BARRIERED): fill slot writes are followed by layout/barrier rebuild.
        *elements.add(i) = value;
    }
    ek_after_fill(arr, value, start as u32, end as u32);
    rebuild_array_layout(arr);
    arr
}

/// `Array.prototype.fill(value, start, end)` — fills the index range
/// `[start, end)` with `value`. Per ECMA-262: negative indices count from
/// the end (`len + idx`), then are clamped to `[0, len]`. `end > len`
/// clamps to `len`, `start > end` yields no-op. Returns the same array.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_fill_range(
    arr: *mut ArrayHeader,
    value: f64,
    start: f64,
    end: f64,
) -> *mut ArrayHeader {
    // #3148/#2879: TypedArray receiver — fill [start, end) over element-typed
    // storage. Pre-clean for the reason `typed_array_receiver` documents.
    if let Some(ta) = typed_array_receiver(arr) {
        return crate::typedarray_hook_slots::js_typed_array_fill(ta, value, 1, start, 1, end)
            as *mut ArrayHeader;
    }
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return arr;
    }
    // ECMA-262 §23.1.3.6: ToIntegerOrInfinity(start) then (end) run BEFORE the
    // length==0 early-out, and each fires `valueOf` / `Symbol.toPrimitive`
    // (propagating abrupt completions — test262 fill/return-abrupt-from-start/
    // end). The previous `idx.is_nan()` clamp silently mapped a NaN-boxed
    // object argument to 0 and never threw. The default-end sentinel
    // (+Infinity from codegen) is a real f64 and survives coercion unchanged.
    // An explicit `undefined` end means "to length" (step 7) — coercing it
    // gave NaN → 0 → no-op (`[0, 0].fill(1, 0, undefined)` stayed [0, 0],
    // test262 fill/coerced-indexes).
    //
    // Both coercions run user code, which can allocate enough to run a moving
    // collection and can rebind, grow or shrink the receiver. `arr`, `value`
    // and the operand not coerced yet are rooted across them and re-read after
    // each one (a raw `*mut ArrayHeader` or heap pointer held in a local goes
    // stale on wasm32, which has no conservative scan). `len` is read before
    // any coercion, as the spec reads LengthOfArrayLike first.
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let value_handle = scope.root_nanbox_f64(value);
    let end_handle = scope.root_nanbox_f64(end);
    let len = unsafe { (*arr).length as i64 };
    let ((start, end), arr) = arr_handle.across_mut::<ArrayHeader, _>(|| {
        let start = crate::builtins::js_to_integer_or_infinity(start);
        let end = end_handle.get_nanbox_f64();
        let end = if end.to_bits() == crate::value::TAG_UNDEFINED {
            f64::INFINITY
        } else {
            crate::builtins::js_to_integer_or_infinity(end)
        };
        (start, end)
    });
    let arr = clean_arr_ptr_mut(arr);
    let value = value_handle.get_nanbox_f64();
    if arr.is_null() {
        return arr;
    }
    unsafe {
        if len == 0 {
            return arr;
        }
        let clamp = |idx: f64, _default_to_len: bool| -> i64 {
            if idx.is_nan() {
                return 0;
            }
            let mut i = idx as i64;
            if idx.is_infinite() {
                // ToIntegerOrInfinity: +∞ → len, -∞ → 0 (for BOTH start and
                // end — `fill(1, 0, -Infinity)` fills nothing; the absent-end
                // codegen sentinel is +∞ and clamps to len above).
                if idx > 0.0 {
                    return len;
                }
                return 0;
            }
            if i < 0 {
                i += len;
                if i < 0 {
                    i = 0;
                }
            }
            if i > len {
                i = len;
            }
            i
        };
        let s = clamp(start, false);
        let e = clamp(end, true);
        if s >= e {
            return arr;
        }
        if fill_needs_set(arr) {
            return fill_through_set(arr, value, s as usize, e as usize);
        }
        if e > (*arr).length as i64 {
            // The coercions shrank the receiver below the range they were
            // clamped against: each index is a Set that re-extends it.
            let mut arr = arr;
            for i in s..e {
                arr = js_array_set_f64_extend(arr, i as u32, value_handle.get_nanbox_f64());
            }
            return clean_arr_ptr_mut(arr);
        }
        fill_slots(arr, s as usize, e as usize, value)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_fill_generic(
    receiver: f64,
    value: f64,
    has_start: i32,
    start: f64,
    has_end: i32,
    end: f64,
) -> f64 {
    let receiver_value = JSValue::from_bits(receiver.to_bits());
    if receiver_value.is_null() || receiver_value.is_undefined() {
        throw_fill_nullish_receiver();
    }

    // #6908: Proxy receivers — every element write goes through the `set`
    // trap. Without this branch a proxy's handle-band id fell past both typed
    // branches below into `js_object_coerce` + self-recursion.
    if crate::proxy_hooks::proxy_is_proxy(receiver) != 0 {
        return super::push_pop::proxy_array_fill(receiver, value, has_start, start, has_end, end);
    }

    if receiver_value.is_pointer() {
        let raw = (receiver.to_bits() & crate::value::POINTER_MASK) as usize;
        if raw >= crate::gc::GC_HEADER_SIZE + 0x1000 {
            let obj_type = unsafe {
                let hdr =
                    (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
                (*hdr).obj_type
            };
            if crate::gc_type_is_array!(obj_type) || obj_type == crate::gc::GC_TYPE_LAZY_ARRAY {
                let arr = raw as *mut ArrayHeader;
                let result = if has_start != 0 || has_end != 0 {
                    let start_value = if has_start != 0 { start } else { 0.0 };
                    let end_value =
                        if has_end != 0 && !JSValue::from_bits(end.to_bits()).is_undefined() {
                            end
                        } else {
                            f64::INFINITY
                        };
                    js_array_fill_range(arr, value, start_value, end_value)
                } else {
                    js_array_fill(arr, value)
                };
                return f64::from_bits(JSValue::pointer(result as *mut u8).bits());
            }
            // Every other object (a plain object, a function, a typed array or
            // Buffer reached through call/apply) is an array-like here:
            // `js_object_coerce` returns it unchanged, so falling through
            // would call this function again forever. A Symbol primitive is
            // pointer-tagged too, but boxes first.
            if unsafe { crate::symbol::js_is_symbol(receiver) } == 0 {
                // `Get(O, "length")` — must fire an own `length` accessor
                // (propagating its throw, test262
                // fill/return-abrupt-from-this-length) and walk the prototype
                // chain; `ToLength` then fires a `valueOf` on an object-valued
                // length (return-abrupt-from-this-length-as-symbol throws in
                // the coercion).
                //
                // That read, the two index conversions and each Set can run
                // user code and collect: every operand is rooted across them.
                let scope = crate::gc::RuntimeHandleScope::new();
                let receiver_h = scope.root_nanbox_f64(receiver);
                let value_h = scope.root_nanbox_f64(value);
                let start_h = scope.root_nanbox_f64(start);
                let end_h = scope.root_nanbox_f64(end);
                let length_key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
                let key_v = f64::from_bits(JSValue::string_ptr(length_key).bits());
                let len_value = unsafe {
                    crate::object::js_object_get_property_key(receiver_h.get_nanbox_f64(), key_v)
                };
                let len = fill_to_length(len_value);
                // Both conversions run even for an empty receiver (23.1.3.7
                // steps 3 to 6).
                let start_index = if has_start != 0 {
                    super::generic::relative_index(start_h.get_nanbox_f64(), len)
                } else {
                    0
                };
                let to_length =
                    has_end == 0 || end_h.get_nanbox_u64() == crate::value::TAG_UNDEFINED;
                let end_index = if to_length {
                    len
                } else {
                    super::generic::relative_index(end_h.get_nanbox_f64(), len)
                };
                for index in start_index..end_index {
                    crate::object::js_object_set_index_polymorphic(
                        crate::value::js_nanbox_get_pointer(receiver_h.get_nanbox_f64()),
                        index as f64,
                        value_h.get_nanbox_f64(),
                    );
                }
                return receiver_h.get_nanbox_f64();
            }
        }
    }

    let object = crate::object::js_object_coerce(receiver);
    js_array_fill_generic(object, value, has_start, start, has_end, end)
}
