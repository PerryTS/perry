//! TypedArray materialization and immutable/sort transforms:
//! `to_array`, `toReversed`, `sort`/`toSorted` (default + comparator),
//! `with`, `findLast`/`findLastIndex`. Split out of `typedarray/mod.rs`.

use super::*;

use crate::closure::ClosureHeader;

/// Materialize a typed array as a regular Array of f64s. Each element is
/// loaded via the per-kind accessor (`load_at`) so `Uint8Array([10,20,30,40])`
/// becomes `Array[10.0, 20.0, 30.0, 40.0]` rather than four raw NaN-box-bit
/// reinterpretations of the byte buffer. Issue #578.
///
/// Used by `js_array_clone` (Array.from / for-of materialize), `js_array_concat`
/// (`[...typedArray]` spread + `concat`), and any other path that bridges
/// from typed-array storage into a normal Array.
pub fn typed_array_to_array(ta: *const TypedArrayHeader) -> *mut crate::array::ArrayHeader {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return crate::array::js_array_alloc(0);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_raw_const_ptr(ta);
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize) as u32;
        let result = scope.root_raw_mut_ptr(crate::array::js_array_alloc(len));
        let value = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
        for i in 0..len as usize {
            // BigInt element reads allocate: resolve each rooted receiver and
            // result again after the read instead of retaining a slot pointer.
            value.set_nanbox_f64(source.with_const_ptr(|s| load_at(s, i)));
            result.with_mut_ptr(|r| crate::array::js_array_push_f64(r, value.get_nanbox_f64()));
        }
        result.with_mut_ptr(|r| r)
    }
}

/// `ta.toReversed()` — new typed array of same kind with reversed elements.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_to_reversed(ta: *const TypedArrayHeader) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return typed_array_alloc(KIND_FLOAT64, 0);
    }
    let copied = crate::buffer::bytes::copy_typed_range(
        crate::value::js_nanbox_pointer(ta as i64),
        0,
        usize::MAX,
        true,
    )
    .unwrap_or_else(|_| crate::buffer::store::invalid_view());
    crate::value::JSValue::from_bits(copied.to_bits())
        .as_pointer::<TypedArrayHeader>()
        .cast_mut()
}

/// Spec default sort order for typed-array Numbers (`%TypedArray%.prototype.
/// sort` without a comparator): ascending, every NaN at the end, and `-0`
/// before `+0`. `partial_cmp` got neither right (NaN compared `Equal` so NaNs
/// stayed in place; `-0 == +0` left zeros in input order).
pub(crate) fn typed_array_default_number_cmp(a: &f64, b: &f64) -> std::cmp::Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        _ => a.total_cmp(b),
    }
}

/// Default-sort `ta`'s elements in place. BigInt kinds sort the raw 64-bit
/// lanes (signed/unsigned) — `load_at` boxes each element as a fresh BigInt
/// pointer, and sorting those bit patterns scrambled the array.
unsafe fn typed_array_sort_default_in_place(ta: *mut TypedArrayHeader) {
    let len = crate::buffer::store::validated_length(ta as usize);
    if len <= 1 {
        return;
    }
    match crate::typedarray::element_kind(ta) {
        KIND_BIGINT64 => {
            let base = data_ptr_mut(ta) as *mut i64;
            std::slice::from_raw_parts_mut(base, len).sort_unstable();
        }
        KIND_BIGUINT64 => {
            let base = data_ptr_mut(ta) as *mut u64;
            std::slice::from_raw_parts_mut(base, len).sort_unstable();
        }
        _ => {
            let mut buf: Vec<f64> = (0..len).map(|i| load_at(ta, i)).collect();
            buf.sort_by(typed_array_default_number_cmp);
            for (i, v) in buf.into_iter().enumerate() {
                store_at(ta, i, v);
            }
        }
    }
}

/// `ta.sort()` — default ascending numeric sort, **in place**. Per the
/// JS spec, the same typed-array reference is returned. Issue #654.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_sort_default(ta: *mut TypedArrayHeader) -> *mut TypedArrayHeader {
    let ta_clean = clean_ta_ptr(ta as *const TypedArrayHeader) as *mut TypedArrayHeader;
    if ta_clean.is_null() {
        return ta_clean;
    }
    unsafe {
        typed_array_sort_default_in_place(ta_clean);
        ta_clean
    }
}

