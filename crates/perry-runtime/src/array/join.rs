//! `Array.prototype.join`: GC-safe construction directly in StringHeader storage.

use super::join_receivers::{self, Joining};
use super::*;
use crate::gc::RuntimeHandle;
use crate::string::{StringHeader, STRING_FLAG_HAS_LONE_SURROGATES, STRING_FLAG_WTF8_VALIDATED};
use crate::value::{
    short_string_parts, JSValue, POINTER_MASK, STRING_TAG, TAG_HOLE, TAG_UNDEFINED,
};
use std::ptr;

/// Matches Node's `buffer.constants.MAX_STRING_LENGTH`.
const MAX_STRING_LENGTH: u64 = 536_870_888;
/// Avoid a huge speculative allocation for very large or sparse arrays. The
/// builder grows geometrically if the sampled estimate is too small.
const MAX_INITIAL_CAPACITY: u64 = 16 * 1024 * 1024;
const CAPACITY_SAMPLE_SIZE: usize = 32;

#[inline(always)]
unsafe fn array_elements_ptr(arr: *const ArrayHeader) -> *const f64 {
    unsafe { crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64 }
}

#[cold]
fn throw_invalid_string_length() -> ! {
    let message = b"Invalid string length";
    let string = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(string))
}

/// Run an allocating element conversion with the value rooted; the caller
/// roots the receiver.
#[cold]
#[optimize(size)]
#[inline(never)]
fn element_to_string(element_bits: u64) -> *const StringHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let element_handle = scope.root_nanbox_u64(element_bits);
    crate::value::js_jsvalue_to_string(element_handle.get_nanbox_f64())
}

/// Accept the legacy cross-module representation where a real StringHeader is
/// boxed with POINTER_TAG instead of STRING_TAG. Native handle ids and
/// headerless buffer/symbol pointers must be excluded before the GC-header
/// read.
#[inline]
unsafe fn pointer_tagged_string(element_bits: u64) -> Option<*const StringHeader> {
    let value = JSValue::from_bits(element_bits);
    if !value.is_pointer() {
        return None;
    }
    let address = (element_bits & POINTER_MASK) as usize;
    if crate::buffer::is_registered_buffer(address)
        || crate::symbol::js_is_symbol(f64::from_bits(element_bits)) != 0
    {
        return None;
    }
    unsafe { crate::value::addr_class::try_read_gc_header(address) }
        .is_some_and(|header| header.obj_type == crate::gc::GC_TYPE_STRING)
        .then_some(address as *const StringHeader)
}

/// `None` for a growing string too: `element_to_string` gives its header.
#[inline]
unsafe fn direct_string(element_bits: u64) -> Option<*const StringHeader> {
    if crate::value::is_heap_string_bits(element_bits) {
        Some((element_bits & crate::value::POINTER_MASK) as *const StringHeader)
    } else {
        unsafe { pointer_tagged_string(element_bits) }
    }
}

#[derive(Clone, Copy)]
struct WellFormedJoinSize {
    byte_len: u64,
    utf16_len: u64,
    encoding_proof: u32,
}

/// Prove the common dense path contains only directly writable, well-formed
/// values while computing the exact result size. This loop deliberately does
/// no byte decoding and accounts for all separators in one multiplication.
unsafe fn well_formed_join_size(
    arr: *const ArrayHeader,
    separator: *const StringHeader,
    length: u32,
) -> Option<WellFormedJoinSize> {
    let (separator_bytes, separator_utf16) = if separator.is_null() {
        (1u64, 1u64)
    } else {
        if unsafe { (*separator).flags } & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
            return None;
        }
        unsafe { ((*separator).byte_len as u64, (*separator).utf16_len as u64) }
    };
    let repeats = length.saturating_sub(1) as u64;
    let mut size = WellFormedJoinSize {
        byte_len: separator_bytes.saturating_mul(repeats),
        utf16_len: separator_utf16.saturating_mul(repeats),
        encoding_proof: if separator.is_null() || repeats == 0 {
            STRING_FLAG_WTF8_VALIDATED
        } else {
            unsafe { (*separator).flags & STRING_FLAG_WTF8_VALIDATED }
        },
    };
    let elements = unsafe { array_elements_ptr(arr) };

    // The element sums cannot overflow a u64: at most 2^32 elements of at most
    // 2^32 bytes each, plus the separators above (which saturate once).
    let mut byte_total = size.byte_len;
    let mut utf16_total = size.utf16_len;
    let mut proof = size.encoding_proof;
    for index in 0..length as usize {
        let bits = unsafe { (*elements.add(index)).to_bits() };
        // A heap string is the common element: one tag test, one header read.
        if crate::value::is_heap_string_bits(bits) {
            let string = (bits & POINTER_MASK) as *const StringHeader;
            let (flags, blen, ulen) =
                unsafe { ((*string).flags, (*string).byte_len, (*string).utf16_len) };
            // Copying proven pieces preserves canonical encoding because this
            // path excludes surrogate halves. Unknown pieces cannot grant proof.
            if flags & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
                return None;
            }
            proof &= flags;
            byte_total += blen as u64;
            utf16_total += ulen as u64;
            continue;
        }
        if bits == TAG_HOLE {
            continue;
        }
        let value = JSValue::from_bits(bits);
        let (byte_len, utf16_len) = if value.is_short_string() {
            // SSO length counts BYTES. JSON.parse emits SSO values for
            // non-ASCII payloads (including WTF-8 lone-surrogate halves),
            // where the UTF-16 length is shorter than the byte length, so
            // the exact-size proof below would record a wrong utf16_len.
            // Send those to the canonicalizing builder path instead.
            let (len, payload) = short_string_parts(bits);
            let (len, payload) = (len as usize, payload.to_le_bytes());
            if payload[..len].iter().any(|&byte| byte >= 0x80) {
                return None;
            }
            (len as u64, len as u64)
        } else if let Some(string) = unsafe { direct_string(bits) } {
            proof &= unsafe { (*string).flags };
            if unsafe { (*string).flags } & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
                return None;
            }
            unsafe { ((*string).byte_len as u64, (*string).utf16_len as u64) }
        } else if value.is_bool() {
            let len = if value.as_bool() { 4 } else { 5 };
            (len, len)
        } else if value.is_null() || value.is_undefined() {
            continue;
        } else {
            return None;
        };
        byte_total += byte_len;
        utf16_total += utf16_len;
    }
    size.byte_len = byte_total;
    size.utf16_len = utf16_total;
    size.encoding_proof = proof;
    Some(size)
}

