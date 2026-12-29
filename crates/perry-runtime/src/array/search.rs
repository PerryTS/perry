//! indexOf / includes — both f64 and JSValue variants.
use super::*;

#[inline(always)]
unsafe fn array_elements_ptr(arr: *const ArrayHeader) -> *const f64 {
    crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64
}

#[inline(always)]
fn undefined_value() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[inline(always)]
pub(super) unsafe fn present_array_element(elements_ptr: *const f64, index: usize) -> Option<f64> {
    let element = *elements_ptr.add(index);
    (element.to_bits() != crate::value::TAG_HOLE).then_some(element)
}

/// ECMA-262 ToIntegerOrInfinity applied to a possibly non-numeric `fromIndex`
/// argument. The codegen passes the raw (NaN-boxed) value through, so a string
/// / boolean / null / object `fromIndex` (`"3E0"`, `"0x0003"`, `true`, `null`,
/// `{valueOf}`) must be ToNumber-coerced first — the previous `from.is_nan()`
/// shortcut treated every NaN-boxed value as NaN→0. Returns the truncated
/// integer (or ±Infinity, whose `trunc()` is itself).
#[inline]
pub(crate) fn from_index_to_integer(from: f64) -> f64 {
    let n = crate::builtins::js_number_coerce(from);
    if n.is_nan() { 0.0 } else { n.trunc() }
}

