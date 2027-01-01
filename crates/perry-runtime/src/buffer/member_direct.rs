//! `buf.toString(encoding, start, end)`, `buf.utf8Slice(start, end)` with its
//! siblings and `buf.subarray(start, end)`, called by compiled code without a
//! lookup by name. The contract is that of `numeric_direct`: an entry answers
//! where the builtin body is what the call runs and no operand is converted
//! or refused, and `TAG_HOLE` before any effect or allocation otherwise.

use super::numeric_direct::{MISS, plain_bytes};
use crate::codegen_abi as abi;
use crate::string::StringHeader;
use crate::value::{JSValue, TAG_UNDEFINED};

/// A non-negative integer operand, cut to `len`; `absent` for `undefined`.
#[inline(always)]
fn position(value: f64, len: usize, absent: usize) -> Option<usize> {
    if value.to_bits() == TAG_UNDEFINED {
        return Some(absent);
    }
    let i = value as usize;
    // A boxed value is a NaN and equals no integer.
    (i as f64 == value).then_some(i.min(len))
}

/// The tag of an encoding named in its lower-case spelling.
#[inline(always)]
fn encoding_tag(value: f64) -> Option<i32> {
    if value.to_bits() == TAG_UNDEFINED {
        return Some(0);
    }
    let name = JSValue::from_bits(value.to_bits());
    if !name.is_short_string() && !crate::value::is_heap_string_bits(value.to_bits()) {
        return None;
    }
    let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // SAFETY: a short or a flat string, whose bytes are read before anything
    // allocates.
    Some(
        match unsafe { crate::string::js_string_key_bytes(name, &mut short) }? {
            b"utf8" | b"utf-8" => 0,
            b"hex" => 1,
            b"base64" => 2,
            b"base64url" => 3,
            b"latin1" | b"binary" => 4,
            b"ascii" => 5,
            b"utf16le" | b"utf-16le" | b"ucs2" | b"ucs-2" => 6,
            _ => return None,
        },
    )
}

/// ASCII `bytes` as a string, or `None` when only a collection makes room.
#[inline(always)]
fn ascii_text(bytes: &[u8]) -> Option<*mut StringHeader> {
    let len = bytes.len() as u32;
    let (text, data) = crate::string::string_storage_alloc_no_collect(len)?;
    // SAFETY: fresh storage of `len` bytes; nothing collected since `bytes`
    // was read.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        let flags = crate::string::STRING_FLAG_WTF8_VALIDATED;
        crate::string::init_string_header(text, len, len, len, 0, flags);
    }
    Some(text)
}

/// `member` is an encoding tag, or `BUFFER_MEMBER_TO_STRING` where `encoding`
/// names it.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_text_direct(
    recv: f64,
    encoding: f64,
    start: f64,
    end: f64,
    member: i32,
) -> f64 {
    let Some((data, len)) = plain_bytes(recv).filter(|&(_, len)| len <= i32::MAX as usize) else {
        return MISS;
    };
    let (Some(start), Some(end)) = (position(start, len, 0), position(end, len, len)) else {
        return MISS;
    };
    let tag = if member == abi::BUFFER_MEMBER_TO_STRING {
        encoding_tag(encoding)
    } else {
        Some(member)
    };
    let Some(tag) = tag else {
        return MISS;
    };
    let end = end.max(start);
    // SAFETY: `start <= end <= len`; an empty store may have no address.
    let bytes = if start == end {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(data.add(start), end - start) }
    };
    // UTF-8, latin1 and ASCII agree on ASCII bytes.
    let fast = if matches!(tag, 0 | 4 | 5) && bytes.is_ascii() {
        ascii_text(bytes)
    } else {
        None
    };
    let text = fast.unwrap_or_else(|| {
        let cell = (recv.to_bits() & crate::value::POINTER_MASK) as *const super::BufferHeader;
        // It holds the store across its allocations.
        super::js_buffer_to_string_range(cell, tag, start as i32, end as i32)
    });
    f64::from_bits(JSValue::string_ptr(text).bits())
}

/// `buf.subarray(start, end)` and `buf.slice(start, end)`: a Buffer over the
/// same store.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_view_direct(recv: f64, start: f64, end: f64) -> f64 {
    let Some((_, len)) = plain_bytes(recv) else {
        return MISS;
    };
    let (Some(start), Some(end)) = (position(start, len, 0), position(end, len, len)) else {
        return MISS;
    };
    let addr = (recv.to_bits() & crate::value::POINTER_MASK) as usize;
    let length = end.saturating_sub(start) as u32;
    let view = super::store::new_view(crate::gc::GC_TYPE_BUFFER, addr, start as u32, length, false);
    crate::value::js_nanbox_pointer(view as i64)
}

/// The builtin body of `member` whose read already answered it, with its
/// conversions and errors, for a call of `argc` arguments.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_buffer_member_builtin(
    recv: f64,
    a0: f64,
    a1: f64,
    a2: f64,
    member: i32,
    argc: i32,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let _receiver = scope.root_nanbox_f64(recv);
    // The operands stay in this frame, where the collector finds them.
    let operands = [a0, a1, a2];
    let args = scope.root_args(&operands[..argc as usize]);
    let addr = (recv.to_bits() & crate::value::POINTER_MASK) as usize;
    // SAFETY: the lookup half proved `recv` a Buffer, and byte cells stay.
    unsafe {
        crate::object::buffer_dispatch::dispatch_builtin_buffer_body(
            addr,
            member_name(member),
            args,
            false,
        )
    }
    .expect("the code names a member")
}

fn member_name(member: i32) -> &'static str {
    match member {
        0 => "utf8Slice",
        1 => "hexSlice",
        2 => "base64Slice",
        3 => "base64urlSlice",
        4 => "latin1Slice",
        5 => "asciiSlice",
        6 => "ucs2Slice",
        abi::BUFFER_MEMBER_TO_STRING => "toString",
        _ => "subarray",
    }
}

#[cfg(test)]
#[path = "member_direct_tests.rs"]
mod tests;
