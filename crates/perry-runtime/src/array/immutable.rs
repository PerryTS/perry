//! ES2023 immutable methods + copyWithin.
use super::*;
use crate::closure::ClosureHeader;

/// Throw a Node-compatible `RangeError("Invalid index : <idx>")` used by
/// `Array.prototype.with` for out-of-range / non-finite indexes.
#[cold]
pub(super) fn throw_invalid_index(index: f64) -> ! {
    let body = if index.is_nan() {
        "NaN".to_string()
    } else if index.is_infinite() {
        if index > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        }
    } else if index == index.trunc() && index.abs() < 9.007_199_254_740_992e15 {
        // Integer-valued: print without a fractional part.
        format!("{}", index as i64)
    } else {
        format!("{}", index)
    };
    let message = format!("Invalid index : {}", body);
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg))
}

/// `Get` of the slots `[from, to)` of a resolved array that
/// `array_iteration_is_exotic` answered `false` for, into `dst`: a hole reads
/// `undefined`.
unsafe fn copy_slots(arr: *const ArrayHeader, from: usize, to: usize, dst: *mut f64) {
    let src = crate::array::array_elements_ptr(arr) as *const f64;
    // GC_STORE_AUDIT(INIT): the caller's result is unpublished and rebuilt after the copy.
    std::ptr::copy_nonoverlapping(src.add(from), dst, to - from);
    // The dense prefix holds no hole.
    for i in from.max((*arr).ek_prefix as usize)..to {
        if (*dst.add(i - from)).to_bits() == crate::value::TAG_HOLE {
            // GC_STORE_AUDIT(POINTER_FREE): the immediate undefined tag.
            *dst.add(i - from) = f64::from_bits(crate::value::TAG_UNDEFINED);
        }
    }
}

/// `source`, or a dense copy of its elements `[0, len)` read by `Get` where a
/// conversion changed its length or its slots are not all plain ones.
unsafe fn dense_source(source: *const ArrayHeader, len: u32) -> *const ArrayHeader {
    let source = clean_arr_ptr(source);
    if (*source).length == len && !crate::array::array_iteration_is_exotic(source) {
        return source;
    }
    super::exotic_snapshot::exotic_snapshot_to(source, len, false)
}

/// `arr.toReversed()` — return a new reversed copy (immutable)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_to_reversed(arr: *const ArrayHeader) -> *mut ArrayHeader {
    // #3148/#2879/#8096: %TypedArray% receiver — reverse over element-typed
    // storage. Asked BEFORE `clean_arr_ptr` for the reason
    // `typed_array_receiver` documents: written after the clean this branch is
    // unreachable, because since #7574 the funnel returns null for every
    // tracked non-`GC_TYPE_ARRAY` object and every typed array is a tracked
    // `GC_TYPE_TYPED_ARRAY` one.
    if let Some(ta) = typed_array_receiver(arr as *mut ArrayHeader) {
        return crate::typedarray_hook_slots::js_typed_array_to_reversed(ta) as *mut ArrayHeader;
    }
    // #8096: the Buffer-backed `Uint8Array` shape — the SAME symptom from a
    // different receiver. `new Uint8Array([…])` is a registered BufferHeader,
    // so `typed_array_receiver` legitimately answers `None` and the clean
    // below rejects it as a tracked non-array. See
    // `buffer_receiver_as_uint8_typed_array` for why this arm is sound only
    // for the immutable methods.
    if let Some(ta) = buffer_receiver_as_uint8_typed_array(arr as *mut ArrayHeader) {
        return crate::typedarray_hook_slots::js_typed_array_to_reversed(ta) as *mut ArrayHeader;
    }
    let arr = clean_arr_ptr(arr);
    if arr.is_null() {
        return js_array_alloc(0);
    }
    unsafe {
        if crate::array::array_iteration_is_exotic(arr) {
            // A sparse store, an index accessor or an inherited index: the
            // elements are read by `Get`, then reversed where they stand.
            let copy = super::exotic_snapshot::exotic_snapshot(arr, false);
            let len = (*copy).length as usize;
            let slots = crate::array::array_elements_ptr(copy as *const ArrayHeader) as *mut f64;
            for i in 0..len / 2 {
                // GC_STORE_AUDIT(BARRIERED): in-place swap of an unpublished copy, rebuilt below.
                std::ptr::swap(slots.add(i), slots.add(len - 1 - i));
            }
            rebuild_array_layout(copy);
            return copy;
        }
        let len = (*arr).length as usize;
        // The copy allocation can move the source before its slots are read.
        let scope = crate::gc::RuntimeHandleScope::new();
        let source = scope.root_raw_const_ptr(arr);
        let (new_arr, arr) = source.across_const::<ArrayHeader, _>(|| js_array_alloc(len as u32));
        (*new_arr).length = len as u32;
        let dst = crate::array::array_elements_ptr(new_arr as *const ArrayHeader) as *mut f64;
        copy_slots(arr, 0, len, dst);
        // GC_STORE_AUDIT(BARRIERED): the fresh copy is reversed in place and rebuilt below.
        std::slice::from_raw_parts_mut(dst, len).reverse();
        rebuild_array_layout(new_arr);
        new_arr
    }
}