#[inline(always)]
pub(super) unsafe fn array_element_get_value(elements_ptr: *const f64, index: usize) -> f64 {
    let element = *elements_ptr.add(index);
    if element.to_bits() == crate::value::TAG_HOLE {
        undefined_value()
    } else {
        element
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_indexOf_f64(arr: *const ArrayHeader, value: f64) -> i32 {
    let arr = normalize_array_receiver(arr);
    if arr.is_null() {
        return -1;
    }
    unsafe {
        let length = (*arr).length;
        if length > (*arr).capacity {
            // A sparse Array: the complete search reads past the store by
            // HasProperty / Get.
            return js_array_indexOf_jsvalue(arr, value, 0.0, 0) as i32;
        }
        let elements_ptr = array_elements_ptr(arr);

        for i in 0..length as usize {
            let Some(element) = present_array_element(elements_ptr, i) else {
                continue;
            };
            if element == value {
                return i as i32;
            }
        }
        -1
    }
}

/// If `arr` is actually a TypedArray, return `(typed_header, length)`. Their
/// elements are raw numbers in the typed backing store (not NaN-boxed
/// `JSValue`s), so the generic element-walk below would feed garbage bit
/// patterns to the comparison — read them via `js_typed_array_get` instead.
#[inline]
fn as_typed_array(
    arr: *const ArrayHeader,
) -> Option<(*const crate::typedarray_hook_slots::TypedArrayHeader, i32)> {
    if crate::typedarray_hook_slots::lookup_typed_array_kind(arr as usize).is_some() {
        let ta = arr as *const crate::typedarray_hook_slots::TypedArrayHeader;
        Some((ta, unsafe {
            crate::buffer::store::validated_length(ta as usize) as i32
        }))
    } else {
        None
    }
}

/// The length that bounds a search after the conversion of `fromIndex`, which
/// found `len` elements before it. An index that the conversion took from the
/// array fails HasProperty. A disposed native arena throws instead, as every
/// access through its views does.
#[inline]
fn length_after_conversion(
    ta: *const crate::typedarray_hook_slots::TypedArrayHeader,
    len: i32,
) -> i32 {
    unsafe {
        let live = crate::typedarray_hook_slots::element_length(ta) as i32;
        if live < len {
            crate::native_arena::validate_view_alive(
                crate::native_arena::native_view_from_typed_array(ta),
            );
        }
        live.min(len)
    }
}

/// Answer a search for a Buffer-backed `Uint8Array` receiver (#10894).
///
/// Perry's `new Uint8Array(…)` is a `BufferHeader` — one BYTE per element, and
/// absent from the typed-array registry, so `as_typed_array` below never
/// answers for it. `normalize_array_receiver` lets it through (its `length`
/// sits where an `ArrayHeader`'s does), and the generic walk then reads the
/// payload eight bytes at a time as NaN-boxed `JSValue`s: -1 / `false` for a
/// value that is present, with no error. `forEach`/`map`/`reduce`/… closed the
/// same hole in #8137; the three search entry points were the ones left.
///
/// How a Buffer gets here: a receiver the compiler statically took for a plain
/// Array. #10894's was `m: Uint8Array<ArrayBuffer>`, lowered as an
/// unrecognized `Generic` and folded to `Expr::ArrayIndexOf`. That spelling is
/// fixed in HIR, but a declared type is a hint, never a proof (`as unknown as
/// number[]`, an `any`-typed flow), so the helper must be right for whatever
/// receiver reaches it.
///
/// A Node `Buffer` answers with its own `Buffer.prototype` method (an integer
/// needle taken mod 256, a NaN `lastIndexOf` offset searching the whole
/// buffer); only a plain `Uint8Array` or a subclass gets `%TypedArray%` rules.
///
/// `has_from == 0` forwards no `fromIndex` (so `lastIndexOf` keeps its
/// `length - 1` default). `None` — not a Buffer-backed `Uint8Array`; the
/// caller keeps its ordinary path. Asked ABOVE the array-only funnel, like
/// every other caller of `buffer_receiver_dispatch`.
#[inline]
fn buffer_receiver_search(
    arr: *const ArrayHeader,
    method: &str,
    value: f64,
    from_index: f64,
    has_from: i32,
) -> Option<f64> {
    let args = [value, from_index];
    let argc = if has_from == 0 { 1 } else { 2 };
    crate::array::buffer_receiver_dispatch(arr, method, &args[..argc])
}

/// Resolve a forward-search `fromIndex` (ECMA-262 ToIntegerOrInfinity +
/// clamping) into the first index to inspect. Returns `None` when nothing can
/// match (e.g. `fromIndex >= length`, including `+Infinity`). `has_from == 0`
/// means no argument was supplied → start at 0. `NaN` coerces to 0; negative
/// values count from the end and clamp at 0.
#[inline]
fn forward_start_index(length: i64, from_index: f64, has_from: i32) -> Option<i64> {
    if has_from == 0 {
        return Some(0);
    }
    let n = from_index_to_integer(from_index);
    if n >= length as f64 {
        // Covers +Infinity and any fromIndex past the end.
        None
    } else if n >= 0.0 {
        Some(n as i64)
    } else if n >= -(length as f64) {
        Some(length + n as i64)
    } else {
        // fromIndex <= -length (including -Infinity): clamp to 0.
        Some(0)
    }
}

/// Specialized scan for `indexOf`/`includes` over a proven-numeric dense
/// array (#10092). The generic per-element loop routes every candidate
/// through `js_jsvalue_equals`/`js_jsvalue_same_value_zero` — both
/// `#[unsafe(no_mangle)] extern "C"` functions the optimizer cannot inline, each
/// re-deriving the element's type (raw-pointer normalization, NaN checks,
/// string/BigInt dispatch a numeric array never needs) on every slot. When
/// every slot is proven `RawF64` (dense: no holes, no NaN-boxed pointers —
/// see [`super::header::ensure_array_numeric_raw_f64`]) the whole search
/// collapses to a bounded `f64` compare loop.
///
/// `same_value_zero` selects `includes`'s NaN-equals-NaN rule; `indexOf`'s
/// strict equality needs no extra branch because plain IEEE `==` already
/// treats NaN as unequal to everything (including itself) and treats `+0`/
/// `-0` as equal, which is also SameValueZero's zero rule — the two only
/// diverge on NaN, hoisted here into a single check of the search value.
///
/// Returns `None` when the fast path cannot answer (exotic iteration, e.g.
/// index accessors/sparse storage/prototype indices, or a mixed-kind array
/// that fails the numeric proof) so the caller must fall back to the generic
/// per-element walk. Otherwise returns the matching index, or `-1`.
///
/// Must run only AFTER the caller has excluded the empty-array / TypedArray
/// receiver cases, and `start`/`length` must already reflect the resolved
/// `fromIndex` (this performs no ECMA-262 coercion itself).
#[inline]
unsafe fn numeric_raw_f64_search(
    arr: *const ArrayHeader,
    value: f64,
    start: i64,
    length: i64,
    same_value_zero: bool,
) -> Option<i64> {
    if crate::array::array_iteration_is_exotic(arr) {
        return None;
    }
    // Proves (or disproves) that every slot in `[0, length)` is a raw f64
    // number with no holes. Establishing this once lets every subsequent
    // search/index op on the same array skip straight to an O(1) flag test —
    // the same amortization `array_numeric_raw_f64_get` relies on.
    if !super::header::ensure_array_numeric_raw_f64(arr as *mut ArrayHeader) {
        return None;
    }
    // The array is now proven dense raw-f64: a non-numeric search value
    // (string/object/bool/undefined/BigInt) can never equal any element.
    let Some(search) = super::header::value_bits_to_number(value.to_bits()) else {
        return Some(-1);
    };
    let elements = array_elements_ptr(arr);
    if same_value_zero && search.is_nan() {
        for i in start..length {
            if (*elements.add(i as usize)).is_nan() {
                return Some(i);
            }
        }
    } else {
        for i in start..length {
            if *elements.add(i as usize) == search {
                return Some(i);
            }
        }
    }
    Some(-1)
}

/// The live head of an ordinary `GC_TYPE_ARRAY` receiver, or `None` for every
/// other receiver (Buffer, TypedArray, array-like object, handle, null). A
/// `GC_TYPE_ARRAY` header is never a registered Buffer or typed array, so the
/// registry probes of the slow entry are skipped for it.
#[inline(always)]
fn plain_array_head(arr: *const ArrayHeader) -> Option<*const ArrayHeader> {
    let live = crate::array::clean_arr_ptr(arr);
    if live.is_null() || super::header::receiver_may_be_registered_exotic(live) {
        None
    } else {
        Some(live)
    }
}

/// Forward search (`indexOf` strict equality, `includes` SameValueZero) over a
/// plain Array head, dispatched once on the receiver's own element kind: a
/// proven dense raw-f64 array runs a bounded f64 compare loop, any other
/// element kind runs one loop over its slots, an exotic array (index accessor,
/// inherited index, sparse store, re-parented, or resized by the `fromIndex`
/// coercion) runs the spec `HasProperty`/`Get` loop. Always answers: the
/// observable steps keep the spec order (`len == 0`, `fromIndex` coercion
/// once, then the element walk), so the caller never coerces a second time.
#[inline]
unsafe fn plain_array_forward_search(
    live: *const ArrayHeader,
    value: f64,
    from_index: f64,
    has_from: i32,
    same_value_zero: bool,
) -> i64 {
    let length = (*live).length as i64;
    if length == 0 {
        return -1;
    }
    // An operand `from` runs user code that can collect: the array and the
    // needle are read back from their roots. A number needs neither.
    let plain_from =
        has_from == 0 || crate::value::JSValue::from_bits(from_index.to_bits()).is_number();
    let (start, live, value) = if plain_from {
        (
            forward_start_index(length, from_index, has_from),
            live,
            value,
        )
    } else {
        let scope = crate::gc::RuntimeHandleScope::new();
        let live = scope.root_raw_const_ptr(live);
        let value = scope.root_nanbox_f64(value);
        let (start, live) = live
            .across_const::<ArrayHeader, _>(|| forward_start_index(length, from_index, has_from));
        (start, live, value.get_nanbox_f64())
    };
    let Some(start) = start else {
        return -1;
    };
    // The coercion can run user code that grows the array (the head moves).
    let live = if has_from != 0 {
        crate::array::clean_arr_ptr(live)
    } else {
        live
    };
    if live.is_null() {
        return -1;
    }
    if crate::array::array_iteration_is_exotic_resolved(live) || (*live).length as i64 != length {
        // An index getter runs user code that may collect: the array and the
        // searched value live in roots and are read back for every index.
        let scope = crate::gc::RuntimeHandleScope::new();
        let live = scope.root_raw_const_ptr(live);
        let value = scope.root_nanbox_f64(value);
        for i in start..length {
            // `includes` reads every index (`Get`); `indexOf` skips absent ones (`HasProperty`).
            if !same_value_zero
                && !live.with_const_ptr(|l| crate::array::array_spec_has_index(l, i as u32))
            {
                continue;
            }
            let element = live.with_const_ptr(|l| crate::array::array_spec_get(l, i as u32));
            let value = value.get_nanbox_f64();
            let eq = if same_value_zero {
                crate::value::js_jsvalue_same_value_zero(element, value)
            } else {
                crate::value::js_jsvalue_equals(element, value)
            };
            if eq == 1 {
                return i;
            }
        }
        return -1;
    }
    if super::header::ensure_array_numeric_raw_f64_resolved(live as *mut ArrayHeader) {
        let Some(search) = super::header::value_bits_to_number(value.to_bits()) else {
            return -1;
        };
        let elements = array_elements_ptr(live);
        if same_value_zero && search.is_nan() {
            for i in start..length {
                if (*elements.add(i as usize)).is_nan() {
                    return i;
                }
            }
        } else {
            for i in start..length {
                if *elements.add(i as usize) == search {
                    return i;
                }
            }
        }
        return -1;
    }
    let elements = array_elements_ptr(live);
    for i in start..length {
        let element = if same_value_zero {
            array_element_get_value(elements, i as usize)
        } else {
            match present_array_element(elements, i as usize) {
                Some(e) => e,
                None => continue,
            }
        };
        let eq = if same_value_zero {
            crate::value::js_jsvalue_same_value_zero(element, value)
        } else {
            crate::value::js_jsvalue_equals(element, value)
        };
        if eq == 1 {
            return i;
        }
    }
    -1
}

/// indexOf for arrays, using jsvalue comparison (handles NaN-boxed strings
/// correctly). `from_index` / `has_from` implement the optional ECMA-262
/// `fromIndex` argument (#2804); `has_from == 0` searches from index 0.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_indexOf_jsvalue(
    arr: *const ArrayHeader,
    value: f64,
    from_index: f64,
    has_from: i32,
) -> i64 {
    if let Some(live) = plain_array_head(arr) {
        return unsafe { plain_array_forward_search(live, value, from_index, has_from, false) };
    }
    if let Some(found) = buffer_receiver_search(arr, "indexOf", value, from_index, has_from) {
        return found as i64;
    }
    let arr = normalize_array_receiver(arr);
    if arr.is_null() {
        return -1;
    }
    // TypedArray: strict-equality search over the typed store. `len == 0`
    // returns BEFORE ToIntegerOrInfinity(fromIndex) per spec (an observable /
    // throwing coercion never runs on an empty array). `js_jsvalue_equals`
    // (not `==`) so BigInt elements compare by value — `js_typed_array_get`
    // on a BigInt64Array returns a freshly boxed BigInt whose bit pattern
    // never raw-equals the search value.
    if let Some((ta, len)) = as_typed_array(arr) {
        // `from_index`'s conversion can collect: a BigInt needle moves, and the
        // receiver (which does not) stays alive.
        let scope = crate::gc::RuntimeHandleScope::new();
        let _kept = scope.root_raw_const_ptr(arr);
        let value = scope.root_nanbox_f64(value);
        if len == 0 {
            return -1;
        }
        let start = match forward_start_index(len as i64, from_index, has_from) {
            Some(s) => s as i32,
            None => return -1,
        };
        let live = length_after_conversion(ta, len);
        for i in start..live {
            if crate::value::js_jsvalue_equals(
                crate::typedarray_hook_slots::js_typed_array_get(ta, i),
                value.get_nanbox_f64(),
            ) == 1
            {
                return i as i64;
            }
        }
        return -1;
    }
    unsafe {
        let length = (*arr).length as i64;
        // ECMA-262 §23.1.3.13 step 3: `len == 0 → -1` is checked BEFORE
        // ToIntegerOrInfinity(fromIndex), so a throwing/observable `fromIndex`
        // coercion never runs on an empty array.
        if length == 0 {
            return -1;
        }
        // The `fromIndex` coercion and an index getter run user code that may
        // collect: the array (a materialized array-like lives only here) and
        // the searched value live in roots and are read back after each.
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr_h = scope.root_raw_const_ptr(arr);
        let value_h = scope.root_nanbox_f64(value);
        let (start, arr) = arr_h
            .across_const::<ArrayHeader, _>(|| forward_start_index(length, from_index, has_from));
        let Some(start) = start else {
            return -1;
        };
        // A coercion that resized the array takes the spec loop: the dense
        // store no longer covers the captured `length`.
        let resized = (*arr).length as i64 != length;
        if !resized {
            if let Some(result) =
                numeric_raw_f64_search(arr, value_h.get_nanbox_f64(), start, length, false)
            {
                return result;
            }
        }
        let exotic = resized || crate::array::array_iteration_is_exotic(arr);
        for i in start..length {
            let element = if exotic {
                if !arr_h.with_const_ptr(|a| crate::array::array_spec_has_index(a, i as u32)) {
                    continue;
                }
                arr_h.with_const_ptr(|a| crate::array::array_spec_get(a, i as u32))
            } else {
                let elements_ptr = arr_h.with_const_ptr(|a| array_elements_ptr(a));
                match present_array_element(elements_ptr, i as usize) {
                    Some(e) => e,
                    None => continue,
                }
            };
            if crate::value::js_jsvalue_equals(element, value_h.get_nanbox_f64()) == 1 {
                return i;
            }
        }
        -1
    }
}

/// `Array.prototype.lastIndexOf` (ECMA-262 §23.1.3.20): search backward for
/// `value`, returning the highest matching index or -1. `has_from == 0` means
/// no `fromIndex` argument (default: `length - 1`); otherwise `from_index` is
/// the caller's `fromIndex` with the spec's clamping. Uses `jsvalue` equality
/// so SSO/heap string elements compare by content (mirrors `indexOf`).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_last_index_of_jsvalue(
    arr: *const ArrayHeader,
    value: f64,
    from_index: f64,
    has_from: i32,
) -> i64 {
    if let Some(found) = buffer_receiver_search(arr, "lastIndexOf", value, from_index, has_from) {
        return found as i64;
    }
    let arr = normalize_array_receiver(arr);
    if arr.is_null() {
        return -1;
    }
    // TypedArray: backward strict-equality numeric search over the typed
    // store (#2457 routes `Int32Array(..).lastIndexOf` here via the new
    // `Expr::ArrayLastIndexOf` lowering). Mirrors the `indexOf` typed branch.
    if let Some((ta, tlen)) = as_typed_array(arr) {
        // `from_index`'s conversion can collect: a BigInt needle moves, and the
        // receiver (which does not) stays alive.
        let scope = crate::gc::RuntimeHandleScope::new();
        let _kept = scope.root_raw_const_ptr(arr);
        let value = scope.root_nanbox_f64(value);
        let length = tlen as i64;
        if length == 0 {
            return -1;
        }
        let start: i64 = if has_from == 0 {
            length - 1
        } else {
            let n = from_index_to_integer(from_index);
            if n >= length as f64 {
                length - 1
            } else if n >= 0.0 {
                n as i64
            } else if n >= -(length as f64) {
                length + (n as i64)
            } else {
                return -1;
            }
        };
        let mut i = start.min(i64::from(length_after_conversion(ta, tlen)) - 1);
        while i >= 0 {
            if crate::value::js_jsvalue_equals(
                crate::typedarray_hook_slots::js_typed_array_get(ta, i as i32),
                value.get_nanbox_f64(),
            ) == 1
            {
                return i as i64;
            }
            i -= 1;
        }
        return -1;
    }
    unsafe {
        let length = (*arr).length as i64;
        if length == 0 {
            return -1;
        }
        // The `fromIndex` coercion and an index getter run user code that may
        // collect: the array and the searched value live in roots and are read
        // back after each.
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr_h = scope.root_raw_const_ptr(arr);
        let value_h = scope.root_nanbox_f64(value);

        // Determine the start index. Without an explicit fromIndex, start at
        // the last element. With one, apply ToIntegerOrInfinity + clamping
        // while avoiding i64 overflow for ±Infinity / out-of-range values.
        let start: i64 = if has_from == 0 {
            length - 1
        } else {
            let n = from_index_to_integer(from_index);
            if n >= length as f64 {
                length - 1
            } else if n >= 0.0 {
                n as i64
            } else if n >= -(length as f64) {
                length + (n as i64) // n negative: count from the end
            } else {
                return -1; // fromIndex < -length: nothing to search
            }
        };

        // A coercion that resized the array also takes the spec loop: the
        // dense store no longer covers the captured `length`.
        let (elements_ptr, exotic) = arr_h.with_const_ptr::<ArrayHeader, _>(|arr| {
            let exotic =
                crate::array::array_iteration_is_exotic(arr) || (*arr).length as i64 != length;
            (array_elements_ptr(arr), exotic)
        });
        let mut i = start;
        while i >= 0 {
            let element = if exotic {
                if !arr_h.with_const_ptr(|a| crate::array::array_spec_has_index(a, i as u32)) {
                    i -= 1;
                    continue;
                }
                arr_h.with_const_ptr(|a| crate::array::array_spec_get(a, i as u32))
            } else {
                match present_array_element(elements_ptr, i as usize) {
                    Some(e) => e,
                    None => {
                        i -= 1;
                        continue;
                    }
                }
            };
            if crate::value::js_jsvalue_equals(element, value_h.get_nanbox_f64()) == 1 {
                return i;
            }
            i -= 1;
        }
        -1
    }
}

