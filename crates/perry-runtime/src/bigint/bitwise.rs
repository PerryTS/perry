//! BigInt bitwise operations have infinite two's-complement sign extension.
use super::*;

/// `a` shifted by `b` when the result fits an `i128`. A left shift by 64 keeps
/// every `i64` inside it; a right shift past the width leaves only the sign.
fn small_shift(a: i64, b: i64, left: bool) -> Option<i128> {
    let left = left != (b < 0);
    let count = b.unsigned_abs();
    if !left {
        Some((a >> count.min(63)).into())
    } else if count <= 64 {
        Some(i128::from(a) << count)
    } else {
        (a == 0).then_some(0)
    }
}

fn shift(a: *const BigIntHeader, b: *const BigIntHeader, left: bool) -> *mut BigIntHeader {
    if let Some(result) = bigint_small_pair(a, b).and_then(|(a, b)| small_shift(a, b, left)) {
        return bigint_alloc_i128(result);
    }
    let a = bigint_integer(a);
    let b = bigint_integer(b);
    let left = left != b.is_negative();
    let count = b.abs().to_u64();
    let result = if a.is_zero() {
        a
    } else if left {
        let Some(count) = count else {
            throw_bigint_overflow();
        };
        if count.saturating_add(a.bits()) > MAX_BIGINT_BITS {
            throw_bigint_overflow();
        }
        a << count as usize
    } else if count.is_none_or(|n| n >= a.bits()) {
        BigInt::from(if a.is_negative() { -1 } else { 0 })
    } else {
        a >> count.unwrap() as usize
    };
    bigint_alloc_integer(result)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_shl(
    a: *const BigIntHeader,
    b: *const BigIntHeader,
) -> *mut BigIntHeader {
    shift(a, b, true)
}
#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_shr(
    a: *const BigIntHeader,
    b: *const BigIntHeader,
) -> *mut BigIntHeader {
    shift(a, b, false)
}
macro_rules! bitwise {
    ($name:ident, $op:tt) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(a: *const BigIntHeader, b: *const BigIntHeader) -> *mut BigIntHeader {
            #[inline(never)]
            fn wide(a: *const BigIntHeader, b: *const BigIntHeader) -> *mut BigIntHeader {
                bigint_alloc_integer(bigint_integer(a) $op bigint_integer(b))
            }
            match bigint_small_pair(a, b) {
                Some((a, b)) => bigint_alloc_i128((a $op b).into()),
                None => wide(a, b),
            }
        }
    };
}
bitwise!(js_bigint_and, &);
bitwise!(js_bigint_or, |);
bitwise!(js_bigint_xor, ^);

/// `asIntN` / `asUintN` of an `i64`. `None` only for a negative value wrapped
/// to more than 64 unsigned bits, which needs the wide mask.
fn small_as_n(bits: u32, a: i64, signed: bool) -> Option<i128> {
    if bits == 0 {
        return Some(0);
    }
    let unused = 64 - bits.min(64);
    if signed {
        Some(((a << unused) >> unused).into())
    } else if bits <= 64 || a >= 0 {
        Some(((a as u64) << unused >> unused).into())
    } else {
        None
    }
}

fn as_n(bits: u32, a: *const BigIntHeader, signed: bool) -> *mut BigIntHeader {
    if let Some(result) = bigint_small(a).and_then(|a| small_as_n(bits, a, signed)) {
        return bigint_alloc_i128(result);
    }
    let value = bigint_integer(a);
    if bits == 0 {
        return bigint_alloc_integer(BigInt::zero());
    }
    // Already representable: avoid constructing an enormous mask for a wide
    // ToIndex argument. Unsigned negative values always need wrapping.
    if (signed || !value.is_negative()) && (bits as u64) > value.bits() {
        return bigint_alloc_integer(value);
    }
    if bits as u64 > MAX_BIGINT_BITS {
        throw_bigint_overflow();
    }
    let modulus = BigInt::from(1) << bits as usize;
    let mut wrapped = value & (&modulus - 1);
    if signed && wrapped >= (&modulus >> 1usize) {
        wrapped -= modulus;
    }
    bigint_alloc_integer(wrapped)
}
#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_as_uint_n(bits: u32, value: *const BigIntHeader) -> *mut BigIntHeader {
    as_n(bits, value, false)
}
#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_as_int_n(bits: u32, value: *const BigIntHeader) -> *mut BigIntHeader {
    as_n(bits, value, true)
}