/// `arr.toSorted()` — return a new sorted copy (default string sort, immutable)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_to_sorted_default(arr: *const ArrayHeader) -> *mut ArrayHeader {
    // #3148/#2879/#8096: %TypedArray% receiver — sort over element-typed
    // storage. Asked BEFORE `clean_arr_ptr` for the reason
    // `typed_array_receiver` documents: written after the clean this branch is
    // unreachable, because since #7574 the funnel returns null for every
    // tracked non-`GC_TYPE_ARRAY` object and every typed array is a tracked
    // `GC_TYPE_TYPED_ARRAY` one.
    // The typed twin also carries the right ORDER: `%TypedArray%.prototype.
    // toSorted` with no comparator sorts NUMERICALLY (§23.2.3.32 ->
    // CompareTypedArrayElements), where `Array.prototype.toSorted` sorts by
    // ToString. Falling through to the plain-array body would be the string
    // order even if the slots were readable (#8096).
    if let Some(ta) = typed_array_receiver(arr as *mut ArrayHeader) {
        return crate::typedarray_hook_slots::js_typed_array_to_sorted_default(ta)
            as *mut ArrayHeader;
    }
    // #8096: the Buffer-backed `Uint8Array` shape — the SAME symptom from a
    // different receiver. `new Uint8Array([…])` is a registered BufferHeader,
    // so `typed_array_receiver` legitimately answers `None` and the clean
    // below rejects it as a tracked non-array. See
    // `buffer_receiver_as_uint8_typed_array` for why this arm is sound only
    // for the immutable methods.
    if let Some(ta) = buffer_receiver_as_uint8_typed_array(arr as *mut ArrayHeader) {
        return crate::typedarray_hook_slots::js_typed_array_to_sorted_default(ta)
            as *mut ArrayHeader;
    }
    let arr = clean_arr_ptr(arr);
    if arr.is_null() {
        return js_array_alloc(0);
    }
    unsafe {
        if crate::array::array_iteration_is_exotic(arr) {
            return js_array_sort_default(super::exotic_snapshot::exotic_snapshot(arr, false));
        }
        let len = (*arr).length as usize;
        // The clone allocation can move the source before its slots are
        // read, so root it across the allocation.
        let scope = crate::gc::RuntimeHandleScope::new();
        let source = scope.root_raw_const_ptr(arr);
        let (new_arr, arr) = source.across_const::<ArrayHeader, _>(|| js_array_alloc(len as u32));
        (*new_arr).length = len as u32;
        let src = crate::array::array_elements_ptr(arr) as *const f64;
        let dst = crate::array::array_elements_ptr(new_arr as *const ArrayHeader) as *mut f64;
        // GC_STORE_AUDIT(BARRIERED): sorted clone copy initializes a fresh array rebuilt below.
        // toSorted reads via Get (no HasProperty skip): holes become present
        // `undefined` elements in the dense copy (ECMA-262 §23.1.3.34).
        for i in 0..len {
            let v = *src.add(i);
            *dst.add(i) = if v.to_bits() == crate::value::TAG_HOLE {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            } else {
                v
            };
        }
        rebuild_array_layout(new_arr);
        // The sort itself can collect, so hand back the helper's live pointer
        // rather than the one captured before it.
        js_array_sort_default(new_arr)
    }
}