/// Check if an array includes a value
/// Returns 1 if found, 0 if not
#[unsafe(no_mangle)]
pub extern "C" fn js_array_includes_f64(arr: *const ArrayHeader, value: f64) -> i32 {
    if js_array_indexOf_f64(arr, value) >= 0 {
        1
    } else {
        0
    }
}

crate::cteval!(pure);
/// Check if an array includes a value using deep equality comparison.
/// This handles NaN-boxed strings by comparing string contents.
/// `from_index` / `has_from` implement the optional ECMA-262 `fromIndex`
/// argument (#2804); `has_from == 0` searches from index 0.
/// Returns 1 if found, 0 if not.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_includes_jsvalue(
    arr: *const ArrayHeader,
    value: f64,
    from_index: f64,
    has_from: i32,
) -> i32 {
    if let Some(live) = plain_array_head(arr) {
        let found = unsafe { plain_array_forward_search(live, value, from_index, has_from, true) };
        return (found >= 0) as i32;
    }
    if let Some(found) = buffer_receiver_search(arr, "includes", value, from_index, has_from) {
        return (found.to_bits() == crate::value::TAG_TRUE) as i32;
    }
    let arr = normalize_array_receiver(arr);
    if arr.is_null() {
        return 0;
    }
    // TypedArray: SameValueZero numeric search (so includes(NaN) is true for
    // float typed arrays).
    if let Some((ta, len)) = as_typed_array(arr) {
        // `from_index`'s conversion can collect: a BigInt needle moves, and the
        // receiver (which does not) stays alive.
        let scope = crate::gc::RuntimeHandleScope::new();
        let _kept = scope.root_raw_const_ptr(arr);
        let value = scope.root_nanbox_f64(value);
        if len == 0 {
            return 0;
        }
        let start = match forward_start_index(len as i64, from_index, has_from) {
            Some(s) => s as i32,
            None => return 0,
        };
        for i in start..len {
            let e = crate::typedarray_hook_slots::js_typed_array_get(ta, i);
            if crate::value::js_jsvalue_same_value_zero(e, value.get_nanbox_f64()) == 1 {
                return 1;
            }
        }
        return 0;
    }
    unsafe {
        let length = (*arr).length as i64;
        // §23.1.3.16 step 3: `len == 0 → false` BEFORE ToIntegerOrInfinity
        // (fromIndex), mirroring `indexOf`.
        if length == 0 {
            return 0;
        }
        // The `fromIndex` coercion and an index getter run user code that may
        // collect: the array (a materialized array-like lives only here) and
        // the searched value live in roots and are read back after each.
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr_h = scope.root_raw_const_ptr(arr);
        let value_h = scope.root_nanbox_f64(value);
        let (start, arr) = arr_h
            .across_const::<ArrayHeader, _>(|| forward_start_index(length, from_index, has_from));
        let Some(start) = start else {
            return 0;
        };
        // A coercion that resized the array takes the spec loop: the dense
        // store no longer covers the captured `length`.
        let resized = (*arr).length as i64 != length;
        if !resized {
            if let Some(result) =
                numeric_raw_f64_search(arr, value_h.get_nanbox_f64(), start, length, true)
            {
                return if result >= 0 { 1 } else { 0 };
            }
        }

        // `Array.prototype.includes` uses SameValueZero (ECMA-262 §23.1.3.16),
        // which differs from === in one place: NaN equals NaN. Routing
        // through `js_jsvalue_same_value_zero` preserves the `indexOf(NaN) ===
        // -1` / `includes(NaN) === true` split.
        // A sparse store, an index accessor or an inherited index: `Get`.
        let exotic = resized || crate::array::array_iteration_is_exotic(arr);
        for i in start..length {
            let element = if exotic {
                arr_h.with_const_ptr(|a| crate::array::array_spec_get(a, i as u32))
            } else {
                let elements_ptr = arr_h.with_const_ptr(|a| array_elements_ptr(a));
                array_element_get_value(elements_ptr, i as usize)
            };
            if crate::value::js_jsvalue_same_value_zero(element, value_h.get_nanbox_f64()) == 1 {
                return 1;
            }
        }
        0
    }
}