/// Exact-size direct writer for the hot well-formed path. After the sole
/// destination allocation, both receiver and separator are re-read from their
/// roots before any payload pointer is used.
/// One copy for its callers: a copy in each is over what LLVM inlines, and it
/// then makes the loop that writes the result a call.
#[inline(never)]
fn try_join_well_formed(
    arr: *const ArrayHeader,
    separator: *const StringHeader,
    length: u32,
) -> Option<*mut StringHeader> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_const_ptr(arr);
    let separator_handle = (!separator.is_null()).then(|| scope.root_string_ptr(separator));
    let size = unsafe { well_formed_join_size(arr, separator, length) }?;
    if size.utf16_len > MAX_STRING_LENGTH || size.byte_len > u32::MAX as u64 {
        throw_invalid_string_length();
    }

    let (result, mut cursor) = crate::string::string_storage_alloc(size.byte_len as u32);
    let mut write_result = #[inline(always)]
    |arr: *const ArrayHeader, separator: *const StringHeader| unsafe {
        let elements = array_elements_ptr(arr);
        let (separator_data, separator_len) = if separator.is_null() {
            (b",".as_ptr(), 1usize)
        } else {
            (
                crate::string::string_data(separator),
                (*separator).byte_len as usize,
            )
        };

        crate::string::init_string_header(
            result,
            size.utf16_len as u32,
            size.byte_len as u32,
            size.byte_len as u32,
            0,
            size.encoding_proof,
        );
        for index in 0..length as usize {
            if index > 0 {
                // GC_STORE_AUDIT(POINTER_FREE): String payloads contain raw bytes, not traced slots.
                if separator_len == 1 {
                    *cursor = *separator_data;
                } else if separator_len != 0 {
                    ptr::copy_nonoverlapping(separator_data, cursor, separator_len);
                }
                cursor = cursor.add(separator_len);
            }

            let bits = (*elements.add(index)).to_bits();
            if crate::value::is_heap_string_bits(bits) {
                let string = (bits & POINTER_MASK) as *const StringHeader;
                let len = (*string).byte_len as usize;
                // A piece is usually a handful of bytes: keep it out of libc.
                crate::string::concat::copy_bytes_small(
                    crate::string::string_data(string),
                    cursor,
                    len,
                );
                cursor = cursor.add(len);
                continue;
            }
            if bits == TAG_HOLE {
                continue;
            }
            let value = JSValue::from_bits(bits);
            // The size pass admitted no growing string.
            if crate::value::is_string_bits(bits) {
                let (len, bytes) = short_string_parts(bits);
                let (len, bytes) = (len as usize, bytes.to_le_bytes());
                ptr::copy_nonoverlapping(bytes.as_ptr(), cursor, len);
                cursor = cursor.add(len);
            } else if let Some(string) = direct_string(bits) {
                let len = (*string).byte_len as usize;
                if len != 0 {
                    ptr::copy_nonoverlapping(crate::string::string_data(string), cursor, len);
                    cursor = cursor.add(len);
                }
            } else if value.is_bool() {
                let bytes = if value.as_bool() {
                    b"true".as_slice()
                } else {
                    b"false".as_slice()
                };
                ptr::copy_nonoverlapping(bytes.as_ptr(), cursor, bytes.len());
                cursor = cursor.add(bytes.len());
            }
        }
        debug_assert_eq!(
            cursor,
            crate::string::string_data(result).add(size.byte_len as usize) as *mut u8
        );
    };
    if let Some(separator_handle) = separator_handle {
        separator_handle.with_const_ptr(|separator| {
            arr_handle.with_const_ptr(|arr| write_result(arr, separator))
        });
    } else {
        arr_handle.with_const_ptr(|arr| write_result(arr, ptr::null()));
    }
    Some(result)
}

