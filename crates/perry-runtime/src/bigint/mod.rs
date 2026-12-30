//! BigInt values use GC-owned, variable-length two's-complement limbs.
//! The payload has no pointers or separately owned allocations: moving and
//! sweeping it use the arena allocation's size, just like other leaf objects.

#[cfg(feature = "native-host-objects")]
pub use crate::bigint_coerce::to_bigint as js_to_bigint;

mod arith;
mod bitwise;
pub(crate) mod compare;
mod convert;
#[cfg(test)]
mod small_value_tests;
#[cfg(test)]
mod tests;

pub use arith::*;
pub use bitwise::*;
pub use compare::*;
pub(crate) use compare::{bigint_cmp_f64, string_to_bigint};
pub use convert::*;

use num_bigint::{BigInt, BigUint, Sign};
use num_traits::{FromPrimitive, Signed, ToPrimitive, Zero};

/// Inline limb capacity. This is a minimum allocation size, not a precision limit.
pub const BIGINT_LIMBS: usize = 16;
/// 2^63, the first Number above every `i64`.
const I64_LIMIT: f64 = 9_223_372_036_854_775_808.0;
const ZERO_LIMBS: [u64; BIGINT_LIMBS] = [0; BIGINT_LIMBS];

/// Throw a `TypeError` with the given message (matches Node's BigInt coercion
/// and operator errors). Never returns.
#[cold]
fn throw_bigint_type_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// Throw a `RangeError` with the given message. Never returns.
#[cold]
fn throw_bigint_range_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg))
}

/// Throw a `SyntaxError` with the given message. Never returns.
#[cold]
fn throw_bigint_syntax_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::syntax_error(msg))
}

/// Match V8's implementation limit, rather than the old signed i1024 limit.
const MAX_BIGINT_BITS: u64 = 1 << 30;

#[cold]
#[optimize(size)]
#[inline(never)]
fn throw_bigint_overflow() -> ! {
    throw_bigint_range_error("Maximum BigInt size exceeded");
}

/// The inline prefix preserves cheap low-word access for explicitly narrowing
/// APIs (BigInt64Array, Buffer, FFI). Additional limbs follow the header in the
/// same arena allocation. All whole-value readers must use `all_limbs()`.
#[repr(C)]
pub struct BigIntHeader {
    pub limb_count: usize,
    pub limbs: [u64; BIGINT_LIMBS],
}

impl BigIntHeader {
    /// Borrow the complete little-endian two's-complement payload.
    ///
    /// # Safety
    /// `ptr` must identify a live allocation containing `limb_count`
    /// words, including any words following the inline prefix. That allocation
    /// must remain live and immutable for the returned borrow.
    pub unsafe fn all_limbs<'a>(ptr: *const Self) -> &'a [u64] {
        // Every runtime constructor allocates this many contiguous words.
        unsafe {
            std::slice::from_raw_parts(
                std::ptr::addr_of!((*ptr).limbs).cast::<u64>(),
                (*ptr).limb_count,
            )
        }
    }

    /// A hash of the mathematical value, for the indexes of Map and Set: equal
    /// values have the same one, whatever their limb counts. Reads whole words
    /// and only those that say something: most values are one word and its sign.
    ///
    /// # Safety
    /// As [`Self::all_limbs`].
    pub unsafe fn value_hash(ptr: *const Self) -> u64 {
        let limbs = unsafe { Self::all_limbs(ptr) };
        let sign = |limb: u64| ((limb as i64) >> 63) as u64;
        let mut n = limbs.len();
        while n > 1 && limbs[n - 1] == sign(limbs[n - 2]) {
            n -= 1;
        }
        let mut hash = n as u64; // not 0, which low limbs of 0 would leave as it is
        for &limb in &limbs[..n] {
            hash = (hash.rotate_left(27) ^ limb).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            hash ^= hash >> 32;
        }
        hash
    }
}

fn is_negative(limbs: &[u64]) -> bool {
    limbs.last().is_some_and(|word| word >> 63 != 0)
}