#[cfg(test)]
mod typed_search_tests {
    use super::*;
    use crate::typedarray_hook_slots::{
        KIND_FLOAT64, KIND_INT32, js_typed_array_new_empty, js_typed_array_set,
    };

    /// `indexOf` / `includes` on a registered TypedArray must read the typed
    /// backing store (via `js_typed_array_get`) rather than reinterpreting the
    /// raw element bytes as NaN-boxed `JSValue`s — the latter returned garbage
    /// (-1 / false) for every TypedArray search.
    #[test]
    fn typed_array_indexof_includes() {
        // Int32Array([1, 2, 3, 2, 1])
        let ta = js_typed_array_new_empty(KIND_INT32 as i32, 5);
        for (i, v) in [1.0, 2.0, 3.0, 2.0, 1.0].iter().enumerate() {
            js_typed_array_set(ta, i as i32, *v);
        }
        let arr = ta as *const ArrayHeader;
        assert_eq!(js_array_indexOf_jsvalue(arr, 2.0, 0.0, 0), 1);
        assert_eq!(js_array_indexOf_jsvalue(arr, 3.0, 0.0, 0), 2);
        assert_eq!(js_array_indexOf_jsvalue(arr, 9.0, 0.0, 0), -1);
        assert_eq!(js_array_includes_jsvalue(arr, 3.0, 0.0, 0), 1);
        assert_eq!(js_array_includes_jsvalue(arr, 9.0, 0.0, 0), 0);
        // indexOf uses strict equality → NaN never matches.
        assert_eq!(js_array_indexOf_jsvalue(arr, f64::NAN, 0.0, 0), -1);
        // fromIndex on a TypedArray: search from index 2 onward.
        assert_eq!(js_array_indexOf_jsvalue(arr, 1.0, 2.0, 1), 4);
        // negative fromIndex counts from end: -2 → index 3.
        assert_eq!(js_array_indexOf_jsvalue(arr, 2.0, -2.0, 1), 3);
        // +Infinity fromIndex never matches forward search.
        assert_eq!(js_array_indexOf_jsvalue(arr, 1.0, f64::INFINITY, 1), -1);
        assert_eq!(js_array_includes_jsvalue(arr, 1.0, f64::INFINITY, 1), 0);
    }

