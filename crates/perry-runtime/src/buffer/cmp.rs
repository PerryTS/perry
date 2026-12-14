use super::*;

/// Strip POINTER_TAG NaN-box bits from a buffer-pointer-like u64. Returns
/// the raw heap address as usize. Returns 0 if the input is below the heap.
pub fn unbox_buffer_ptr(bits: u64) -> usize {
    let top16 = bits >> 48;
    let raw = if top16 >= 0x7FF8 {
        bits & 0x0000_FFFF_FFFF_FFFF
    } else {
        bits
    };
    if raw < 0x1000 {
        0
    } else {
        raw as usize
    }
}

/// Compare two buffers for equality
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_equals(
    buf1_ptr: *const BufferHeader,
    buf2_ptr: *const BufferHeader,
) -> i32 {
    let p1 = unbox_buffer_ptr(buf1_ptr as u64) as *const BufferHeader;
    let p2 = unbox_buffer_ptr(buf2_ptr as u64) as *const BufferHeader;
    if p1.is_null() && p2.is_null() {
        return 1;
    }
    if p1.is_null() || p2.is_null() {
        return 0;
    }

    super::bytes::no_gc(|scope| {
        let a =
            super::bytes::bytes(crate::value::js_nanbox_pointer(p1 as i64), scope).unwrap_or(&[]);
        let b =
            super::bytes::bytes(crate::value::js_nanbox_pointer(p2 as i64), scope).unwrap_or(&[]);
        i32::from(a == b)
    })
}

/// Lexicographic compare of two buffers (Buffer.compare semantics).
/// Returns -1, 0, or 1 (i32).
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_compare(a: *const BufferHeader, b: *const BufferHeader) -> i32 {
    let pa = unbox_buffer_ptr(a as u64) as *const BufferHeader;
    let pb = unbox_buffer_ptr(b as u64) as *const BufferHeader;
    if pa.is_null() && pb.is_null() {
        return 0;
    }
    if pa.is_null() {
        return -1;
    }
    if pb.is_null() {
        return 1;
    }
    super::bytes::no_gc(|scope| {
        let a =
            super::bytes::bytes(crate::value::js_nanbox_pointer(pa as i64), scope).unwrap_or(&[]);
        let b =
            super::bytes::bytes(crate::value::js_nanbox_pointer(pb as i64), scope).unwrap_or(&[]);
        ordering(a.cmp(b))
    })
}

/// Lexicographic compare over Node's range-argument form:
/// `buf.compare(target, targetStart, targetEnd, sourceStart, sourceEnd)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_compare_range(
    a: *const BufferHeader,
    b: *const BufferHeader,
    target_start: i32,
    target_end: i32,
    source_start: i32,
    source_end: i32,
) -> i32 {
    let pa = unbox_buffer_ptr(a as u64) as *const BufferHeader;
    let pb = unbox_buffer_ptr(b as u64) as *const BufferHeader;
    if pa.is_null() && pb.is_null() {
        return 0;
    }
    if pa.is_null() {
        return -1;
    }
    if pb.is_null() {
        return 1;
    }
    let result = super::bytes::no_gc(|scope| {
        let a =
            super::bytes::bytes(crate::value::js_nanbox_pointer(pa as i64), scope).unwrap_or(&[]);
        let b =
            super::bytes::bytes(crate::value::js_nanbox_pointer(pb as i64), scope).unwrap_or(&[]);
        if target_start < 0
            || target_end < target_start
            || target_end as usize > b.len()
            || source_start < 0
            || source_end < source_start
            || source_end as usize > a.len()
        {
            return None;
        }
        Some(ordering(
            a[source_start as usize..source_end as usize]
                .cmp(&b[target_start as usize..target_end as usize]),
        ))
    });
    result.unwrap_or_else(|| super::numeric::throw_out_of_range())
}

/// An `end` past any buffer: the search runs to the live length.
pub(crate) const SEARCH_TO_END: i64 = i64::MAX;

/// Node's number needle, the byte `(value >>> 0) & 0xff`; `None` for any
/// other value.
fn number_needle_byte(needle: f64) -> Option<u8> {
    let value = crate::value::JSValue::from_bits(needle.to_bits());
    value.is_number().then(|| {
        let n = value.as_number();
        if n.is_finite() {
            n.trunc().rem_euclid(256.0) as u8
        } else {
            0
        }
    })
}