/// `arr.toSorted(comparator)` — return a new sorted copy with comparator (immutable)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_to_sorted_with_comparator(
    arr: *const ArrayHeader,
    comparator: *const ClosureHeader,
) -> *mut ArrayHeader {
    // #2796: a null comparator (validated `undefined`, or absent) means
    // "use the default sort path".
    if comparator.is_null() {
        return js_array_to_sorted_default(arr);
    }
    // #3148/#2879/#8096: %TypedArray% receiver — sort over element-typed
    // storage. Asked BEFORE `clean_arr_ptr` for the reason
    // `typed_array_receiver` documents: written after the clean this branch is
    // unreachable, because since #7574 the funnel returns null for every
    // tracked non-`GC_TYPE_ARRAY` object and every typed array is a tracked
    // `GC_TYPE_TYPED_ARRAY` one.
    if let Some(ta) = typed_array_receiver(arr as *mut ArrayHeader) {
        return crate::typedarray_hook_slots::js_typed_array_to_sorted_with_comparator(
            ta, comparator,
        ) as *mut ArrayHeader;
    }
    // #8096: the Buffer-backed `Uint8Array` shape — the SAME symptom from a
    // different receiver. `new Uint8Array([…])` is a registered BufferHeader,
    // so `typed_array_receiver` legitimately answers `None` and the clean
    // below rejects it as a tracked non-array. See
    // `buffer_receiver_as_uint8_typed_array` for why this arm is sound only
    // for the immutable methods.
    if let Some(ta) = buffer_receiver_as_uint8_typed_array(arr as *mut ArrayHeader) {
        return crate::typedarray_hook_slots::js_typed_array_to_sorted_with_comparator(
            ta, comparator,
        ) as *mut ArrayHeader;
    }
    let arr = clean_arr_ptr(arr);
    if arr.is_null() {
        return js_array_alloc(0);
    }
    unsafe {
        if crate::array::array_iteration_is_exotic(arr) {
            let scope = crate::gc::RuntimeHandleScope::new();
            let comparator = scope.root_raw_const_ptr(comparator);
            let copy = super::exotic_snapshot::exotic_snapshot(arr, false);
            return comparator.with_const_ptr(|comparator| {
                super::sort::sort_copy_with_comparator(copy, comparator)
            });
        }
        let len = (*arr).length as usize;
        // Root both inputs before the clone allocation can move them.
        let scope = crate::gc::RuntimeHandleScope::new();
        let source = scope.root_raw_const_ptr(arr);
        let comparator = scope.root_raw_const_ptr(comparator);
        let (new_arr, arr) = source.across_const::<ArrayHeader, _>(|| js_array_alloc(len as u32));
        (*new_arr).length = len as u32;
        let src = crate::array::array_elements_ptr(arr) as *const f64;
        let dst = crate::array::array_elements_ptr(new_arr as *const ArrayHeader) as *mut f64;
        // GC_STORE_AUDIT(BARRIERED): comparator sorted clone copy initializes a fresh array rebuilt below.
        // toSorted reads via Get (no HasProperty skip): holes become present
        // `undefined` elements in the dense copy (ECMA-262 §23.1.3.34).
        for i in 0..len {
            let v = *src.add(i);
            *dst.add(i) = if v.to_bits() == crate::value::TAG_HOLE {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            } else {
                v
            };
        }
        rebuild_array_layout(new_arr);
        // The sort calls back into JS, which can move both the copy and the
        // comparator: re-read the comparator and return the live result.
        comparator.with_const_ptr(|comparator| {
            super::sort::sort_copy_with_comparator(new_arr, comparator)
        })
    }
}