    /// SameValueZero: `includes(NaN)` is true for a Float64Array holding NaN,
    /// while `indexOf(NaN)` stays -1.
    #[test]
    fn typed_array_includes_nan() {
        let ta = js_typed_array_new_empty(KIND_FLOAT64 as i32, 3);
        js_typed_array_set(ta, 0, 1.5);
        js_typed_array_set(ta, 1, f64::NAN);
        js_typed_array_set(ta, 2, 2.5);
        let arr = ta as *const ArrayHeader;
        assert_eq!(js_array_includes_jsvalue(arr, f64::NAN, 0.0, 0), 1);
        assert_eq!(js_array_indexOf_jsvalue(arr, f64::NAN, 0.0, 0), -1);
        assert_eq!(js_array_indexOf_jsvalue(arr, 2.5, 0.0, 0), 2);
    }

    /// `lastIndexOf` on a registered TypedArray scans the typed backing store
    /// backward (#2457). Without a fromIndex it starts at the last element;
    /// with one it clamps like the array path.
    #[test]
    fn typed_array_last_index_of() {
        // Int32Array([1, 2, 3, 2, 1])
        let ta = js_typed_array_new_empty(KIND_INT32 as i32, 5);
        for (i, v) in [1.0, 2.0, 3.0, 2.0, 1.0].iter().enumerate() {
            js_typed_array_set(ta, i as i32, *v);
        }
        let arr = ta as *const ArrayHeader;
        // no fromIndex (has_from = 0): highest match.
        assert_eq!(js_array_last_index_of_jsvalue(arr, 2.0, 0.0, 0), 3);
        assert_eq!(js_array_last_index_of_jsvalue(arr, 9.0, 0.0, 0), -1);
        // fromIndex = 2: search backward from index 2.
        assert_eq!(js_array_last_index_of_jsvalue(arr, 2.0, 2.0, 1), 1);
        // strict equality → NaN never matches.
        assert_eq!(js_array_last_index_of_jsvalue(arr, f64::NAN, 0.0, 0), -1);
    }
}