/// Search for a byte sequence in a buffer, before byte `end`. `start`
/// resolves against the whole data, not against `end`.
fn buffer_index_of_bytes(buf: *const BufferHeader, needle: &[u8], start: i64, end: i64) -> i64 {
    if buf.is_null() {
        return -1;
    }
    super::bytes::no_gc(|scope| {
        let data =
            super::bytes::bytes(crate::value::js_nanbox_pointer(buf as i64), scope).unwrap_or(&[]);
        let len = data.len();
        let from = if start < 0 {
            (len as i64 + start).max(0) as usize
        } else {
            (start as usize).min(len)
        };
        let end = end.clamp(0, len as i64) as usize;
        if needle.is_empty() {
            return from.min(end) as i64;
        }
        if needle.len() > end.saturating_sub(from) {
            return -1;
        }
        for i in from..=(end - needle.len()) {
            if &data[i..i + needle.len()] == needle {
                return i as i64;
            }
        }
        -1
    })
}

/// Reverse search for a byte sequence in a buffer, before byte `end`.
/// `start` resolves against the whole data, not against `end`.
fn buffer_last_index_of_bytes(
    buf: *const BufferHeader,
    needle: &[u8],
    start: i64,
    end: i64,
) -> i64 {
    if buf.is_null() {
        return -1;
    }
    super::bytes::no_gc(|scope| {
        let data =
            super::bytes::bytes(crate::value::js_nanbox_pointer(buf as i64), scope).unwrap_or(&[]);
        let len = data.len();
        let end = end.clamp(0, len as i64) as usize;
        if needle.is_empty() {
            let at = if start < 0 {
                (len as i64 + start).clamp(0, len as i64)
            } else {
                (start as usize).min(len) as i64
            };
            return at.min(end as i64);
        }
        if needle.len() > end {
            return -1;
        }
        // A negative `start` counts from the end; one below `-len` leaves no
        // position to search (ECMA-262 %TypedArray%.prototype.lastIndexOf
        // step 7, and Node's `Buffer#lastIndexOf`). Every candidate clamps to
        // `max_start` so the needle window ends by `end`.
        let max_start = end - needle.len();
        let resolved = if start < 0 { len as i64 + start } else { start };
        if resolved < 0 {
            return -1;
        }
        let from = (resolved as usize).min(max_start);
        for i in (0..=from).rev() {
            if &data[i..i + needle.len()] == needle {
                return i as i64;
            }
        }
        -1
    })
}

/// The UTF-16LE encoding tag ([`super::js_encoding_tag_from_value`]).
const ENCODING_UTF16LE: i32 = 6;

/// Node's UTF-16LE search (`SearchString<uint16_t>` behind `IndexOfString` /
/// `IndexOfBuffer`, `src/node_buffer.cc`): both operands are sequences of
/// 2-byte code units, so a match starts at an even byte and an odd trailing
/// byte of either operand takes no part. A string needle resolves the offset
/// against the whole units and rounds an odd forward one up to the next unit;
/// a view needle resolves it against the byte length and rounds it down.
/// The search stops before byte `end`, rounded down to a whole unit.
fn utf16le_search(
    data: &[u8],
    needle: &[u8],
    start: i64,
    end: i64,
    forward: bool,
    needle_is_string: bool,
) -> i64 {
    let len = if needle_is_string {
        data.len() as i64 & !1
    } else {
        data.len() as i64
    };
    let search_end = end.clamp(0, len) & !1;
    let needle_len = needle.len() as i64;
    let mut offset = if start < 0 {
        match len + start {
            resolved if resolved >= 0 => resolved,
            _ if forward || needle_len == 0 => 0,
            _ => return -1,
        }
    } else if start <= len - needle_len {
        start
    } else if needle_len == 0 {
        len
    } else if forward {
        return -1;
    } else {
        len - 1
    };
    if needle_len == 0 {
        return offset.min(search_end);
    }
    if !forward {
        offset = offset.min(search_end - 1);
    } else if needle_is_string {
        offset += offset % 2;
    }
    if offset < 0
        || offset >= search_end
        || needle_len < 2
        || needle_len > search_end
        || (forward && offset + needle_len > search_end)
    {
        return -1;
    }
    let needle = &needle[..needle.len() & !1];
    let last = (search_end as usize - needle.len()) / 2;
    let first = offset as usize / 2;
    let matches = |unit: &usize| data[unit * 2..].starts_with(needle);
    let found = if forward {
        (first..=last).find(matches)
    } else {
        (0..=first.min(last)).rev().find(matches)
    };
    found.map_or(-1, |unit| unit as i64 * 2)
}