/// Comparator-sort the raw 64-bit lanes of a BigInt64/BigUint64 array and hand
/// them to `apply`. Only raw lanes are held across user code: no boxed BigInt
/// and no pointer into the typed-array storage. Each comparison boxes its two
/// operands as fresh GC BigInts and roots them, because the second box's
/// allocation (and the comparator body) can sweep or move the first. The
/// comparator is re-read from its root per call; it can move too.
unsafe fn sort_bigint_lanes(
    ta: &crate::gc::RuntimeHandle<'_>,
    len: usize,
    kind: u8,
    comparator: *const ClosureHeader,
    apply: &mut dyn FnMut(&[u64]),
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cmp_handle = scope.root_raw_const_ptr(comparator);
    // #8180: one resolution for the whole sort, not one per comparison.
    let cmp = crate::array::ComparatorCall::new(comparator);
    crate::array::sort_lanes(
        len,
        &mut |lanes| {
            ta.with_const_ptr(|ta| {
                // GC_STORE_AUDIT(POINTER_FREE): raw BigInt lanes into a private pointer-free buffer.
                std::ptr::copy_nonoverlapping(data_ptr(ta) as *const u64, lanes.as_mut_ptr(), len)
            })
        },
        &mut |a, b| {
            let scope = crate::gc::RuntimeHandleScope::new();
            let a = scope.root_nanbox_f64(bigint::box_lane(kind, a));
            let b = scope.root_nanbox_f64(bigint::box_lane(kind, b));
            cmp_handle.with_const_ptr(|comparator| {
                cmp.less_equal_at(comparator, a.get_nanbox_f64(), b.get_nanbox_f64())
            })
        },
        apply,
    );
}

/// Read the first `out.len()` elements as numbers (never a BigInt kind, whose
/// element reads allocate).
unsafe fn load_numbers(ta: &crate::gc::RuntimeHandle<'_>, out: &mut [f64]) {
    ta.with_const_ptr(|ta| {
        for (i, value) in out.iter_mut().enumerate() {
            *value = load_at(ta, i);
        }
    })
}

/// `ta.sort(cmp)` — in-place sort with comparator. Issue #654.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_sort_with_comparator(
    ta: *mut TypedArrayHeader,
    comparator: *const ClosureHeader,
) -> *mut TypedArrayHeader {
    // #2796: null comparator (validated `undefined`) -> default sort.
    if comparator.is_null() {
        return js_typed_array_sort_default(ta);
    }
    // #11419: the callback is a plain call, so it runs with `this` undefined,
    // not the receiver of whatever method dispatch encloses this call.
    let ta_clean = clean_ta_ptr(ta as *const TypedArrayHeader) as *mut TypedArrayHeader;
    if ta_clean.is_null() {
        return ta_clean;
    }
    unsafe {
        let len = crate::buffer::store::validated_length(ta_clean as usize);
        if len <= 1 {
            return ta_clean;
        }
        let kind = crate::typedarray::element_kind(ta_clean);
        // Rooted so that both the read and the write-back use its CURRENT
        // address: the sort's buffers and the comparator can trigger a GC.
        let scope = crate::gc::RuntimeHandleScope::new();
        let ta_handle = scope.root_raw_mut_ptr(ta_clean);
        if kind == KIND_BIGINT64 || kind == KIND_BIGUINT64 {
            // Lane writes store raw bits and allocate nothing.
            sort_bigint_lanes(&ta_handle, len, kind, comparator, &mut |lanes| {
                ta_handle.with_mut_ptr::<TypedArrayHeader, _>(|ta_cur| {
                    for (i, &bits) in lanes.iter().enumerate() {
                        set_bigint_lane_bits(ta_cur, i as i32, bits);
                    }
                })
            });
        } else {
            crate::array::sort_numbers(
                comparator,
                len,
                &mut |values| load_numbers(&ta_handle, values),
                &mut |sorted| {
                    for (i, &v) in sorted.iter().enumerate() {
                        ta_handle.with_mut_ptr(|ta| js_typed_array_set(ta, i as i32, v));
                    }
                },
            );
        }
        ta_handle.with_mut_ptr(|ta| ta)
    }
}