/// A rooted, growable StringHeader. Capacity is estimated from a small sample,
/// so ordinary joins allocate once and write each element once. If growth is
/// needed, sources are re-read from their roots after the allocation.
struct DirectJoinBuilder<'scope> {
    result: RuntimeHandle<'scope>,
    current: *mut StringHeader,
    byte_len: u32,
    utf16_len: u64,
    surrogate_count: u64,
    surrogate_pair_count: u64,
    pending_high_surrogate: bool,
    encoding_proof: u32,
}

impl<'scope> DirectJoinBuilder<'scope> {
    fn new(scope: &'scope crate::gc::RuntimeHandleScope, capacity: u32) -> Self {
        let (result, data) = crate::string::string_storage_alloc(capacity);
        unsafe {
            crate::string::init_string_header(result, 0, 0, capacity, 0, 0);
            // Capacity beyond the final byte length is still inside the GC
            // object. Initialize it before a coercion can run the conservative
            // from-space verifier over this private, partially built string.
            ptr::write_bytes(data, 0, capacity as usize);
        }
        Self {
            result: scope.root_nanbox_u64(STRING_TAG | (result as u64 & POINTER_MASK)),
            current: result,
            byte_len: 0,
            utf16_len: 0,
            surrogate_count: 0,
            surrogate_pair_count: 0,
            pending_high_surrogate: false,
            encoding_proof: STRING_FLAG_WTF8_VALIDATED,
        }
    }

    #[inline]
    fn result_ptr(&self) -> *mut StringHeader {
        self.current
    }

    #[inline]
    fn refresh_after_gc(&mut self) {
        self.current = (self.result.get_nanbox_u64() & POINTER_MASK) as *mut StringHeader;
    }

    #[inline]
    fn flags(&self) -> u32 {
        self.encoding_proof
            | if self.surrogate_count > self.surrogate_pair_count.saturating_mul(2) {
                STRING_FLAG_HAS_LONE_SURROGATES
            } else {
                0
            }
    }

    #[inline]
    fn check_utf16_growth(&self, additional: u32) {
        if self.utf16_len.saturating_add(additional as u64) > MAX_STRING_LENGTH {
            throw_invalid_string_length();
        }
    }

    /// Reserve enough raw bytes for the next piece. Raw WTF-8 length is an
    /// upper bound because a high+low surrogate pair shrinks from six bytes to
    /// four when canonicalized.
    fn reserve(&mut self, additional: u32) {
        let required = self.byte_len as u64 + additional as u64;
        if required > u32::MAX as u64 {
            throw_invalid_string_length();
        }
        let current = self.result_ptr();
        let capacity = unsafe { (*current).capacity };
        if required <= capacity as u64 {
            return;
        }

        let new_capacity = required
            .max((capacity as u64).saturating_mul(2))
            .max(64)
            .min(u32::MAX as u64) as u32;
        let (new_result, new_data) = crate::string::string_storage_alloc(new_capacity);

        // Allocation may move the old builder. Re-read it from the root before
        // copying, then publish the replacement in that same root.
        let old_result = (self.result.get_nanbox_u64() & POINTER_MASK) as *mut StringHeader;
        unsafe {
            crate::string::init_string_header(
                new_result,
                self.utf16_len as u32,
                self.byte_len,
                new_capacity,
                0,
                self.flags(),
            );
            ptr::write_bytes(new_data, 0, new_capacity as usize);
            if self.byte_len != 0 {
                // GC_STORE_AUDIT(POINTER_FREE): Builder growth copies raw string payload bytes.
                ptr::copy_nonoverlapping(
                    crate::string::string_data(old_result),
                    new_data,
                    self.byte_len as usize,
                );
            }
        }
        self.result
            .set_nanbox_u64(STRING_TAG | (new_result as u64 & POINTER_MASK));
        self.current = new_result;
    }

    #[inline]
    unsafe fn publish_header(&self) {
        let result = self.result_ptr();
        unsafe {
            (*result).utf16_len = self.utf16_len as u32;
            (*result).byte_len = self.byte_len;
            (*result).flags = self.flags();
        }
    }

