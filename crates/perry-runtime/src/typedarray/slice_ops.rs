//! `%TypedArray%.prototype` join / slice / reverse / fill / subarray (#3148).
//! Split out of `typedarray/mod.rs`.

use super::*;

use std::ptr;

// #3148: %TypedArray%.prototype join / slice / reverse / fill / subarray.
// (reduce/reduceRight/copyWithin/set_from/findIndex live elsewhere — added separately.)
/// `ta.join(sep?)` — Number→String each element (Node formatting), joined by
/// `sep` (default ","). Returns a heap StringHeader.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_join(
    ta: *const TypedArrayHeader,
    separator: *const crate::string::StringHeader,
) -> *mut crate::string::StringHeader {
    use crate::string::js_string_from_bytes;
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return js_string_from_bytes(b"".as_ptr(), 0);
    }
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize);
        join_elements(ta, separator, len, len)
    }
}

unsafe fn join_elements(
    ta: *const TypedArrayHeader,
    separator: *const crate::string::StringHeader,
    len: usize,
    current: usize,
) -> *mut crate::string::StringHeader {
    use crate::string::{StringHeader, js_string_from_bytes};
    if len == 0 {
        return js_string_from_bytes(ptr::null(), 0);
    }
    let kind = crate::typedarray::element_kind(ta);
    // Owned: a BigInt element read allocates, and the separator has no root.
    let sep_str = if separator.is_null() {
        ",".to_owned()
    } else {
        let sep_len = (*separator).byte_len as usize;
        let sep_data = (separator as *const u8).add(std::mem::size_of::<StringHeader>());
        std::str::from_utf8_unchecked(std::slice::from_raw_parts(sep_data, sep_len)).to_owned()
    };
    let mut result = String::new();
    let present = len.min(current);
    for i in 0..present {
        if i > 0 {
            result.push_str(&sep_str);
        }
        result.push_str(&super::format::format_typed_value(
            kind,
            load_at(ta, i),
            false,
        ));
    }
    // Lost elements read as undefined and contribute only separators.
    for _ in present.max(1)..len {
        result.push_str(&sep_str);
    }
    let ret = js_string_from_bytes(result.as_ptr(), result.len() as u32);
    std::hint::black_box(&result);
    drop(result);
    ret
}

/// `ta.join(sepValue)` — NaN-boxed-separator entry point mirroring
/// `js_array_join_value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_join_value(
    ta: *const TypedArrayHeader,
    separator_value: f64,
) -> *mut crate::string::StringHeader {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() || separator_value.to_bits() == crate::value::TAG_UNDEFINED {
        return js_typed_array_join(ta, ptr::null());
    }
    let len = unsafe { crate::buffer::store::validated_length(ta as usize) };
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_raw_const_ptr(ta);
    let separator = {
        // `ToString(separator)`: a Symbol separator is a TypeError (§7.1.17),
        // not a "Symbol(…)" rendering.
        if unsafe { crate::symbol::js_is_symbol(separator_value) } != 0 {
            throw_type_error(b"Cannot convert a Symbol value to a string");
        }
        crate::value::js_jsvalue_to_string(separator_value) as *const crate::string::StringHeader
    };
    unsafe {
        receiver.with_const_ptr::<TypedArrayHeader, _>(|ta| {
            let current = crate::buffer::store::length(ta as usize);
            join_elements(ta, separator, len, current)
        })
    }
}

/// `ta.slice(start, end?)` — returns a NEW same-kind TypedArray with the
/// selected elements. Mirrors `js_array_slice` index normalization.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_slice(
    ta: *const TypedArrayHeader,
    start: i32,
    end: i32,
) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return typed_array_alloc(KIND_FLOAT64, 0);
    }
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize) as i32;
        slice_with_length(ta, len, start, end)
    }
}