/// `arr.toSpliced(start, deleteCount, ...items)` — return a new array with splice applied (immutable)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_to_spliced(
    arr: *const ArrayHeader,
    start: f64,
    delete_count: f64,
    items: *const f64,
    items_count: u32,
) -> *mut ArrayHeader {
    let arr = clean_arr_ptr(arr);
    if arr.is_null() {
        return js_array_alloc(0);
    }
    unsafe {
        // 23.1.3.35 step 2: the length is read before `start` and `skipCount`
        // are converted. The receiver and the items are rooted across that and
        // the allocations below.
        let length = (*arr).length;
        let scope = crate::gc::RuntimeHandleScope::new();
        let item_handles = if items.is_null() || items_count == 0 {
            crate::gc::RootedSlice::new()
        } else {
            scope.root_nanbox_f64_slice(std::slice::from_raw_parts(items, items_count as usize))
        };
        let args_buf = [start, delete_count];
        let args = scope.root_args(&args_buf);
        let source = scope.root_raw_const_ptr(arr);
        // Steps 5-8: ToIntegerOrInfinity( start ), then of
        // `skipCount`, in that order; an object operand's `valueOf` runs here
        // with the receiver and the items rooted.
        let (start, _) =
            source.across_const::<ArrayHeader, _>(|| crate::builtins::js_number_coerce(args.at(0)));
        let (delete_count, _) =
            source.across_const::<ArrayHeader, _>(|| crate::builtins::js_number_coerce(args.at(1)));
        let len = length as isize;

        // Normalize start index (ECMA ToIntegerOrInfinity). NaN -> 0,
        // +Infinity -> len, -Infinity -> 0. Avoid `f as isize` on non-finite.
        let start_int = if start.is_nan() { 0.0 } else { start };
        let mut s: isize = if !start_int.is_finite() {
            if start_int > 0.0 { len } else { 0 }
        } else if start_int < 0.0 {
            (start_int + len as f64).max(0.0) as isize
        } else {
            (start_int.min(len as f64)) as isize
        };
        if s < 0 {
            s = 0;
        }
        if s > len {
            s = len;
        }

        // Normalize delete count (ECMA ToIntegerOrInfinity). NaN/undefined
        // coerce to 0; +Infinity deletes through the end.
        let dc_int = if delete_count.is_nan() {
            0.0
        } else {
            delete_count
        };
        let mut dc: isize = if !dc_int.is_finite() {
            if dc_int > 0.0 { len - s } else { 0 }
        } else if dc_int <= 0.0 {
            0
        } else {
            (dc_int.min((len - s) as f64)) as isize
        };
        if dc < 0 {
            dc = 0;
        }
        if dc > len - s {
            dc = len - s;
        }

        let new_len = (len - dc + items_count as isize) as usize;
        if new_len > u32::MAX as usize {
            crate::array::array_length_range_error();
        }
        source.set_raw_const_ptr(source.with_const_ptr(|source| dense_source(source, length)));
        let (new_arr, arr) =
            source.across_const::<ArrayHeader, _>(|| js_array_alloc(new_len as u32));
        (*new_arr).length = new_len as u32;
        let dst = crate::array::array_elements_ptr(new_arr as *const ArrayHeader) as *mut f64;

        // Copy elements before start
        // GC_STORE_AUDIT(BARRIERED): toSpliced result writes are followed by layout/barrier rebuild.
        copy_slots(arr, 0, s as usize, dst);
        // Copy inserted items
        // GC_STORE_AUDIT(BARRIERED): inserted toSpliced items are included in the rebuild below.
        for (i, item) in item_handles.iter().enumerate() {
            *dst.add(s as usize + i) = item.get_nanbox_f64();
        }
        // Copy elements after deleted range
        let after_start = (s + dc) as usize;
        // GC_STORE_AUDIT(BARRIERED): toSpliced tail copy is included in the rebuild below.
        let after_items = s as usize + items_count as usize;
        copy_slots(arr, after_start, len as usize, dst.add(after_items));

        rebuild_array_layout(new_arr);
        new_arr
    }
}