    /// Write a piece after `reserve(byte_len)` and the UTF-16 limit check.
    /// WTF-8 surrogate halves are canonicalized across empty element and
    /// separator boundaries in place.
    unsafe fn write_prepared_piece(
        &mut self,
        data: *const u8,
        byte_len: u32,
        utf16_len: u32,
        flags: u32,
    ) {
        self.utf16_len += utf16_len as u64;
        if byte_len == 0 {
            return;
        }
        // This builder repairs surrogate seams. Intersect the existing proof
        // for all nonempty pieces; arbitrary raw payloads remain unproven.
        self.encoding_proof &= flags;

        let result = self.result_ptr();
        let output = crate::string::string_data(result) as *mut u8;
        if flags & STRING_FLAG_HAS_LONE_SURROGATES == 0 {
            unsafe {
                // GC_STORE_AUDIT(POINTER_FREE): String payloads contain raw bytes, not traced slots.
                ptr::copy_nonoverlapping(
                    data,
                    output.add(self.byte_len as usize),
                    byte_len as usize,
                );
            }
            self.byte_len += byte_len;
            self.pending_high_surrogate = false;
            return;
        }

        let bytes = unsafe { std::slice::from_raw_parts(data, byte_len as usize) };
        let mut index = 0;
        while index < bytes.len() {
            let remaining = &bytes[index..];
            if remaining.len() >= 3 && remaining[0] == 0xED && (0xA0..=0xAF).contains(&remaining[1])
            {
                unsafe {
                    // GC_STORE_AUDIT(POINTER_FREE): WTF-8 code units are raw string payload bytes.
                    ptr::copy_nonoverlapping(
                        remaining.as_ptr(),
                        output.add(self.byte_len as usize),
                        3,
                    );
                }
                self.byte_len += 3;
                self.surrogate_count += 1;
                self.pending_high_surrogate = true;
                index += 3;
            } else if remaining.len() >= 3
                && remaining[0] == 0xED
                && (0xB0..=0xBF).contains(&remaining[1])
            {
                self.surrogate_count += 1;
                if self.pending_high_surrogate {
                    let high_pos = self.byte_len as usize - 3;
                    let high = unsafe { std::slice::from_raw_parts(output.add(high_pos), 3) };
                    let high_code_unit = ((high[0] as u32 & 0x0F) << 12)
                        | ((high[1] as u32 & 0x3F) << 6)
                        | (high[2] as u32 & 0x3F);
                    let low_code_unit = ((remaining[0] as u32 & 0x0F) << 12)
                        | ((remaining[1] as u32 & 0x3F) << 6)
                        | (remaining[2] as u32 & 0x3F);
                    let code_point =
                        0x10000 + ((high_code_unit - 0xD800) << 10) + (low_code_unit - 0xDC00);
                    let mut encoded = [0u8; 4];
                    let encoded = unsafe { char::from_u32_unchecked(code_point) }
                        .encode_utf8(&mut encoded)
                        .as_bytes();
                    unsafe {
                        // GC_STORE_AUDIT(POINTER_FREE): Canonical UTF-8 is raw string payload data.
                        ptr::copy_nonoverlapping(encoded.as_ptr(), output.add(high_pos), 4);
                    }
                    self.byte_len += 1;
                    self.surrogate_pair_count += 1;
                } else {
                    unsafe {
                        // GC_STORE_AUDIT(POINTER_FREE): WTF-8 code units are raw string payload bytes.
                        ptr::copy_nonoverlapping(
                            remaining.as_ptr(),
                            output.add(self.byte_len as usize),
                            3,
                        );
                    }
                    self.byte_len += 3;
                }
                self.pending_high_surrogate = false;
                index += 3;
            } else {
                unsafe {
                    *output.add(self.byte_len as usize) = remaining[0];
                }
                self.byte_len += 1;
                self.pending_high_surrogate = false;
                index += 1;
            }
        }
    }

    fn append_static(&mut self, bytes: &'static [u8]) {
        let len = bytes.len() as u32;
        self.check_utf16_growth(len);
        self.reserve(len);
        unsafe { self.write_prepared_piece(bytes.as_ptr(), len, len, STRING_FLAG_WTF8_VALIDATED) };
    }

    fn append_sso(&mut self, bits: u64) {
        let (len, bytes) = short_string_parts(bits);
        let bytes = bytes.to_le_bytes();
        let payload = &bytes[..len as usize];
        // SSO length counts BYTES; JSON.parse emits non-ASCII (and WTF-8
        // lone-surrogate) SSO payloads. Derive the true UTF-16 unit count,
        // and flag surrogate halves so write_prepared_piece canonicalizes
        // them against adjacent pieces.
        let (utf16_len, flags) = if payload.iter().all(|&byte| byte < 0x80) {
            (len, STRING_FLAG_WTF8_VALIDATED)
        } else {
            (
                crate::string::compute_utf16_len_wtf8(payload),
                if crate::string::bytes_have_lone_surrogate(payload) {
                    STRING_FLAG_HAS_LONE_SURROGATES
                } else {
                    0
                },
            )
        };
        self.check_utf16_growth(utf16_len);
        self.reserve(len);
        unsafe { self.write_prepared_piece(bytes.as_ptr(), len, utf16_len, flags) };
    }