/// #10092: the specialized `numeric_raw_f64_search` scan used by
/// `indexOf`/`includes` on a proven-numeric dense array must match the
/// generic per-element semantics exactly.
#[cfg(test)]
mod numeric_fast_path_tests {
    use super::*;
    use crate::array::{js_array_alloc, js_array_push_f64};

    fn numbers(values: &[f64]) -> *mut ArrayHeader {
        let mut arr = js_array_alloc(values.len() as u32);
        for &v in values {
            arr = js_array_push_f64(arr, v);
        }
        arr
    }

    /// Strict equality (`indexOf`) never matches NaN, while SameValueZero
    /// (`includes`) treats NaN as equal to NaN.
    #[test]
    fn nan_split_between_indexof_and_includes() {
        let arr = numbers(&[1.0, f64::NAN, 3.0]);
        assert_eq!(js_array_indexOf_jsvalue(arr, f64::NAN, 0.0, 0), -1);
        assert_eq!(js_array_includes_jsvalue(arr, f64::NAN, 0.0, 0), 1);
    }

    /// `+0`/`-0` are interchangeable for both algorithms — only NaN diverges.
    #[test]
    fn zero_and_negative_zero_are_interchangeable() {
        let zero = numbers(&[0.0]);
        assert_eq!(js_array_includes_jsvalue(zero, -0.0, 0.0, 0), 1);
        let neg_zero = numbers(&[-0.0]);
        assert_eq!(js_array_indexOf_jsvalue(neg_zero, 0.0, 0.0, 0), 0);
    }