/// The length of the Array `arr`, then ToNumber( `index` ), which can change
/// the array, and the reloaded receiver. No length for a plain number, whose
/// conversion runs nothing, and for a receiver that is not an Array.
#[inline]
pub(super) fn length_then_index(
    arr: *const ArrayHeader,
    index: f64,
) -> (Option<u32>, f64, *const ArrayHeader) {
    if !index.is_nan() {
        return (None, index, arr);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_raw_const_ptr(arr);
    let index = scope.root_nanbox_f64(index);
    // Resolving a lazy array materializes it, which can collect.
    let (length, _) = receiver.across_const::<ArrayHeader, _>(|| {
        let array = clean_arr_ptr(arr);
        (!array.is_null()).then(|| unsafe { (*array).length })
    });
    let (index, arr) = receiver.across_const::<ArrayHeader, _>(|| {
        crate::builtins::js_number_coerce(index.get_nanbox_f64())
    });
    (length, index, arr)
}

/// `arr.with(index, value)` — return a new array with one element replaced (immutable)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_with(
    arr: *const ArrayHeader,
    index: f64,
    value: f64,
) -> *mut ArrayHeader {
    // 23.1.3.39 step 4 / 23.2.3.36: ToIntegerOrInfinity( index ) before the
    // receiver is read (an object operand's `valueOf` runs here).
    // The value is carried across it in a root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    // Step 2: an Array's length is read before that conversion.
    let (length, index, arr) = length_then_index(arr, index);
    let value = value.get_nanbox_f64();
    // #3148/#2879/#8096: %TypedArray% receiver — replace one element over
    // element-typed storage. Asked BEFORE `clean_arr_ptr` for the reason
    // `typed_array_receiver` documents: written after the clean this branch is
    // unreachable, because since #7574 the funnel returns null for every
    // tracked non-`GC_TYPE_ARRAY` object and every typed array is a tracked
    // `GC_TYPE_TYPED_ARRAY` one.
    // The typed twin also owns the per-kind coercion of `value` (a `300` into
    // a `Uint8Array` must read back `44`) and the typed RangeError text.
    if let Some(ta) = typed_array_receiver(arr as *mut ArrayHeader) {
        return crate::typedarray_hook_slots::js_typed_array_with(ta, index, value)
            as *mut ArrayHeader;
    }
    // #8096: the Buffer-backed `Uint8Array` shape — the SAME symptom from a
    // different receiver. `new Uint8Array([…])` is a registered BufferHeader,
    // so `typed_array_receiver` legitimately answers `None` and the clean
    // below rejects it as a tracked non-array. See
    // `buffer_receiver_as_uint8_typed_array` for why this arm is sound only
    // for the immutable methods.
    if let Some(ta) = buffer_receiver_as_uint8_typed_array(arr as *mut ArrayHeader) {
        return crate::typedarray_hook_slots::js_typed_array_with(ta, index, value)
            as *mut ArrayHeader;
    }
    let arr = clean_arr_ptr(arr);
    if arr.is_null() {
        return js_array_alloc(0);
    }
    unsafe {
        let length = length.unwrap_or((*arr).length);
        let len = length as isize;
        // ECMA ToIntegerOrInfinity: NaN coerces to 0, ±Infinity stay infinite.
        // Resolve the relative index against `len`; any out-of-range or
        // non-finite index throws RangeError (Node parity, #2792).
        let rel = if index.is_nan() { 0.0 } else { index };
        // Reject non-finite indexes (Infinity / -Infinity) — always OOB.
        if !rel.is_finite() {
            throw_invalid_index(index);
        }
        let resolved = if rel < 0.0 { rel + len as f64 } else { rel };
        if resolved < 0.0 || resolved >= len as f64 {
            throw_invalid_index(index);
        }
        let idx = resolved as isize;
        // The value and the receiver are rooted across the copy's allocation.
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        let source = scope.root_raw_const_ptr(arr);
        source.set_raw_const_ptr(source.with_const_ptr(|source| dense_source(source, length)));
        let (new_arr, arr) = source.across_const::<ArrayHeader, _>(|| js_array_alloc(length));
        (*new_arr).length = length;
        let dst = crate::array::array_elements_ptr(new_arr as *const ArrayHeader) as *mut f64;
        // GC_STORE_AUDIT(BARRIERED): with() clone and replacement are followed by layout/barrier rebuild.
        copy_slots(arr, 0, len as usize, dst);
        *dst.add(idx as usize) = value.get_nanbox_f64();
        rebuild_array_layout(new_arr);
        new_arr
    }
}