    /// Append one number's canonical JS text. Number formatting cannot run
    /// user code, so this never collects and needs no re-rooting. Without it
    /// every numeric element paid a per-element handle scope plus a GC string
    /// allocation in `element_to_string` (measured 2.7x the retired
    /// instructions of the buffered join on a numbers-only sweep).
    fn append_number(&mut self, n: f64) {
        let mut itoa_buf = itoa::Buffer::new();
        let text: &str = if n == 0.0 {
            "0"
        } else if n.fract() == 0.0 && n.abs() < 1e15 {
            itoa_buf.format(n as i64)
        } else {
            // NaN / Infinity / fractional / extreme magnitudes: the shared
            // formatter, so join output matches String(n) exactly.
            let owned = crate::string::js_format_f64(n);
            self.append_ascii_text(owned.as_bytes());
            return;
        };
        self.append_ascii_text(text.as_bytes());
    }

    /// Append pure-ASCII bytes owned outside the GC heap.
    fn append_ascii_text(&mut self, bytes: &[u8]) {
        debug_assert!(bytes.iter().all(|&byte| byte < 0x80));
        let len = bytes.len() as u32;
        self.check_utf16_growth(len);
        self.reserve(len);
        unsafe { self.write_prepared_piece(bytes.as_ptr(), len, len, STRING_FLAG_WTF8_VALIDATED) };
    }

    fn append_separator(&mut self, separator: RuntimeHandle<'scope>) {
        let (byte_len, utf16_len, flags) =
            separator.with_const_ptr::<StringHeader, _>(|source| unsafe {
                ((*source).byte_len, (*source).utf16_len, (*source).flags)
            });
        self.check_utf16_growth(utf16_len);
        self.reserve(byte_len);
        separator.with_const_ptr::<StringHeader, _>(|source| unsafe {
            self.write_prepared_piece(
                crate::string::string_data(source),
                byte_len,
                utf16_len,
                flags,
            )
        });
    }

    fn append_rooted_string(&mut self, source: *const StringHeader) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let source = scope.root_string_ptr(source);
        let (byte_len, utf16_len, flags) =
            source.with_const_ptr::<StringHeader, _>(|current| unsafe {
                ((*current).byte_len, (*current).utf16_len, (*current).flags)
            });
        self.check_utf16_growth(utf16_len);
        self.reserve(byte_len);
        source.with_const_ptr::<StringHeader, _>(|current| unsafe {
            self.write_prepared_piece(
                crate::string::string_data(current),
                byte_len,
                utf16_len,
                flags,
            )
        });
    }

    fn append_array_string(
        &mut self,
        array: &RootedIterArray<'_>,
        index: usize,
        source: *const StringHeader,
    ) {
        let (byte_len, utf16_len, flags) =
            unsafe { ((*source).byte_len, (*source).utf16_len, (*source).flags) };
        self.check_utf16_growth(utf16_len);
        self.reserve(byte_len);

        // Growth may move both the array and the string in its slot. Re-read
        // the slot after reserving instead of retaining the old payload ptr.
        unsafe {
            let bits = (*array_elements_ptr(array.arr()).add(index)).to_bits();
            let source = direct_string(bits)
                .expect("direct join string slot changed during a GC-only window");
            debug_assert_eq!((*source).byte_len, byte_len);
            self.write_prepared_piece(
                crate::string::string_data(source),
                byte_len,
                utf16_len,
                flags,
            )
        }
    }

    fn finish(self) -> *mut StringHeader {
        unsafe { self.publish_header() };
        self.result_ptr()
    }
}

#[inline]
unsafe fn estimated_element_bytes(bits: u64) -> u32 {
    if bits == TAG_HOLE {
        return 0;
    }
    let value = JSValue::from_bits(bits);
    if let Some(string) = unsafe { direct_string(bits) } {
        unsafe { (*string).byte_len }
    } else if value.is_short_string() {
        value.short_string_len() as u32
    } else if value.is_bool() {
        if value.as_bool() {
            4
        } else {
            5
        }
    } else if value.is_null() || value.is_undefined() {
        0
    } else {
        // Numbers and ordinary object stringifications are commonly short.
        8
    }
}

/// Estimate once from a bounded prefix. The 12.5% slack absorbs modest
/// variance while keeping peak memory below the old Rust String + copied GC
/// String pair. No getter or user coercion is invoked during sampling.
unsafe fn estimate_initial_capacity(
    arr: *const ArrayHeader,
    separator: *const StringHeader,
    length: u32,
    exotic: bool,
) -> u32 {
    let separator_len = if separator.is_null() {
        1
    } else {
        unsafe { (*separator).byte_len as u64 }
    };
    let separator_bytes = separator_len.saturating_mul(length.saturating_sub(1) as u64);

    let element_bytes = if exotic {
        (length as u64).saturating_mul(8)
    } else {
        let sample_len = (length as usize).min(CAPACITY_SAMPLE_SIZE);
        if sample_len == 0 {
            0
        } else {
            let elements = unsafe { array_elements_ptr(arr) };
            let mut sample_bytes = 0u64;
            for index in 0..sample_len {
                let bits = unsafe { (*elements.add(index)).to_bits() };
                sample_bytes =
                    sample_bytes.saturating_add(unsafe { estimated_element_bytes(bits) as u64 });
            }
            sample_bytes
                .saturating_add(sample_len as u64 - 1)
                .checked_div(sample_len as u64)
                .unwrap_or(0)
                .saturating_mul(length as u64)
        }
    };

    let estimate = separator_bytes.saturating_add(element_bytes);
    if estimate == 0 {
        return 0;
    }
    estimate
        .saturating_add(estimate / 8)
        .saturating_add(32)
        .min(MAX_INITIAL_CAPACITY)
        .min(u32::MAX as u64) as u32
}