    /// A hole reads as `undefined` for `includes` but is skipped (never
    /// `undefined`-equal) for `indexOf`. An array with a hole must NOT take
    /// the raw-f64 fast path — `ensure_array_numeric_raw_f64` must reject it.
    #[test]
    fn holes_keep_the_generic_undefined_semantics() {
        let mut arr = js_array_alloc(2);
        arr = js_array_push_f64(arr, f64::from_bits(crate::value::TAG_HOLE));
        arr = js_array_push_f64(arr, 1.0);
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        assert_eq!(js_array_includes_jsvalue(arr, undefined, 0.0, 0), 1);
        assert_eq!(js_array_indexOf_jsvalue(arr, undefined, 0.0, 0), -1);
    }

    /// A mixed-kind array (numbers plus a string) must fail the numeric proof
    /// and fall back to the generic per-element walk rather than reporting a
    /// false miss.
    #[test]
    fn mixed_kind_array_falls_back_to_generic_search() {
        let needle_bytes = b"needle";
        let mut arr = js_array_alloc(3);
        arr = js_array_push_f64(arr, 1.0);
        let s1 =
            crate::string::js_string_from_bytes(needle_bytes.as_ptr(), needle_bytes.len() as u32);
        arr = js_array_push_f64(arr, crate::value::js_nanbox_string(s1 as i64));
        arr = js_array_push_f64(arr, 3.0);

        let s2 =
            crate::string::js_string_from_bytes(needle_bytes.as_ptr(), needle_bytes.len() as u32);
        let needle = crate::value::js_nanbox_string(s2 as i64);
        assert_eq!(js_array_indexOf_jsvalue(arr, needle, 0.0, 0), 1);
        assert_eq!(js_array_includes_jsvalue(arr, needle, 0.0, 0), 1);
        assert_eq!(js_array_indexOf_jsvalue(arr, 3.0, 0.0, 0), 2);
        assert_eq!(js_array_includes_jsvalue(arr, 9.0, 0.0, 0), 0);
    }