/// Search `buf` for `needle` before byte `end`: by UTF-16 code unit under the
/// UTF-16LE encoding, by byte under every other one.
fn buffer_search(
    buf: *const BufferHeader,
    needle: &[u8],
    start: i64,
    end: i64,
    encoding: i32,
    forward: bool,
    needle_is_string: bool,
) -> i64 {
    if encoding == ENCODING_UTF16LE {
        return super::bytes::no_gc(|scope| {
            let data = super::bytes::bytes(crate::value::js_nanbox_pointer(buf as i64), scope)
                .unwrap_or(&[]);
            utf16le_search(data, needle, start, end, forward, needle_is_string)
        });
    }
    if forward {
        buffer_index_of_bytes(buf, needle, start, end)
    } else {
        buffer_last_index_of_bytes(buf, needle, start, end)
    }
}

/// The needle bytes of an SSO (inline short string) needle under `encoding`,
/// or `None` when `needle` is not an SSO string.
fn sso_needle_bytes(needle: f64, encoding: i32) -> Option<Vec<u8>> {
    if !crate::value::JSValue::from_bits(needle.to_bits()).is_short_string() {
        return None;
    }
    let str_ptr =
        crate::value::js_get_string_pointer_unified(needle) as usize as *const StringHeader;
    if str_ptr.is_null() {
        return None;
    }
    let owned = unsafe { crate::string::OwnedStringBytes::copy_from_header(str_ptr) };
    Some(super::from::buffer_string_bytes_for_encoding(
        owned.as_bytes(),
        encoding,
    ))
}