/// `ta.slice(start, end)` on the arguments as the program gave them, an absent
/// one as `undefined` (%TypedArray%.prototype.slice, 23.2.3.27): the receiver
/// is validated and its length read, then `start` and `end` are converted.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_slice_value(
    ta: *const TypedArrayHeader,
    start: f64,
    end: f64,
) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return typed_array_alloc(KIND_FLOAT64, 0);
    }
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize) as i32;
        // The conversions run program code that can collect: `end` is read
        // from its root, and the receiver (which does not move) stays alive.
        let scope = crate::gc::RuntimeHandleScope::new();
        scope.root_raw_const_ptr(ta);
        let end = scope.root_nanbox_f64(end);
        // ToIntegerOrInfinity: NaN is 0, and `as` ends at the bounds of i32,
        // which no length passes.
        let integer = |v: f64| crate::builtins::js_number_coerce(v) as i32;
        let start = integer(start);
        let end = end.get_nanbox_f64();
        let end = if crate::value::JSValue::from_bits(end.to_bits()).is_undefined() {
            i32::MAX
        } else {
            integer(end)
        };
        slice_with_length(ta, len, start, end)
    }
}

/// The length witness precedes both observable index conversions.
unsafe fn slice_with_length(
    ta: *const TypedArrayHeader,
    len: i32,
    start: i32,
    end: i32,
) -> *mut TypedArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_raw_const_ptr(ta);
    let kind = crate::typedarray::element_kind(ta);
    let start_idx = if start < 0 {
        (len + start).max(0) as u32
    } else {
        (start as u32).min(len as u32)
    };
    let end_idx = if end == i32::MAX {
        len as u32
    } else if end < 0 {
        (len + end).max(0) as u32
    } else {
        (end as u32).min(len as u32)
    };
    let slice_len = end_idx.saturating_sub(start_idx);
    // 23.2.3.27 step 10: A = TypedArraySpeciesCreate(O, « count »).
    let choice = species::species_constructor(ta as usize, kind);
    let result = species::species_create_length(&choice, kind, slice_len as usize);
    if slice_len > 0 {
        // Species access can detach or shrink the source before the copy.
        let ta = receiver.with_const_ptr::<TypedArrayHeader, _>(|ptr| ptr);
        let live = crate::buffer::store::validated_length(ta as usize);
        let count = (slice_len as usize).min(live.saturating_sub(start_idx as usize));
        if count == 0 {
            return species::result_as_ptr(result);
        }
        if let species::SpeciesChoice::Default = choice {
            // Fast same-kind path: raw byte-copy preserves exact element
            // bits — e.g. Float NaN payloads (`slice/bit-precision`), which
            // a load→f64→store round-trip would canonicalize.
            let out = species::result_as_ptr(result);
            let esz = elem_size_for_kind(kind);
            let src = data_ptr(ta).add(start_idx as usize * esz);
            let dst = data_ptr_mut(out);
            ptr::copy_nonoverlapping(src, dst, count * esz);
        } else {
            species::copy_range_into(result, ta, start_idx as usize, count);
        }
    }
    species::result_as_ptr(result)
}

/// `ta.reverse()` — in-place reversal; returns the same typed array.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_reverse(ta: *mut TypedArrayHeader) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta as *const TypedArrayHeader) as *mut TypedArrayHeader;
    if ta.is_null() {
        return ta;
    }
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize);
        if len <= 1 {
            return ta;
        }
        let mut i = 0usize;
        let mut j = len - 1;
        if bigint::is_bigint_kind(crate::typedarray::element_kind(ta)) {
            while i < j {
                let a = bigint::load_lane(ta, i);
                bigint::store_lane(ta, i, bigint::load_lane(ta, j));
                bigint::store_lane(ta, j, a);
                i += 1;
                j -= 1;
            }
            return ta;
        }
        while i < j {
            let a = load_at(ta, i);
            let b = load_at(ta, j);
            store_at(ta, i, b);
            store_at(ta, j, a);
            i += 1;
            j -= 1;
        }
        ta
    }
}