/// `ta.toSorted()` — default ascending numeric sort.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_to_sorted_default(
    ta: *const TypedArrayHeader,
) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return typed_array_alloc(KIND_FLOAT64, 0);
    }
    let copied = crate::buffer::bytes::copy_typed_range(
        crate::value::js_nanbox_pointer(ta as i64),
        0,
        usize::MAX,
        false,
    )
    .unwrap_or_else(|_| crate::buffer::store::invalid_view());
    let out = crate::value::JSValue::from_bits(copied.to_bits())
        .as_pointer::<TypedArrayHeader>()
        .cast_mut();
    // The copy retains both byte owners until its raw lanes have landed;
    // default sorting then performs no JS call or GC allocation.
    unsafe { typed_array_sort_default_in_place(out) };
    out
}

/// `ta.toSorted(cmp)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_to_sorted_with_comparator(
    ta: *const TypedArrayHeader,
    comparator: *const ClosureHeader,
) -> *mut TypedArrayHeader {
    // #2796: null comparator (validated `undefined`) -> default sort.
    if comparator.is_null() {
        return js_typed_array_to_sorted_default(ta);
    }
    // #11419: the callback is a plain call, so it runs with `this` undefined,
    // not the receiver of whatever method dispatch encloses this call.
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return typed_array_alloc(KIND_FLOAT64, 0);
    }
    unsafe {
        let kind = crate::typedarray::element_kind(ta);
        let len = crate::buffer::store::validated_length(ta as usize);
        let scope = crate::gc::RuntimeHandleScope::new();
        let source = scope.root_raw_const_ptr(ta);
        // Both arms read the source before any user code and allocate the
        // result only after all of it has run.
        let mut out = std::ptr::null_mut();
        if kind == KIND_BIGINT64 || kind == KIND_BIGUINT64 {
            sort_bigint_lanes(&source, len, kind, comparator, &mut |lanes| {
                out = typed_array_alloc(kind, len as u32);
                // GC_STORE_AUDIT(POINTER_FREE): raw BigInt lanes into a fresh typed array.
                std::ptr::copy_nonoverlapping(lanes.as_ptr(), data_ptr_mut(out) as *mut u64, len);
            });
        } else {
            crate::array::sort_numbers(
                comparator,
                len,
                &mut |values| load_numbers(&source, values),
                &mut |sorted| {
                    out = typed_array_alloc(kind, len as u32);
                    for (i, &v) in sorted.iter().enumerate() {
                        store_at(out, i, v);
                    }
                },
            );
        }
        out
    }
}

/// `ta.with(index, value)` — return new array with single element replaced.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_with(
    ta: *const TypedArrayHeader,
    index: f64,
    value: f64,
) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return typed_array_alloc(KIND_FLOAT64, 0);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_raw_const_ptr(ta);
    let value = scope.root_nanbox_f64(value);
    let len = unsafe { crate::buffer::store::validated_length(ta as usize) };
    // 23.2.3.36 step 6: ToIntegerOrInfinity( index ) before the value's
    // coercion (an object operand runs its `valueOf`); both stay rooted.
    let (index, ta) = source.across_const::<TypedArrayHeader, _>(|| {
        if (index.to_bits() & 0x7FFF_0000_0000_0000) < 0x7FF9_0000_0000_0000 {
            index
        } else {
            crate::builtins::js_number_coerce(index)
        }
    });
    unsafe {
        let kind = crate::typedarray::element_kind(ta);
        // 23.2.3.36 steps 6-9: the value's ToNumber / ToBigInt runs (program code)
        // BEFORE the range check: an out-of-range index still calls `valueOf`.
        let replacement =
            scope.root_nanbox_f64(bigint::coerce_for_kind(kind, value.get_nanbox_f64()));
        let current = source.with_const_ptr(|ta| crate::typedarray::element_length(ta)) as usize;
        // ECMA ToIntegerOrInfinity: NaN -> 0, reject non-finite / out-of-range
        // with RangeError("Invalid typed array index") (Node parity, #2792).
        let rel = if index.is_nan() { 0.0 } else { index };
        if !rel.is_finite() {
            throw_range_error(b"Invalid typed array index");
        }
        let resolved = if rel < 0.0 { rel + len as f64 } else { rel };
        if resolved < 0.0 || resolved >= current as f64 {
            throw_range_error(b"Invalid typed array index");
        }
        let idx = resolved as i64;
        let (output, _pin) = crate::buffer::bytes::new_typed_bytes(kind, len as u32);
        let out = crate::value::JSValue::from_bits(output.to_bits())
            .as_pointer::<TypedArrayHeader>()
            .cast_mut();
        for i in 0..len {
            let value = if i as i64 == idx {
                replacement.get_nanbox_f64()
            } else {
                source.with_const_ptr(|ta| js_typed_array_get(ta, i as i32))
            };
            // BigInt reads may allocate. The output pin retains its owner,
            // and the next source read uses the current rooted receiver.
            js_typed_array_set(out, i as i32, value);
        }
        out
    }
}

