//! BigInt arithmetic, using the same precision for constructors and operators.
use super::*;

#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_is_negative(a: *const BigIntHeader) -> i32 {
    let a = clean_bigint_ptr(a);
    i32::from(!a.is_null() && unsafe { is_negative(crate::bigint::BigIntHeader::all_limbs(a)) })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_is_zero(a: *const BigIntHeader) -> i32 {
    let a = clean_bigint_ptr(a);
    i32::from(
        a.is_null()
            || unsafe {
                crate::bigint::BigIntHeader::all_limbs(a)
                    .iter()
                    .all(|word| *word == 0)
            },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_neg(a: *const BigIntHeader) -> *mut BigIntHeader {
    match bigint_small(a) {
        Some(a) => bigint_alloc_i128(-i128::from(a)),
        None => bigint_alloc_integer(-bigint_integer(a)),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_not(a: *const BigIntHeader) -> *mut BigIntHeader {
    match bigint_small(a) {
        Some(a) => bigint_alloc_i128((!a).into()),
        None => bigint_alloc_integer(!bigint_integer(a)),
    }
}

// Operands that fit an `i128` stay there unless the result overflows it.
macro_rules! binary {
    ($name:ident, $op:tt, $checked:ident) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(a: *const BigIntHeader, b: *const BigIntHeader) -> *mut BigIntHeader {
            #[inline(never)]
            fn wide(a: *const BigIntHeader, b: *const BigIntHeader) -> *mut BigIntHeader {
                // Own both operands before the arena allocation can collect.
                bigint_alloc_integer(bigint_integer(a) $op bigint_integer(b))
            }
            match bigint_small128_pair(a, b).and_then(|(a, b)| a.$checked(b)) {
                Some(result) => bigint_alloc_i128(result),
                None => wide(a, b),
            }
        }
    };
}
binary!(js_bigint_add, +, checked_add);
binary!(js_bigint_sub, -, checked_sub);
binary!(js_bigint_mul, *, checked_mul);

/// `a / b` or `a % b` on operands that fit an `i128`, or `None` when the
/// quotient leaves it (only `i128::MIN / -1`). `b` is not zero.
#[inline]
fn small_div_rem(a: i128, b: i128, rem: bool) -> Option<i128> {
    // A one-limb pair avoids the 128-bit division routine.
    if let (Ok(a), Ok(b)) = (i64::try_from(a), i64::try_from(b)) {
        // Only i64::MIN / -1 leaves i64: its quotient is 2^63, its remainder 0.
        return Some(if rem {
            a.wrapping_rem(b).into()
        } else {
            a.checked_div(b).map_or(1 << 63, i128::from)
        });
    }
    if rem {
        Some(a.wrapping_rem(b))
    } else {
        a.checked_div(b)
    }
}

#[inline(never)]
fn wide_div_rem(a: *const BigIntHeader, b: *const BigIntHeader, rem: bool) -> *mut BigIntHeader {
    let a = bigint_integer(a);
    let b = bigint_integer(b);
    if b.is_zero() {
        throw_bigint_division_by_zero();
    }
    bigint_alloc_integer(if rem { a % b } else { a / b })
}

#[inline]
fn div_rem(a: *const BigIntHeader, b: *const BigIntHeader, rem: bool) -> *mut BigIntHeader {
    if let Some((x, y)) = bigint_small128_pair(a, b) {
        if y == 0 {
            throw_bigint_division_by_zero();
        }
        if let Some(result) = small_div_rem(x, y, rem) {
            return bigint_alloc_i128(result);
        }
    }
    wide_div_rem(a, b, rem)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_div(
    a: *const BigIntHeader,
    b: *const BigIntHeader,
) -> *mut BigIntHeader {
    div_rem(a, b, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_mod(
    a: *const BigIntHeader,
    b: *const BigIntHeader,
) -> *mut BigIntHeader {
    div_rem(a, b, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_pow(
    a: *const BigIntHeader,
    b: *const BigIntHeader,
) -> *mut BigIntHeader {
    let a = bigint_integer(a);
    let b = bigint_integer(b);
    if b.is_negative() {
        throw_bigint_range_error("Exponent must be positive");
    }
    let result = if b.is_zero() {
        BigInt::from(1)
    } else if a.is_zero() || a == BigInt::from(1) {
        a
    } else if a == BigInt::from(-1) {
        if (&b & BigInt::from(1)).is_zero() {
            BigInt::from(1)
        } else {
            a
        }
    } else {
        let Some(exp) = b.to_u32() else {
            throw_bigint_overflow();
        };
        if (a.bits() - 1).saturating_mul(exp as u64) >= MAX_BIGINT_BITS {
            throw_bigint_overflow();
        }
        a.pow(exp)
    };
    bigint_alloc_integer(result)
}