fn buffer_search_needle_with_encoding(
    buf: *const BufferHeader,
    needle: f64,
    encoding: i32,
) -> Option<Vec<u8>> {
    if buf.is_null() {
        return None;
    }
    let needle_bits = needle.to_bits();
    let top16 = needle_bits >> 48;
    let is_number = crate::value::JSValue::from_bits(needle_bits).is_number();
    // #11430: an SSO short string carries its bytes inline (no heap header),
    // so it must be materialized before the heap-string branch can read it.
    if let Some(bytes) = sso_needle_bytes(needle, encoding) {
        return Some(bytes);
    }

    let raw_ptr = if top16 >= 0x7FF8 && !is_number {
        (needle_bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if top16 == 0 && needle_bits >= 0x1000 && super::header_is_owned(needle_bits as usize) {
        // Raw word: the allocator vouches before the brand read (#10694).
        needle_bits as usize
    } else {
        0
    };
    if raw_ptr != 0 && is_registered_buffer(raw_ptr) {
        return super::bytes::no_gc(|scope| {
            super::bytes::bytes(crate::value::js_nanbox_pointer(raw_ptr as i64), scope)
                .ok()
                .map(<[u8]>::to_vec)
        });
    }
    if top16 == 0x7FFF {
        let str_ptr = (needle_bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader;
        if !str_ptr.is_null() {
            return unsafe {
                let len = (*str_ptr).byte_len as usize;
                let data_ptr = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
                let bytes = std::slice::from_raw_parts(data_ptr, len);
                let decoded = super::from::buffer_string_bytes_for_encoding(bytes, encoding);
                Some(decoded)
            };
        }
    }
    number_needle_byte(needle).map(|byte| vec![byte])
}

/// `buf.indexOf(needle, start?)` where `needle` is a string, buffer,
/// or numeric byte value (NaN-boxed value).
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_index_of(buf_ptr: f64, needle: f64, start: i64) -> i64 {
    js_buffer_index_of_enc(buf_ptr, needle, start, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_index_of_enc(
    buf_ptr: f64,
    needle: f64,
    start: i64,
    encoding: i32,
) -> i64 {
    buffer_index_of_in(buf_ptr, needle, start, SEARCH_TO_END, encoding)
}

/// [`js_buffer_index_of_enc`] before byte `end`.
pub(crate) fn buffer_index_of_in(
    buf_ptr: f64,
    needle: f64,
    start: i64,
    end: i64,
    encoding: i32,
) -> i64 {
    let buf = unbox_buffer_ptr(buf_ptr.to_bits()) as *const BufferHeader;
    if buf.is_null() {
        return -1;
    }
    let needle_bits = needle.to_bits();
    let top16 = needle_bits >> 48;
    let is_number = crate::value::JSValue::from_bits(needle_bits).is_number();
    if let Some(bytes) = sso_needle_bytes(needle, encoding) {
        return buffer_search(buf, &bytes, start, end, encoding, true, true);
    }

    // Buffer needle (POINTER_TAG-boxed or raw)
    let raw_ptr = if top16 >= 0x7FF8 && !is_number {
        (needle_bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if top16 == 0 && needle_bits >= 0x1000 && super::header_is_owned(needle_bits as usize) {
        // Raw word: the allocator vouches before the brand read (#10694).
        needle_bits as usize
    } else {
        0
    };
    if raw_ptr != 0 && is_registered_buffer(raw_ptr) {
        return super::bytes::no_gc(|scope| {
            let needle =
                super::bytes::bytes(crate::value::js_nanbox_pointer(raw_ptr as i64), scope)
                    .unwrap_or(&[]);
            buffer_search(buf, needle, start, end, encoding, true, false)
        });
    }
    // String needle (STRING_TAG-boxed)
    if top16 == 0x7FFF {
        let str_ptr = (needle_bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader;
        if !str_ptr.is_null() {
            unsafe {
                let len = (*str_ptr).byte_len as usize;
                let data_ptr = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
                let bytes = std::slice::from_raw_parts(data_ptr, len);
                let decoded = super::from::buffer_string_bytes_for_encoding(bytes, encoding);
                return buffer_search(buf, &decoded, start, end, encoding, true, true);
            }
        }
    }
    match number_needle_byte(needle) {
        Some(byte) => buffer_index_of_bytes(buf, &[byte], start, end),
        None => -1,
    }
}

/// `buf.lastIndexOf(needle, start?)` where `needle` is a string, buffer,
/// or numeric byte value (NaN-boxed value).
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_last_index_of(buf_ptr: f64, needle: f64, start: i64) -> i64 {
    js_buffer_last_index_of_enc(buf_ptr, needle, start, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_last_index_of_enc(
    buf_ptr: f64,
    needle: f64,
    start: i64,
    encoding: i32,
) -> i64 {
    buffer_last_index_of_in(buf_ptr, needle, start, SEARCH_TO_END, encoding)
}

/// [`js_buffer_last_index_of_enc`] before byte `end`.
pub(crate) fn buffer_last_index_of_in(
    buf_ptr: f64,
    needle: f64,
    start: i64,
    end: i64,
    encoding: i32,
) -> i64 {
    let buf = unbox_buffer_ptr(buf_ptr.to_bits()) as *const BufferHeader;
    let Some(bytes) = buffer_search_needle_with_encoding(buf, needle, encoding) else {
        return -1;
    };
    let value = crate::value::JSValue::from_bits(needle.to_bits());
    let encoding = if value.is_number() { 0 } else { encoding };
    buffer_search(
        buf,
        &bytes,
        start,
        end,
        encoding,
        false,
        value.is_any_string(),
    )
}

/// `buf.includes(needle, start?)` — boolean i32.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_includes(buf_ptr: f64, needle: f64, start: i64) -> i32 {
    if js_buffer_index_of(buf_ptr, needle, start) >= 0 {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_includes_enc(
    buf_ptr: f64,
    needle: f64,
    start: i64,
    encoding: i32,
) -> i32 {
    if js_buffer_index_of_enc(buf_ptr, needle, start, encoding) >= 0 {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_to_json(buf_ptr: f64) -> f64 {
    let buf = unbox_buffer_ptr(buf_ptr.to_bits()) as *const BufferHeader;
    let source = (!buf.is_null()).then(|| {
        super::bytes::ReadLease::new(crate::value::js_nanbox_pointer(buf as i64)).unwrap()
    });
    let handles = crate::gc::RuntimeHandleScope::new();
    let obj = handles.root_raw_mut_ptr(crate::object::js_object_alloc(0, 2));
    {
        // The value is rooted across the key's allocation, which can move it.
        let type_val = handles.root_nanbox_f64(f64::from_bits(
            crate::JSValue::string_ptr(crate::string::js_string_from_bytes(b"Buffer".as_ptr(), 6))
                .bits(),
        ));
        let type_key = crate::string::js_string_from_bytes(b"type".as_ptr(), 4);
        obj.with_mut_ptr(|obj| {
            crate::object::js_object_set_field_by_name(obj, type_key, type_val.get_nanbox_f64())
        });

        let arr = handles.root_raw_mut_ptr(crate::array::js_array_alloc(0));
        if let Some(source) = source.as_ref() {
            for byte in source.iter() {
                let grown = arr.with_mut_ptr(|a| crate::array::js_array_push_f64(a, *byte as f64));
                arr.set_raw_mut_ptr(grown);
            }
        }
        let data_key = crate::string::js_string_from_bytes(b"data".as_ptr(), 4);
        let data = arr.with_mut_ptr::<ArrayHeader, _>(|a| {
            f64::from_bits(crate::JSValue::pointer(a as *mut u8).bits())
        });
        obj.with_mut_ptr(|obj| crate::object::js_object_set_field_by_name(obj, data_key, data));
    }
    obj.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        f64::from_bits(crate::JSValue::pointer(obj as *mut u8).bits())
    })
}

fn ordering(order: std::cmp::Ordering) -> i32 {
    match order {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `[7, 8, 7]` as a registered `Uint8Array`, NaN-boxed as a receiver.
    fn subject() -> f64 {
        view(&[7.0, 8.0, 7.0])
    }

    fn view(values: &[f64]) -> f64 {
        let arr = crate::array::js_array_from_f64(values.as_ptr(), values.len() as u32);
        let buf = crate::buffer::js_uint8array_new(crate::value::js_nanbox_pointer(arr as i64));
        f64::from_bits(crate::value::JSValue::pointer(buf as *const u8).bits())
    }

    #[test]
    fn last_index_of_start_below_minus_len_searches_nothing() {
        let _serialized = crate::array::test_serialize();
        let buf = subject();
        assert_eq!(js_buffer_last_index_of(buf, 7.0, -10), -1);
        assert_eq!(js_buffer_last_index_of(buf, 7.0, -4), -1);
        assert_eq!(js_buffer_last_index_of(buf, 7.0, i64::MIN), -1);
        // `-len` is still index 0, and in-range negatives count from the end.
        assert_eq!(js_buffer_last_index_of(buf, 7.0, -3), 0);
        assert_eq!(js_buffer_last_index_of(buf, 7.0, -1), 2);
        assert_eq!(js_buffer_last_index_of(buf, 7.0, 10), 2);
    }

    #[test]
    fn last_index_of_multi_byte_needle_clamps_a_negative_start() {
        let _serialized = crate::array::test_serialize();
        let buf = buffer_ptr(subject());
        // `len + start` lands past `len - needle.len()`; the window must not
        // run off the end of the data.
        assert_eq!(last_bytes(buf, &[7, 8], -1), 0);
        assert_eq!(last_bytes(buf, &[8, 7], -1), 1);
        assert_eq!(last_bytes(buf, &[7, 8], -4), -1);
        // An empty needle keeps Node's clamp-to-zero answer.
        assert_eq!(last_bytes(buf, &[], -10), 0);
    }

    #[test]
    fn byte_search_stops_before_end() {
        let _serialized = crate::array::test_serialize();
        let buf = buffer_ptr(subject());
        // `[7, 8, 7]`: an occurrence must end by `end`; `start` still resolves
        // against the whole data.
        assert_eq!(buffer_index_of_bytes(buf, &[7], 1, 2), -1);
        assert_eq!(buffer_index_of_bytes(buf, &[7], 1, 3), 2);
        assert_eq!(buffer_index_of_bytes(buf, &[8, 7], 0, 2), -1);
        assert_eq!(buffer_index_of_bytes(buf, &[7], -1, 2), -1);
        assert_eq!(buffer_index_of_bytes(buf, &[], 3, 1), 1);
        assert_eq!(buffer_last_index_of_bytes(buf, &[7], 2, 2), 0);
        assert_eq!(buffer_last_index_of_bytes(buf, &[7, 8], 2, 1), -1);
        assert_eq!(buffer_last_index_of_bytes(buf, &[7], 2, 0), -1);
        assert_eq!(buffer_last_index_of_bytes(buf, &[], 3, 2), 2);
    }

    #[test]
    fn number_needle_is_the_unsigned_low_byte() {
        let _serialized = crate::array::test_serialize();
        let buf = view(&[0.0, 255.0, 1.0]);
        // `(value >>> 0) & 0xff`: -255 is 1, -1.5 is 255, ±Infinity is 0.
        assert_eq!(js_buffer_index_of(buf, -255.0, 0), 2);
        assert_eq!(js_buffer_index_of(buf, -1.5, 0), 1);
        assert_eq!(js_buffer_last_index_of(buf, f64::INFINITY, 10), 0);
        assert_eq!(js_buffer_index_of(buf, f64::NEG_INFINITY, 0), 0);
    }

    #[test]
    fn utf16le_search_compares_code_units() {
        // The unit `61 00` occurs at byte 1 (misaligned) and at byte 4.
        let data = [0x00, 0x61, 0x00, 0x62, 0x61, 0x00, 0x61];
        let a = [0x61, 0x00];
        assert_eq!(utf16(&data, &a, 0, true, false), 4);
        assert_eq!(utf16(&data, &a, 6, false, false), 4);
        assert_eq!(utf16(&data, &a, 3, false, false), -1);
        assert_eq!(utf16(&data, &[0x00, 0x62], 0, true, false), 2);
        // An odd forward offset rounds up for a string, down for a view.
        assert_eq!(utf16(&data, &[0x00, 0x62], 3, true, true), -1);
        assert_eq!(utf16(&data, &[0x00, 0x62], 3, true, false), 2);
        // Odd trailing bytes take no part; a lone byte is no unit.
        assert_eq!(utf16(&data, &[0x61, 0x00, 0x77], 0, true, false), 4);
        assert_eq!(utf16(&data, &[0x00, 0x62, 0x77], 0, true, false), 2);
        assert_eq!(utf16(&data, &[0x61], 0, true, false), -1);
        // A negative offset counts from the last whole unit for a string, from
        // the last byte for a view.
        assert_eq!(utf16(&data, &a, -2, true, true), 4);
        assert_eq!(utf16(&data, &a, -2, true, false), -1);
        // An empty needle answers the offset, clamped to whole units.
        assert_eq!(utf16(&data, &[], 3, true, false), 3);
        assert_eq!(utf16(&data, &[], 7, true, false), 6);
        assert_eq!(utf16(&[], &a, 0, false, false), -1);
        assert_eq!(utf16(&[], &[], -1, false, false), 0);
        // `end` bounds the units searched and rounds down to a whole unit.
        assert_eq!(utf16le_search(&data, &a, 0, 5, true, false), -1);
        assert_eq!(utf16le_search(&data, &a, 0, 6, true, false), 4);
        assert_eq!(utf16le_search(&data, &a, 6, 5, false, false), -1);
        assert_eq!(utf16le_search(&data, &[], 6, 3, true, true), 2);
        assert_eq!(utf16le_search(&data, &[], 7, 3, false, false), 2);
    }

    #[test]
    fn utf16le_search_answers_offsets_past_i32() {
        // Zeroed pages stay untouched; the search reads only the tail.
        let at = 1i64 << 31;
        let mut data = vec![0u8; at as usize + 4];
        data[at as usize] = 0x61;
        let a = [0x61, 0x00];
        assert_eq!(utf16(&data, &a, at, true, false), at);
        assert_eq!(utf16(&data, &a, -4, true, false), at);
        assert_eq!(utf16(&data, &a, i64::MAX, false, false), at);
        assert_eq!(utf16(&data, &a, i64::MAX, true, false), -1);
    }

    fn last_bytes(buf: *const BufferHeader, needle: &[u8], start: i64) -> i64 {
        buffer_last_index_of_bytes(buf, needle, start, SEARCH_TO_END)
    }

    fn utf16(data: &[u8], needle: &[u8], start: i64, forward: bool, string: bool) -> i64 {
        utf16le_search(data, needle, start, SEARCH_TO_END, forward, string)
    }

    fn buffer_ptr(boxed: f64) -> *const BufferHeader {
        unbox_buffer_ptr(boxed.to_bits()) as *const BufferHeader
    }
}