/// `ta.fill(value, start?, end?)` — in-place fill; returns the same typed
/// array. Follows %TypedArray%.prototype.fill: `value` is converted once
/// (ToNumber / ToBigInt) before `start` and `end`, the range is clamped
/// against the length seen at entry, then the receiver is validated again
/// and the end is clamped to its current length. The elements are written
/// in the array's own element width with the one `store_raw` conversion.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_fill(
    ta: *mut TypedArrayHeader,
    value: f64,
    has_start: i32,
    start: f64,
    has_end: i32,
    end: f64,
) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta as *const TypedArrayHeader) as *mut TypedArrayHeader;
    if ta.is_null() {
        return ta;
    }
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize) as isize;
        let kind = crate::typedarray::element_kind(ta);
        // The conversions run user code that can collect and move objects:
        // everything used after the first one is re-read from a root.
        let scope = crate::gc::RuntimeHandleScope::new();
        let ta_root = scope.root_raw_mut_ptr(ta);
        let start_root = scope.root_nanbox_f64(start);
        let end_root = scope.root_nanbox_f64(end);
        let v_root = scope.root_nanbox_f64(bigint::coerce_for_kind(kind, value));
        // `ToIntegerOrInfinity` + RelativeIndex clamp (NaN/undefined -> 0, a
        // null is the number 0).
        let rel = |x: f64| -> isize {
            let n = jsvalue_to_f64(x);
            let n = if n.is_nan() { 0.0 } else { n };
            let mut idx = if !n.is_finite() {
                if n > 0.0 { len } else { 0 }
            } else {
                n.trunc() as isize
            };
            if idx < 0 {
                idx += len;
            }
            idx.clamp(0, len)
        };
        let is_undef = |x: f64| crate::value::JSValue::from_bits(x.to_bits()).is_undefined();
        let s = if has_start != 0 {
            rel(start_root.get_nanbox_f64())
        } else {
            0
        };
        // An explicit `undefined` end defaults to `len` (spec step 8a), unlike a
        // `null` end which is `ToIntegerOrInfinity(null)` = 0.
        let e = if has_end != 0 && !is_undef(end_root.get_nanbox_f64()) {
            rel(end_root.get_nanbox_f64())
        } else {
            len
        };
        // The conversions can run user code that detaches or resizes the buffer.
        let ta = ta_root.with_mut_ptr::<TypedArrayHeader, _>(|ta_root_ptr| ta_root_ptr);
        let v = v_root.get_nanbox_f64();
        let e = (e as usize).min(crate::buffer::store::validated_length(ta as usize));
        let s = s as usize;
        if s >= e {
            return ta;
        }
        if typed_array_has_shared_backing(ta) {
            // Shared memory keeps the per-element (atomic-width) store.
            for i in s..e {
                store_at(ta, i, v);
            }
            return ta;
        }
        let size = crate::typedarray::elem_size_for_kind(kind);
        let base = data_ptr_mut(ta).add(s * size);
        // Replicate the encoded element across one 64-bit word (the element
        // width divides 8, so every word write keeps the element phase), then
        // fill the byte range with word stores; the tail is one overlapping word.
        let mut word = element_bits(kind, v);
        let mut w = size * 8;
        while w < 64 {
            word |= word << w;
            w *= 2;
        }
        let total = (e - s) * size;
        if size == 1 {
            std::ptr::write_bytes(base, word as u8, total);
        } else if total < 8 {
            let bytes = word.to_le_bytes();
            for i in 0..total {
                *base.add(i) = bytes[i];
            }
        } else {
            let words = total / 8;
            // GC_STORE_AUDIT(POINTER_FREE): encoded element bytes into a typed array's data buffer.
            for i in 0..words {
                (base.add(i * 8) as *mut u64).write_unaligned(word);
            }
            (base.add(total - 8) as *mut u64).write_unaligned(word);
        }
        ta
    }
}