/// `ta.findLast(cb)`. Returns the matched element as a plain f64
/// (NOT NaN-boxed), or NaN-boxed undefined if none match.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_find_last(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
) -> f64 {
    typed_array_find_last_this(ta, callback, f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// `ta.find_last(cb, thisArg)`: `this_arg` is the callback's `this`.
pub(crate) fn typed_array_find_last_this(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    #[cfg(test)]
    let receiver = (!crate::buffer::bytes::b4_sabotage("find_receiver_root"))
        .then(|| scope.root_raw_const_ptr(ta));
    #[cfg(not(test))]
    let receiver = Some(scope.root_raw_const_ptr(ta));
    // Each read hands the current rooted receiver straight to its consumer.
    let current_get = |i: i32| match receiver.as_ref() {
        Some(root) => root.with_const_ptr(|t| js_typed_array_get(t, i)),
        None => js_typed_array_get(ta, i),
    };
    let current_value = || match receiver.as_ref() {
        Some(root) => root.with_const_ptr(|t| ta_receiver_value(t)),
        None => ta_receiver_value(ta),
    };
    let callback = scope.root_raw_const_ptr(callback);
    let this_arg = scope.root_nanbox_f64(this_arg);
    let candidate = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize);
        // #8180: resolve the callback's dispatch ONCE. It is invariant for a
        // fixed closure (see closure/dispatch/direct.rs), and this loop calls
        // exactly one.
        let cb_site = callback.with_const_ptr(|cb| crate::closure::DirectCall3::resolve(cb));
        for i in (0..len).rev() {
            candidate.set_nanbox_f64(current_get(i as i32));
            let receiver_value = current_value();
            let r = callback.with_const_ptr(|cb| {
                cb_site.call(
                    cb,
                    crate::closure::JsThis::from_f64(this_arg.get_nanbox_f64()),
                    candidate.get_nanbox_f64(),
                    i as f64,
                    receiver_value,
                )
            });
            if crate::value::js_is_truthy(r) != 0 {
                return candidate.get_nanbox_f64();
            }
        }
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }
}

/// `ta.findLastIndex(cb)`. Returns plain f64 index, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_find_last_index(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
) -> f64 {
    typed_array_find_last_index_this(ta, callback, f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// `ta.find_last_index(cb, thisArg)`: `this_arg` is the callback's `this`.
pub(crate) fn typed_array_find_last_index_this(
    ta: *const TypedArrayHeader,
    callback: *const ClosureHeader,
    this_arg: f64,
) -> f64 {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return -1.0;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    #[cfg(test)]
    let receiver = (!crate::buffer::bytes::b4_sabotage("find_receiver_root"))
        .then(|| scope.root_raw_const_ptr(ta));
    #[cfg(not(test))]
    let receiver = Some(scope.root_raw_const_ptr(ta));
    // Each read hands the current rooted receiver straight to its consumer.
    let current_get = |i: i32| match receiver.as_ref() {
        Some(root) => root.with_const_ptr(|t| js_typed_array_get(t, i)),
        None => js_typed_array_get(ta, i),
    };
    let current_value = || match receiver.as_ref() {
        Some(root) => root.with_const_ptr(|t| ta_receiver_value(t)),
        None => ta_receiver_value(ta),
    };
    let callback = scope.root_raw_const_ptr(callback);
    let this_arg = scope.root_nanbox_f64(this_arg);
    let candidate = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize);
        // #8180: resolve the callback's dispatch ONCE. It is invariant for a
        // fixed closure (see closure/dispatch/direct.rs), and this loop calls
        // exactly one.
        let cb_site = callback.with_const_ptr(|cb| crate::closure::DirectCall3::resolve(cb));
        for i in (0..len).rev() {
            candidate.set_nanbox_f64(current_get(i as i32));
            let receiver_value = current_value();
            let r = callback.with_const_ptr(|cb| {
                cb_site.call(
                    cb,
                    crate::closure::JsThis::from_f64(this_arg.get_nanbox_f64()),
                    candidate.get_nanbox_f64(),
                    i as f64,
                    receiver_value,
                )
            });
            if crate::value::js_is_truthy(r) != 0 {
                return i as f64;
            }
        }
        -1.0
    }
}