/// `arr.copyWithin(target, start, end?)` — copy a sequence of elements within the array (in-place)
#[unsafe(no_mangle)]
pub extern "C" fn js_array_copy_within(
    arr: *mut ArrayHeader,
    target: f64,
    start: f64,
    has_end: i32,
    end: f64,
) -> *mut ArrayHeader {
    // #3148/#2879: TypedArray receiver — copy over element-typed storage. The
    // typed impl treats an undefined `end` as "to length", so pass
    // TAG_UNDEFINED when no end argument was provided. Asked BEFORE
    // `clean_arr_ptr_mut` for the reason `typed_array_receiver` documents — as
    // a post-clean branch this was unreachable, so `ta.copyWithin(…)` was a
    // silent no-op for BOTH a statically-typed receiver (codegen's
    // `lower_array_method` arm) and an `any`-typed one (whose HIR
    // `Expr::ArrayCopyWithin` fold lands on this same helper).
    if let Some(ta) = typed_array_receiver(arr) {
        let end_value = if has_end != 0 {
            end
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        };
        return crate::typedarray_hook_slots::js_typed_array_copy_within(
            ta, target, start, end_value,
        ) as *mut ArrayHeader;
    }
    // #2879: the Buffer/`Uint8Array` shape lands here too — its elements are
    // single bytes in a `BufferHeader`, so the buffer dispatcher owns the copy
    // (`object/buffer_dispatch.rs`'s `copyWithin` arm). Reached whenever the
    // receiver's static type is unknown, because the HIR `copyWithin` fold
    // (`local_array_methods.rs`) declines only for a *known* typed array and
    // otherwise lowers straight to this helper.
    let addr = array_receiver_addr(arr);
    if crate::buffer::is_registered_buffer(addr) {
        let args = [
            target,
            start,
            if has_end != 0 {
                end
            } else {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            },
        ];
        let len = if has_end != 0 { 3 } else { 2 };
        unsafe {
            crate::object::buffer_dispatch::call_read_buffer_builtin(
                addr,
                "copyWithin",
                &args[..len],
            );
        }
        return arr;
    }
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return arr;
    }
    // Spec order (ECMA-262 §23.1.3.4): ToIntegerOrInfinity(target), then
    // (start), then (end). Each coerces via ToNumber → fires `valueOf` /
    // `Symbol.toPrimitive` and propagates abrupt completions (test262
    // copyWithin/return-abrupt-from-target/start/end). The previous `as isize`
    // raw cast on a NaN-boxed object argument silently produced garbage and
    // never threw.
    let len_i64 = unsafe { (*arr).length as i64 };
    // Each coercion runs user code that may collect, and so does an index
    // getter in the spec loop: the receiver lives in a root and every step
    // reads its live address back.
    let scope = crate::gc::RuntimeHandleScope::new();
    let args_buf = [target, start, end];
    let args = scope.root_args(&args_buf);
    let arr_h = scope.root_raw_mut_ptr(arr);
    let t = copy_within_relative_index(args.at(0), len_i64);
    let s = copy_within_relative_index(args.at(1), len_i64);
    let (e, arr) = arr_h.across_mut::<ArrayHeader, _>(|| {
        if has_end != 0 && !crate::value::JSValue::from_bits(end.to_bits()).is_undefined() {
            copy_within_relative_index(args.at(2), len_i64)
        } else {
            len_i64
        }
    });
    unsafe {
        // A side-effecting `valueOf` in the index coercions above may have
        // mutated the array (e.g. shrunk `length` — test262
        // copyWithin/coerced-values-start-change-*). The raw memmove below
        // would then copy stale storage; run the per-index spec loop
        // (HasProperty / Get / Set / Delete against the CURRENT state, with
        // the ORIGINAL captured len driving the bounds) instead.
        //
        // A pre-sized `new Array(n)` above the dense limit has a logical length
        // over its small backing store, so a memmove over `[s, e)` would read
        // and write past the allocation; the per-index loop reads the slots
        // beyond the store as holes and grows the store for a write.
        //
        // An element with an accessor or attributes, an inherited index, and a
        // frozen, sealed or non-extensible array need the same loop: a memmove
        // reads the slot under a getter and overwrites a read-only element.
        if (*arr).length as i64 != len_i64
            || crate::array::array_iteration_is_exotic_resolved(arr)
            || super::generic_object::array_has_integrity_level(arr)
        {
            copy_within_spec_dense(&arr_h, len_i64, t, s, e);
            return arr_h.with_mut_ptr::<ArrayHeader, _>(|live| live);
        }
        let len = len_i64 as isize;
        let (t, s, e) = (t as isize, s as isize, e as isize);
        let elements = crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;

        let count = (e - s).min(len - t);
        if count <= 0 {
            return arr;
        }

        // GCCONC slice 3 (SATB): the destination run's words are overwritten.
        crate::gc::satb_log_range(elements.add(t as usize) as *const u64, count as usize);
        // Use memmove semantics (handles overlapping regions)
        // GC_STORE_AUDIT(BARRIERED): copyWithin mutates array slots and rebuilds layout/barriers below.
        std::ptr::copy(
            elements.add(s as usize),
            elements.add(t as usize),
            count as usize,
        );
        // EK §3.1 `copyWithin`: the moved slots carry their holes; the exact
        // rule follows the source's leading non-hole run.
        let prefix = (*arr).ek_prefix;
        crate::array::ek_set_prefix(
            arr,
            prefix,
            crate::array::ek_prefix_after_copy_within(prefix, t as u32, s as u32, count as u32),
        );
        crate::array::ek_debug_verify(arr);
        rebuild_array_layout(arr);
        arr
    }
}

