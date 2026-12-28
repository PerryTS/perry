//! `buf.readUInt32BE(i)` and the other fixed-width Number accessors, called
//! by compiled code with the accessor as a code instead of a name.
//!
//! An entry answers only where the builtin body is what the call runs and
//! that body neither converts nor throws: the receiver is a Node `Buffer`
//! ([`plain_bytes`]) over plain attached memory, the offset an in-bounds
//! integer (or absent) and the value an in-range Number. Everything else
//! answers `TAG_HOLE`, a word no JavaScript value has, before any effect, and
//! the caller takes the ordinary call.

use crate::codegen_abi as abi;
use crate::value::{JSValue, TAG_HOLE, TAG_UNDEFINED};

const MISS: f64 = f64::from_bits(TAG_HOLE);

/// The bytes of a `Buffer` whose accessor members are the builtin ones.
///
/// The cell has no property bag, so it owns no member and has the prototype
/// it was born with; a subclass instance has a bag. `%Buffer.prototype%`
/// defines every accessor itself, and any write to it sets its shadow bit.
#[inline(always)]
fn plain_bytes(value: f64) -> Option<(*mut u8, usize)> {
    let header = crate::value::addr_class::pointer_value_header(value.to_bits())?;
    if header.obj_type & !abi::BYTES_TYPE_VIEW != crate::gc::GC_TYPE_BUFFER
        || !crate::object::builtin_proto::prototype_unwritten(abi::BuiltinProto::Buffer)
    {
        return None;
    }
    let addr = (value.to_bits() & crate::value::POINTER_MASK) as usize;
    // SAFETY: the type byte names a byte cell.
    unsafe { super::store::plain_span(addr) }
}

/// An offset Node's `checkOffset` accepts for `n` bytes of `len`.
#[inline(always)]
fn plain_offset(offset: f64, n: usize, len: usize) -> Option<usize> {
    if offset.to_bits() == TAG_UNDEFINED {
        return (n <= len).then_some(0);
    }
    let i = offset as usize;
    // A boxed value is a NaN and equals no integer.
    (i as f64 == offset && i < len && n <= len - i).then_some(i)
}

/// Whether the accessor call on `recv` runs the builtin body. Asked before
/// the arguments, where an argument may see the member read.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_numeric_plain(recv: f64) -> i32 {
    plain_bytes(recv).is_some() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_read_direct(recv: f64, offset: f64, code: i32) -> f64 {
    let n = (code & abi::BUFFER_NUMERIC_WIDTH) as usize;
    let Some((data, len)) = plain_bytes(recv) else {
        return MISS;
    };
    let Some(at) = plain_offset(offset, n, len) else {
        return MISS;
    };
    let mut raw = [0u8; 8];
    // SAFETY: `at + n <= len`, and `n` is at most 8.
    unsafe { std::ptr::copy_nonoverlapping(data.add(at), raw.as_mut_ptr(), n) };
    let mut word = u64::from_le_bytes(raw);
    let unused = 64 - 8 * n as u32;
    if code & abi::BUFFER_NUMERIC_BIG_ENDIAN != 0 {
        word = word.swap_bytes() >> unused;
    }
    if code & abi::BUFFER_NUMERIC_FLOAT != 0 {
        crate::array::canonical_raw_f64(if n == 4 {
            f32::from_bits(word as u32) as f64
        } else {
            f64::from_bits(word)
        })
    } else if code & abi::BUFFER_NUMERIC_SIGNED != 0 {
        (((word << unused) as i64) >> unused) as f64
    } else {
        word as f64
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_write_direct(recv: f64, value: f64, offset: f64, code: i32) -> f64 {
    let n = (code & abi::BUFFER_NUMERIC_WIDTH) as usize;
    let Some((data, len)) = plain_bytes(recv) else {
        return MISS;
    };
    let Some(at) = plain_offset(offset, n, len) else {
        return MISS;
    };
    if !JSValue::from_bits(value.to_bits()).is_number() {
        return MISS;
    }
    let bits = 8 * n as u32;
    let word = if code & abi::BUFFER_NUMERIC_FLOAT != 0 {
        if n == 4 {
            (value as f32).to_bits() as u64
        } else {
            value.to_bits()
        }
    } else {
        let span = (1u64 << bits) as f64;
        let low = if code & abi::BUFFER_NUMERIC_SIGNED != 0 {
            -span / 2.0
        } else {
            0.0
        };
        if value < low || value > low + span - 1.0 {
            return MISS;
        }
        // NaN is stored as 0.
        value as i64 as u64
    };
    let raw = if code & abi::BUFFER_NUMERIC_BIG_ENDIAN != 0 {
        (word << (64 - bits)).to_be_bytes()
    } else {
        word.to_le_bytes()
    };
    // SAFETY: `at + n <= len`, and `n` is at most 8.
    unsafe { std::ptr::copy_nonoverlapping(raw.as_ptr(), data.add(at), n) };
    (at + n) as f64
}

/// The builtin body of an accessor whose member read already answered it,
/// with its conversions and errors. `offset` is `undefined` when absent.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_numeric_builtin(recv: f64, value: f64, offset: f64, code: i32) -> f64 {
    let name = accessor_name(code);
    if code & abi::BUFFER_NUMERIC_WRITE != 0 {
        super::dispatch_numeric_write(recv, &name, &[value, offset])
    } else {
        super::dispatch_numeric_read(recv, &name, &[offset])
    }
    .expect("the code names an accessor")
}

fn accessor_name(code: i32) -> String {
    let n = code & abi::BUFFER_NUMERIC_WIDTH;
    let has = |bit: i32| code & bit != 0;
    let verb = if has(abi::BUFFER_NUMERIC_WRITE) {
        "write"
    } else {
        "read"
    };
    let kind = match (has(abi::BUFFER_NUMERIC_FLOAT), n) {
        (true, 4) => "Float".to_string(),
        (true, _) => "Double".to_string(),
        (false, _) if has(abi::BUFFER_NUMERIC_SIGNED) => format!("Int{}", 8 * n),
        (false, _) => format!("UInt{}", 8 * n),
    };
    let order = match (n, has(abi::BUFFER_NUMERIC_BIG_ENDIAN)) {
        (1, _) => "",
        (_, true) => "BE",
        (_, false) => "LE",
    };
    format!("{verb}{kind}{order}")
}

#[cfg(test)]
#[path = "numeric_direct_tests.rs"]
mod tests;