/// The value of limbs that only repeat the sign of the lowest one. The limbs
/// are the proof: nothing else marks a value as small.
#[inline]
fn fits_in_i64(limbs: &[u64]) -> Option<i64> {
    let (&lo, rest) = limbs.split_first()?;
    let fill = ((lo as i64) >> 63) as u64;
    // Fold instead of stopping at the first difference: a fixed-size prefix
    // compares as a few vector words.
    let differs = rest.iter().fold(0, |bits, word| bits | (word ^ fill));
    (differs == 0).then_some(lo as i64)
}

/// `a` as an `i64` when it fits one limb. A longer allocation than the inline
/// prefix never does, because constructors drop redundant limbs.
#[inline]
fn bigint_small(a: *const BigIntHeader) -> Option<i64> {
    let a = clean_bigint_ptr(a);
    if a.is_null() {
        return Some(0);
    }
    unsafe {
        if (*a).limb_count != BIGINT_LIMBS {
            return None;
        }
        fits_in_i64(&(*a).limbs)
    }
}

/// Both operands as `i64`, read before the result allocation can collect.
#[inline]
fn bigint_small_pair(a: *const BigIntHeader, b: *const BigIntHeader) -> Option<(i64, i64)> {
    Some((bigint_small(a)?, bigint_small(b)?))
}

/// The value of limbs whose words above the second only repeat its sign bit.
#[inline]
fn fits_in_i128(limbs: &[u64]) -> Option<i128> {
    let [lo, hi, rest @ ..] = limbs else {
        return None;
    };
    let fill = ((*hi as i64) >> 63) as u64;
    let differs = rest.iter().fold(0, |bits, word| bits | (word ^ fill));
    (differs == 0).then_some((u128::from(*lo) | u128::from(*hi) << 64) as i128)
}

/// `a` as an `i128` when it fits two limbs of the inline prefix.
#[inline]
fn bigint_small128(a: *const BigIntHeader) -> Option<i128> {
    let a = clean_bigint_ptr(a);
    if a.is_null() {
        return Some(0);
    }
    unsafe {
        if (*a).limb_count != BIGINT_LIMBS {
            return None;
        }
        fits_in_i128(&(*a).limbs)
    }
}

/// Both operands as `i128`, read before the result allocation can collect.
#[inline]
fn bigint_small128_pair(a: *const BigIntHeader, b: *const BigIntHeader) -> Option<(i128, i128)> {
    Some((bigint_small128(a)?, bigint_small128(b)?))
}

fn write_i128(value: i128, limbs: &mut [u64; BIGINT_LIMBS]) {
    *limbs = [if value < 0 { u64::MAX } else { 0 }; BIGINT_LIMBS];
    limbs[0] = value as u64;
    limbs[1] = (value >> 64) as u64;
}

/// Two's-complement limbs to sign and magnitude, 32 bits per digit.
fn integer_from_limbs(limbs: &[u64]) -> BigInt {
    let negative = is_negative(limbs);
    let mut digits = Vec::with_capacity(limbs.len() * 2);
    // A negative magnitude is `!limbs + 1`; `carry` holds the `+ 1`.
    let mut carry = negative;
    for &word in limbs {
        let word = if negative {
            let (sum, overflow) = (!word).overflowing_add(u64::from(carry));
            carry = overflow;
            sum
        } else {
            word
        };
        digits.extend([word as u32, (word >> 32) as u32]);
    }
    let sign = if negative { Sign::Minus } else { Sign::Plus };
    BigInt::from_biguint(sign, BigUint::new(digits))
}

/// The shortest two's-complement limbs of `value`, at least the inline prefix.
fn integer_limbs(value: &BigInt) -> Vec<u64> {
    if value.bits() > MAX_BIGINT_BITS {
        throw_bigint_overflow();
    }
    let (sign, mut limbs) = value.to_u64_digits();
    let negative = sign == Sign::Minus;
    // One more word than the magnitude always has room for the sign bit.
    limbs.push(0);
    if negative {
        let mut carry = true;
        for word in &mut limbs {
            let (sum, overflow) = (!*word).overflowing_add(u64::from(carry));
            *word = sum;
            carry = overflow;
        }
    }
    let fill = if negative { u64::MAX } else { 0 };
    while limbs.len() > 1
        && limbs[limbs.len() - 1] == fill
        && (limbs[limbs.len() - 2] >> 63 != 0) == negative
    {
        limbs.pop();
    }
    if limbs.len() < BIGINT_LIMBS {
        limbs.resize(BIGINT_LIMBS, fill);
    }
    limbs
}