/// ECMA-262 §23.1.3.4 steps 11-12 over a real-array receiver whose state
/// changed during index coercion, or whose elements a raw move cannot stand
/// for: per-index HasProperty (own + inherited) / Get / Set / Delete, the last
/// two throwing, against the live array, bounds driven by the originally
/// captured `len`. A `Get` can run a getter that collects and a `Set` can
/// grow the store, so `arr` (the receiver's root) is read back for every
/// step and holds the live array afterwards.
unsafe fn copy_within_spec_dense(
    arr: &crate::gc::RuntimeHandle<'_>,
    len: i64,
    t: i64,
    s: i64,
    e: i64,
) {
    let count = (e - s).min(len - t);
    if count <= 0 {
        return;
    }
    let (mut from, mut to, dir) = if s < t && t < s + count {
        (s + count - 1, t + count - 1, -1i64)
    } else {
        (s, t, 1i64)
    };
    let mut remaining = count;
    while remaining > 0 {
        let from_present = from >= 0
            && from <= u32::MAX as i64
            && arr.with_mut_ptr::<ArrayHeader, _>(|cur| {
                crate::array::array_spec_has_index(cur, from as u32)
            });
        if from_present {
            let v = arr.with_mut_ptr::<ArrayHeader, _>(|cur| {
                crate::array::array_spec_get(cur, from as u32)
            });
            arr.with_mut_ptr::<ArrayHeader, _>(|cur| {
                arr.set_raw_mut_ptr(crate::array::array_spec_set(cur, to as u32, v, true))
            });
        } else if to >= 0 && to <= u32::MAX as i64 {
            arr.with_mut_ptr::<ArrayHeader, _>(|cur| {
                super::generic_object::al_delete(super::generic::nanbox_arr(cur), to)
            });
        }
        from += dir;
        to += dir;
        remaining -= 1;
    }
}

#[cold]
fn throw_copy_within_type_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn copy_within_to_integer_or_infinity(value: f64) -> f64 {
    let number = crate::builtins::js_number_coerce(value);
    if number.is_nan() || number == 0.0 {
        0.0
    } else if number.is_infinite() {
        number
    } else {
        number.trunc()
    }
}

fn copy_within_to_length(value: f64) -> i64 {
    // `ToLength` clamps to 2^53-1, not u32::MAX — an array-like with
    // `length: Number.MAX_SAFE_INTEGER` keeps near-limit indices addressable
    // (test262 copyWithin/length-near-integer-limit).
    const MAX_LENGTH: f64 = 9_007_199_254_740_991.0;
    let number = crate::builtins::js_number_coerce(value);
    if number.is_nan() || number <= 0.0 {
        0
    } else if number.is_infinite() {
        if number.is_sign_positive() {
            MAX_LENGTH as i64
        } else {
            0
        }
    } else {
        number.trunc().min(MAX_LENGTH) as i64
    }
}

fn copy_within_relative_index(value: f64, len: i64) -> i64 {
    let integer = copy_within_to_integer_or_infinity(value);
    if integer == f64::NEG_INFINITY {
        0
    } else if integer < 0.0 {
        (len as f64 + integer).max(0.0) as i64
    } else {
        integer.min(len as f64) as i64
    }
}

fn copy_within_length_of_array_like(receiver: f64) -> i64 {
    // A Proxy receiver resolves `length` through its `get` trap (falling back
    // to the target when untrapped) — the raw dynamic read doesn't route
    // proxies (test262 copyWithin/return-abrupt-from-has-start needs the
    // subsequent HasProperty trap to fire, which requires a real `len` here).
    let length = if crate::proxy_hooks::proxy_is_proxy(receiver) != 0 {
        let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
        let key_v = f64::from_bits(crate::value::JSValue::string_ptr(key).bits());
        crate::proxy_hooks::proxy_get(receiver, key_v)
    } else {
        unsafe {
            crate::value::js_dynamic_object_get_property(
                receiver,
                b"length".as_ptr() as *const i8,
                6,
            )
        }
    };
    copy_within_to_length(length)
}

fn copy_within_index_key(index: i64) -> f64 {
    let s = index.to_string();
    let key = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(crate::value::JSValue::string_ptr(key).bits())
}

fn copy_within_has_property(receiver: f64, index: i64) -> bool {
    // `HasProperty(O, fromKey)` fires a Proxy `has` trap, propagating its
    // throw (test262 copyWithin/return-abrupt-from-has-start).
    if crate::proxy_hooks::proxy_is_proxy(receiver) != 0 {
        let v = crate::proxy_hooks::proxy_has(receiver, copy_within_index_key(index));
        return crate::value::js_is_truthy(v) != 0;
    }
    crate::value::js_is_truthy(crate::object::js_object_has_own(receiver, index as f64)) != 0
}