    /// `fromIndex` (including negative and out-of-range) must still be
    /// honored once the fast path takes over.
    #[test]
    fn from_index_is_honored_by_the_fast_path() {
        let arr = numbers(&[1.0, 2.0, 3.0, 2.0, 1.0]);
        assert_eq!(js_array_indexOf_jsvalue(arr, 2.0, 2.0, 1), 3);
        assert_eq!(js_array_indexOf_jsvalue(arr, 2.0, -2.0, 1), 3);
        assert_eq!(js_array_includes_jsvalue(arr, 1.0, 2.0, 1), 1);
        assert_eq!(js_array_includes_jsvalue(arr, 1.0, f64::INFINITY, 1), 0);
    }

    /// A guaranteed-absent search value must scan the full length and report
    /// a miss; a value present at the first index must early-exit correctly.
    #[test]
    fn full_scan_miss_and_first_index_hit() {
        let arr = numbers(&[10.0, 20.0, 30.0]);
        assert_eq!(js_array_indexOf_jsvalue(arr, 999.0, 0.0, 0), -1);
        assert_eq!(js_array_includes_jsvalue(arr, 999.0, 0.0, 0), 0);
        assert_eq!(js_array_indexOf_jsvalue(arr, 10.0, 0.0, 0), 0);
    }

    /// A non-numeric search value against a proven-numeric array can never
    /// match — exercises the fast path's own early-return branch (distinct
    /// from the hole/undefined case above, which must NOT take this path).
    #[test]
    fn non_numeric_search_value_against_numeric_array_never_matches() {
        let arr = numbers(&[1.0, 2.0, 3.0]);
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        assert_eq!(js_array_indexOf_jsvalue(arr, undefined, 0.0, 0), -1);
        assert_eq!(js_array_includes_jsvalue(arr, undefined, 0.0, 0), 0);
    }
}