/// Generic join converts the separator before the first Get, then each
/// element before the next Get. Even a hole must be read through a Proxy. A
/// Get can run program code, so the receiver is entered before the first one.
pub(super) fn join_array_like(
    receiver: RuntimeHandle<'_>,
    length: i64,
    separator: f64,
    get: impl Fn(i64) -> f64,
) -> *mut StringHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let separator = (separator.to_bits() != TAG_UNDEFINED)
        .then(|| scope.root_string_ptr(crate::builtins::js_template_string_coerce(separator)));
    if length <= 0 || join_receivers::contains(receiver.get_nanbox_f64()) {
        return crate::string::js_string_from_bytes(ptr::null(), 0);
    }
    let _joining = Joining::enter(receiver.get_nanbox_f64());
    let mut result = DirectJoinBuilder::new(&scope, 64);
    for index in 0..length {
        if index != 0 {
            if let Some(separator) = separator {
                result.append_separator(separator);
            } else {
                result.append_static(b",");
            }
        }
        let element = get(index);
        result.refresh_after_gc();
        let value = JSValue::from_bits(element.to_bits());
        if value.is_null() || value.is_undefined() || element.to_bits() == TAG_HOLE {
            continue;
        }
        let iteration = crate::gc::RuntimeHandleScope::new();
        let element = iteration.root_nanbox_f64(element);
        let string = crate::builtins::js_template_string_coerce(element.get_nanbox_f64());
        result.refresh_after_gc();
        result.append_rooted_string(string);
    }
    result.finish()
}

/// `live`: the elements are read by [`RootedIterArray::get`]. Set from the
/// start for an array with accessors or an indexed prototype, and from the
/// first conversion that can run program code, which can change the array.
fn join_values(
    arr: *const ArrayHeader,
    separator: *const StringHeader,
    length: u32,
    mut live: bool,
) -> *mut StringHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let array = RootedIterArray::new(&scope, arr);
    let separator_handle = (!separator.is_null()).then(|| scope.root_string_ptr(separator));
    let initial_capacity = unsafe { estimate_initial_capacity(arr, separator, length, live) };
    let mut result = DirectJoinBuilder::new(&scope, initial_capacity);
    // Entered from this frame: a throw caught in an element's own toString
    // must not take the entry off the list (`exception::frame_mark`).
    let mut joining = if live {
        Some(Joining::enter(array.receiver()))
    } else {
        None
    };

    for index in 0..length as usize {
        if index > 0 {
            if let Some(separator) = separator_handle {
                result.append_separator(separator);
            } else {
                result.append_static(b",");
            }
        }

        let element_bits = if live {
            let bits = unsafe { array.get(index as u32) }.to_bits();
            result.refresh_after_gc();
            bits
        } else {
            unsafe { (*array_elements_ptr(array.arr()).add(index)).to_bits() }
        };
        if element_bits == TAG_HOLE {
            continue;
        }

        let value = JSValue::from_bits(element_bits);
        if value.is_null() || value.is_undefined() {
            continue;
        }
        if value.is_short_string() {
            result.append_sso(element_bits);
        } else if let Some(string) = unsafe { direct_string(element_bits) } {
            if live {
                result.append_rooted_string(string);
            } else {
                result.append_array_string(&array, index, string);
            }
        } else if value.is_bool() {
            result.append_static(if value.as_bool() { b"true" } else { b"false" });
        } else if value.is_number() {
            result.append_number(value.as_number());
        } else {
            crate::builtins::reject_symbol_to_string(f64::from_bits(element_bits));
            if joining.is_none() {
                joining = Some(Joining::enter(array.receiver()));
                live = true;
            }
            let string = element_to_string(element_bits);
            result.refresh_after_gc();
            if crate::string::is_valid_string_ptr(string) {
                result.append_rooted_string(string);
            }
        }
    }

    result.finish()
}

/// Join array elements into one GC-managed StringHeader, writing pieces
/// directly into its payload instead of assembling a Rust String first.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_join(
    arr: *const ArrayHeader,
    separator: *const StringHeader,
) -> *mut StringHeader {
    let separator_arg = if separator.is_null() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        f64::from_bits(STRING_TAG | (separator as u64 & POINTER_MASK))
    };
    join_view(arr, separator_arg).unwrap_or_else(|| join_array(arr, separator))
}