/// Generic `Array.prototype.copyWithin.call(arrayLike, target, start?, end?)`.
///
/// This keeps the original `this` value rather than materializing an Array:
/// the spec mutates the receiver's indexed properties and returns that same
/// receiver after ToObject coercion.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_copy_within_value(
    receiver: f64,
    target: f64,
    start: f64,
    has_end: i32,
    end: f64,
) -> f64 {
    let receiver_value = crate::value::JSValue::from_bits(receiver.to_bits());
    if receiver_value.is_null() || receiver_value.is_undefined() {
        throw_copy_within_type_error(b"Cannot convert undefined or null to object");
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let args_buf = [target, start, end];
    let args = scope.root_args(&args_buf);
    let receiver = crate::object::js_object_coerce(receiver);
    // The `length` read, the coercions and every indexed Get/Set/Delete can
    // run user code that collects: the receiver lives in a root and each step
    // reads its live value back.
    let receiver_h = scope.root_nanbox_f64(receiver);
    let (len, _) = receiver_h.across_nanbox(|| copy_within_length_of_array_like(receiver));
    let (to, _) = receiver_h.across_nanbox(|| copy_within_relative_index(args.at(0), len));
    let (from, _) = receiver_h.across_nanbox(|| copy_within_relative_index(args.at(1), len));
    let (final_index, receiver) = receiver_h.across_nanbox(|| {
        if has_end != 0 {
            copy_within_relative_index(args.at(2), len)
        } else {
            len
        }
    });
    let count = (final_index - from).min(len - to).max(0);
    if count <= 0 {
        return receiver;
    }

    if crate::builtins::boxed_primitive_to_string_tag(receiver) == Some("String") {
        throw_copy_within_type_error(b"Cannot assign to read only property");
    }

    let mut from_idx = from;
    let mut to_idx = to;
    let direction = if from < to && to < from + count {
        from_idx += count - 1;
        to_idx += count - 1;
        -1
    } else {
        1
    };

    let is_proxy = crate::proxy_hooks::proxy_is_proxy(receiver) != 0;
    // The moved value is held only by this root between its Get and its Set.
    let value_h = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    for _ in 0..count {
        if copy_within_has_property(receiver_h.get_nanbox_f64(), from_idx) {
            let value = if is_proxy {
                let key = copy_within_index_key(from_idx);
                crate::proxy_hooks::proxy_get(receiver_h.get_nanbox_f64(), key)
            } else {
                crate::object::js_object_get_index_polymorphic(
                    receiver_h.get_nanbox_u64() as i64,
                    from_idx as f64,
                )
            };
            value_h.set_nanbox_f64(value);
            if is_proxy {
                let key = copy_within_index_key(to_idx);
                crate::proxy_hooks::proxy_set(
                    receiver_h.get_nanbox_f64(),
                    key,
                    value_h.get_nanbox_f64(),
                );
            } else {
                crate::object::js_object_set_index_polymorphic(
                    receiver_h.get_nanbox_u64() as i64,
                    to_idx as f64,
                    value_h.get_nanbox_f64(),
                );
            }
        } else if is_proxy {
            // `DeletePropertyOrThrow` through the Proxy `deleteProperty` trap
            // (test262 copyWithin/return-abrupt-from-delete-proxy-target).
            let key = copy_within_index_key(to_idx);
            let ok = crate::proxy_hooks::proxy_delete(receiver_h.get_nanbox_f64(), key);
            if crate::value::js_is_truthy(ok) == 0 {
                throw_copy_within_type_error(b"Cannot delete property");
            }
        } else {
            let obj = unsafe { crate::object::extract_obj_ptr(receiver_h.get_nanbox_f64()) };
            if !obj.is_null() && crate::object::js_object_delete_dynamic(obj, to_idx as f64) == 0 {
                throw_copy_within_type_error(b"Cannot delete property");
            }
        }
        from_idx += direction;
        to_idx += direction;
    }

    receiver_h.get_nanbox_f64()
}

/// `Array.prototype.copyWithin` over a *value* receiver, backing the real
/// prototype thunk (#6908). Dense receivers route to the
/// dense helper (mirroring the dynamic-dispatch #2802 arm); everything else —
/// Proxy / array-like object / primitive — runs [`js_array_copy_within_value`],
/// which ToObject-throws on nullish receivers and trap-routes proxies.
#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_copy_within(
    recv: f64,
    target: f64,
    start: f64,
    has_end: i32,
    end: f64,
) -> f64 {
    let arr = super::generic::as_real_array(recv);
    if !arr.is_null() {
        let r = js_array_copy_within(arr, target, start, has_end, end);
        return super::generic::nanbox_arr(r);
    }
    js_array_copy_within_value(recv, target, start, has_end, end)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_COPY_WITHIN: extern "C" fn(f64, f64, f64, i32, f64) -> f64 =
    js_arraylike_copy_within;