pub(crate) fn bigint_alloc_with_limbs(limbs: impl AsRef<[u64]>) -> *mut BigIntHeader {
    if let Some(value) = fits_in_i64(limbs.as_ref()) {
        return bigint_alloc_i128(value.into());
    }
    // Canonicalize the sign extension so equal values also hash identically.
    bigint_alloc_integer(integer_from_limbs(limbs.as_ref()))
}

fn bigint_alloc_integer(value: BigInt) -> *mut BigIntHeader {
    let limbs = integer_limbs(&value);
    let ptr = bigint_alloc_uninit(limbs.len());
    unsafe {
        std::ptr::copy_nonoverlapping(
            limbs.as_ptr(),
            std::ptr::addr_of_mut!((*ptr).limbs).cast::<u64>(),
            limbs.len(),
        );
    }
    ptr
}

/// Allocate a value that fits the inline prefix. The sign-extended words are
/// the same limbs `integer_limbs` gives for it.
fn bigint_alloc_i128(value: i128) -> *mut BigIntHeader {
    let ptr = bigint_alloc_uninit(BIGINT_LIMBS);
    let mut limbs = ZERO_LIMBS;
    write_i128(value, &mut limbs);
    // GC_STORE_AUDIT(POINTER_FREE): integer limbs into a BigInt nothing has
    // seen yet; a BigInt payload holds no heap reference.
    unsafe { std::ptr::addr_of_mut!((*ptr).limbs).write(limbs) };
    ptr
}

/// Allocate a header for `limb_count` limbs, at least the inline prefix. The
/// caller writes every limb before anything else allocates.
#[inline(always)]
fn bigint_alloc_uninit(limb_count: usize) -> *mut BigIntHeader {
    let size = std::mem::size_of::<BigIntHeader>() + (limb_count - BIGINT_LIMBS) * 8;
    let ptr = crate::arena::arena_alloc_gc(
        size,
        std::mem::align_of::<BigIntHeader>(),
        crate::gc::GC_TYPE_BIGINT,
    ) as *mut BigIntHeader;
    unsafe { (*ptr).limb_count = limb_count };
    ptr
}

fn bigint_integer(a: *const BigIntHeader) -> BigInt {
    let a = clean_bigint_ptr(a);
    if a.is_null() {
        BigInt::zero()
    } else {
        unsafe { integer_from_limbs(crate::bigint::BigIntHeader::all_limbs(a)) }
    }
}

fn bigint_limbs_or_zero(a: *const BigIntHeader) -> Vec<u64> {
    let a = clean_bigint_ptr(a);
    if a.is_null() {
        ZERO_LIMBS.to_vec()
    } else {
        unsafe { crate::bigint::BigIntHeader::all_limbs(a).to_vec() }
    }
}

/// Strip NaN-boxing tags from a BigInt pointer (defensive guard).
/// Returns null if the value is not a valid bigint pointer.
#[inline(always)]
pub fn clean_bigint_ptr(p: *const BigIntHeader) -> *const BigIntHeader {
    let bits = p as u64;
    let top16 = bits >> 48;
    if top16 >= 0x7FF8 {
        // NaN-boxed value — extract lower 48 bits
        let raw = (bits & 0x0000_FFFF_FFFF_FFFF) as *const BigIntHeader;
        if (raw as usize) < 0x10000 {
            return std::ptr::null();
        }
        raw
    } else if bits < 0x10000 {
        std::ptr::null()
    } else if top16 != 0 {
        // Non-zero upper 16 bits but not NaN-boxed — not a valid heap pointer
        // (e.g., raw f64 bits from js_nanbox_get_bigint fallback)
        std::ptr::null()
    } else {
        p
    }
}

#[cold]
fn throw_bigint_division_by_zero() -> ! {
    throw_bigint_range_error("Division by zero");
}