/// A separator's ToString can detach the receiver. Pass it unconverted to
/// the typed-array method so ValidateTypedArray observes the original view.
fn join_view(arr: *const ArrayHeader, separator: f64) -> Option<*mut StringHeader> {
    if let Some(joined) = crate::array::buffer_receiver_dispatch(arr, "join", &[separator]) {
        return Some(crate::value::js_get_string_pointer_unified(joined) as *mut StringHeader);
    }
    let addr = crate::array::array_receiver_addr(arr.cast_mut());
    if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
        return Some(crate::typedarray_hook_slots::js_typed_array_join_value(
            addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
            separator,
        ));
    }
    None
}

fn join_array(arr: *const ArrayHeader, separator: *const StringHeader) -> *mut StringHeader {
    let arr = normalize_array_receiver(arr);
    if arr.is_null() {
        return crate::string::js_string_from_bytes(ptr::null(), 0);
    }
    let length = unsafe { (*arr).length };
    if length == 0 || join_receivers::contains(crate::value::js_nanbox_pointer(arr as i64)) {
        return crate::string::js_string_from_bytes(ptr::null(), 0);
    }
    let exotic = crate::array::array_iteration_is_exotic(arr);
    if !exotic {
        if let Some(result) = try_join_well_formed(arr, separator, length) {
            return result;
        }
    }
    join_values(arr, separator, length, exotic)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_join_value(
    arr: *const ArrayHeader,
    separator_value: f64,
) -> *mut StringHeader {
    if let Some(joined) = join_view(arr, separator_value) {
        return joined;
    }
    // Separator ToString can run user code and collect. The length is read
    // before it, each element after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_const_ptr(arr);
    let length_before = JSValue::from_bits(separator_value.to_bits())
        .is_pointer()
        .then(|| normalize_array_receiver(arr))
        .filter(|arr| !arr.is_null())
        // SAFETY: a normalized receiver is a live array head.
        .map(|arr| unsafe { (*arr).length });
    let separator = if separator_value.to_bits() == TAG_UNDEFINED {
        ptr::null()
    } else {
        if unsafe { crate::symbol::js_is_symbol(separator_value) } != 0 {
            crate::collection_iter::throw_type_error("Cannot convert a Symbol value to a string");
        }
        crate::value::js_jsvalue_to_string(separator_value) as *const StringHeader
    };
    match length_before {
        Some(0) => crate::string::js_string_from_bytes(ptr::null(), 0),
        Some(length) => arr_handle.with_const_ptr(|arr| {
            if join_receivers::contains(crate::value::js_nanbox_pointer(arr as i64)) {
                return crate::string::js_string_from_bytes(ptr::null(), 0);
            }
            join_values(arr, separator, length, true)
        }),
        None => arr_handle.with_const_ptr(|arr| join_array(arr, separator)),
    }
}

// Codegen lowers `arr.join(sep)` to this symbol. Keep it alive through the
// auto-optimize whole-program-bitcode link.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_JOIN_VALUE: extern "C" fn(*const ArrayHeader, f64) -> *mut StringHeader =
    js_array_join_value;

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed_string(string: *const StringHeader) -> f64 {
        f64::from_bits(STRING_TAG | (string as u64 & POINTER_MASK))
    }

    unsafe fn result_bytes(result: *const StringHeader) -> &'static [u8] {
        unsafe {
            std::slice::from_raw_parts(
                crate::string::string_data(result),
                (*result).byte_len as usize,
            )
        }
    }

    #[test]
    fn join_preserves_proof_only_when_all_heap_pieces_are_proven() {
        for unknown in [false, true] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let arr = scope.root_raw_mut_ptr(js_array_alloc(2));
            let text = crate::string::js_string_from_bytes(b"abcdef".as_ptr(), 6);
            if unknown {
                // Even bytes that happen to be ASCII cannot borrow a proof
                // that the producer did not grant.
                unsafe { (*text).flags &= !STRING_FLAG_WTF8_VALIDATED };
            }
            arr.with_mut_ptr(|p| js_array_push_f64(p, boxed_string(text)));
            arr.with_mut_ptr(|p| {
                js_array_push_f64(
                    p,
                    f64::from_bits(JSValue::try_short_string(b"xy").unwrap().bits()),
                )
            });
            let result = arr.with_const_ptr(|p| js_array_join(p, ptr::null()));
            unsafe {
                assert_eq!(result_bytes(result), b"abcdef,xy");
                assert_eq!((*result).flags & STRING_FLAG_WTF8_VALIDATED != 0, !unknown);
            }
        }
    }

    #[test]
    fn join_canonicalizes_a_surrogate_pair_across_an_empty_field() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr = js_array_alloc(3);
        let arr_handle = scope.root_raw_mut_ptr(arr);

        let high = crate::string::js_string_from_wtf8_bytes([0xED, 0xA0, 0xBD].as_ptr(), 3);
        let arr = arr_handle.with_mut_ptr(|arr| js_array_push_f64(arr, boxed_string(high)));
        let arr = js_array_push_hole(arr);
        arr_handle.with_mut_ptr(|current| assert_eq!(arr, current));
        let low = crate::string::js_string_from_wtf8_bytes([0xED, 0xB8, 0x80].as_ptr(), 3);
        let arr = arr_handle.with_mut_ptr(|arr| js_array_push_f64(arr, boxed_string(low)));
        arr_handle.with_mut_ptr(|current| assert_eq!(arr, current));
        let empty = crate::string::js_string_from_bytes(ptr::null(), 0);

        let result = arr_handle.with_const_ptr(|arr| js_array_join(arr, empty));
        unsafe {
            assert_eq!((*result).utf16_len, 2);
            assert_eq!((*result).flags & STRING_FLAG_HAS_LONE_SURROGATES, 0);
            assert_eq!(result_bytes(result), "😀".as_bytes());
            assert_ne!((*result).flags & STRING_FLAG_WTF8_VALIDATED, 0);
        }
    }

    #[test]
    fn join_sizes_non_ascii_sso_payloads_by_utf16_units() {
        // JSON.parse emits SSO values for non-ASCII payloads: "\u{e9}" is 2
        // bytes / 1 UTF-16 unit, so the exact-size path's byte_len ==
        // utf16_len assumption does not hold and must defer to the builder.
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr = js_array_alloc(2);
        let arr_handle = scope.root_raw_mut_ptr(arr);
        let sso = crate::value::JSValue::try_short_string("\u{e9}".as_bytes()).expect("fits SSO");
        let arr = arr_handle.with_mut_ptr(|arr| js_array_push_f64(arr, f64::from_bits(sso.bits())));
        let arr = js_array_push_f64(arr, f64::from_bits(sso.bits()));
        arr_handle.with_mut_ptr(|current| assert_eq!(arr, current));
        let separator = crate::string::js_string_from_bytes(b"-".as_ptr(), 1);
        let result = arr_handle.with_const_ptr(|arr| js_array_join(arr, separator));
        unsafe {
            assert_eq!(result_bytes(result), "\u{e9}-\u{e9}".as_bytes());
            assert_eq!((*result).utf16_len, 3);
            assert_eq!((*result).flags & STRING_FLAG_HAS_LONE_SURROGATES, 0);
        }
    }

    #[test]
    fn join_canonicalizes_surrogate_halves_held_in_sso_payloads() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr = js_array_alloc(2);
        let arr_handle = scope.root_raw_mut_ptr(arr);
        let high = crate::value::JSValue::try_short_string(&[0xED, 0xA0, 0xBD]).expect("fits SSO");
        let low = crate::value::JSValue::try_short_string(&[0xED, 0xB8, 0x80]).expect("fits SSO");
        let arr =
            arr_handle.with_mut_ptr(|arr| js_array_push_f64(arr, f64::from_bits(high.bits())));
        let arr = js_array_push_f64(arr, f64::from_bits(low.bits()));
        arr_handle.with_mut_ptr(|current| assert_eq!(arr, current));
        let empty = crate::string::js_string_from_bytes(ptr::null(), 0);
        let result = arr_handle.with_const_ptr(|arr| js_array_join(arr, empty));
        unsafe {
            assert_eq!(result_bytes(result), "\u{1f600}".to_string().as_bytes());
            assert_eq!((*result).utf16_len, 2);
            assert_eq!((*result).flags & STRING_FLAG_HAS_LONE_SURROGATES, 0);
        }
    }

    #[test]
    fn join_preserves_separated_lone_surrogates_and_flags() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let arr = js_array_alloc(2);
        let arr_handle = scope.root_raw_mut_ptr(arr);

        let high = crate::string::js_string_from_wtf8_bytes([0xED, 0xA0, 0xBD].as_ptr(), 3);
        let arr = arr_handle.with_mut_ptr(|arr| js_array_push_f64(arr, boxed_string(high)));
        arr_handle.with_mut_ptr(|current| assert_eq!(arr, current));
        let low = crate::string::js_string_from_wtf8_bytes([0xED, 0xB8, 0x80].as_ptr(), 3);
        let arr = arr_handle.with_mut_ptr(|arr| js_array_push_f64(arr, boxed_string(low)));
        arr_handle.with_mut_ptr(|current| assert_eq!(arr, current));
        let separator = crate::string::js_string_from_bytes(b"|".as_ptr(), 1);

        let result = arr_handle.with_const_ptr(|arr| js_array_join(arr, separator));
        unsafe {
            assert_eq!((*result).utf16_len, 3);
            assert_ne!((*result).flags & STRING_FLAG_HAS_LONE_SURROGATES, 0);
            assert_eq!(
                result_bytes(result),
                &[0xED, 0xA0, 0xBD, b'|', 0xED, 0xB8, 0x80]
            );
        }
    }
}