/// Subarray shares the backing buffer. Its constructor checks the original
/// byte offset even when the public byteOffset getter reports zero.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_subarray(
    ta: *const TypedArrayHeader,
    has_begin: i32,
    begin: f64,
    has_end: i32,
    end: f64,
) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() || lookup_typed_array_kind(ta as usize).is_none() {
        return typed_array_alloc(KIND_FLOAT64, 0);
    }
    // `begin`'s conversion can collect: `end` is read from its root, and the
    // receiver (which does not move) stays alive.
    let scope = crate::gc::RuntimeHandleScope::new();
    scope.root_raw_const_ptr(ta);
    let end = scope.root_nanbox_f64(end);
    unsafe {
        let kind = crate::typedarray::element_kind(ta);
        let len = crate::typedarray::element_length(ta) as i32;
        // `ToIntegerOrInfinity` + RelativeIndex clamp. `js_number_coerce`
        // performs `ToNumber` (running a `valueOf`/`Symbol.toPrimitive`, which
        // may throw) — done BEFORE the species lookup, per spec order.
        let norm = |has: i32, v: f64, default: i32| -> i32 {
            // Absent OR explicit `undefined` → the default (begin→0, end→len).
            if has == 0 || crate::value::JSValue::from_bits(v.to_bits()).is_undefined() {
                return default;
            }
            let n = crate::builtins::js_number_coerce(v);
            if n.is_nan() {
                return 0;
            }
            let mut x = if !n.is_finite() {
                if n > 0.0 { len } else { i32::MIN }
            } else {
                n.trunc() as i32
            };
            if x < 0 {
                x = x.saturating_add(len);
            }
            x.clamp(0, len)
        };
        let b = norm(has_begin, begin, 0);
        let e = norm(has_end, end.get_nanbox_f64(), len);
        let count = (e - b).max(0) as u32;
        // 23.2.3.30: SpeciesCreate(O, « buffer, beginByteOffset, newLength »).
        // A subarray is a VIEW sharing the backing buffer (default and custom).
        let choice = species::species_constructor(ta as usize, kind);
        let elem = elem_size_for_kind(kind) as u32;
        // The default result over memory of a fixed size links the owner of
        // that memory; the ArrayBuffer object is made when a program reads
        // `buffer`, and is the same one for every view of the owner. Both
        // bounds were clamped to a length that only a detach changes, and the
        // conversions above may have run one.
        let owner = crate::buffer::store::owner(ta as usize);
        if matches!(choice, species::SpeciesChoice::Default)
            && !crate::buffer::is_detached_buffer(owner)
            && !crate::buffer::is_resizable_buffer(owner)
            && !crate::typedarray_view::is_view_length_tracking(ta as usize)
        {
            let brand = crate::typedarray_hook_slots::type_for_kind(kind);
            let offset = b as u32 * elem;
            return crate::buffer::store::new_view(brand, ta as usize, offset, count, false).cast();
        }
        let buffer = crate::typedarray_view::js_typed_array_backing_buffer(ta);
        let byte_offset =
            crate::buffer::view::lookup(ta as usize).map_or(0, |v| v.offset) + (b as u32) * elem;
        let buffer_val = crate::value::js_nanbox_pointer(buffer as i64);
        let off_val = byte_offset as f64;
        // #10873 (ES2024): a subarray of a length-tracking view taken WITHOUT an
        // `end` is itself length-tracking — it is constructed with no length.
        let end_absent =
            has_end == 0 || crate::value::JSValue::from_bits(end.get_nanbox_u64()).is_undefined();
        let len_val = if end_absent && crate::typedarray_view::is_view_length_tracking(ta as usize)
        {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        } else {
            count as f64
        };
        match choice {
            species::SpeciesChoice::Default => crate::typedarray_view::js_typed_array_view(
                kind as i32,
                buffer_val,
                off_val,
                len_val,
            ),
            species::SpeciesChoice::Custom(c) => {
                let result = species::species_create_args(c, &[buffer_val, off_val, len_val]);
                species::result_as_ptr(result)
            }
        }
    }
}
