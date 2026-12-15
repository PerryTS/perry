//! Exact comparison across arbitrary-precision integers, Numbers and strings.
use super::*;

pub(crate) fn ordering(order: std::cmp::Ordering) -> i32 {
    match order {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}
/// Order two canonical values by their limbs. Of two values with the same
/// sign, the one that needs more limbs is farther from zero, and limbs of the
/// same count order like unsigned words from the top.
fn compare_limbs(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let negative = is_negative(a);
    if negative != is_negative(b) {
        // A negative value is below any other.
        return (!negative).cmp(&negative);
    }
    let count = a.len().cmp(&b.len());
    let count = if negative { count.reverse() } else { count };
    count.then_with(|| a.iter().rev().cmp(b.iter().rev()))
}
#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_cmp(a: *const BigIntHeader, b: *const BigIntHeader) -> i32 {
    let limbs = |p: *const BigIntHeader| {
        let p = clean_bigint_ptr(p);
        if p.is_null() {
            &ZERO_LIMBS[..]
        } else {
            unsafe { crate::bigint::BigIntHeader::all_limbs(p) }
        }
    };
    ordering(compare_limbs(limbs(a), limbs(b)))
}
#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_eq(a: *const BigIntHeader, b: *const BigIntHeader) -> i32 {
    let a = clean_bigint_ptr(a);
    let b = clean_bigint_ptr(b);
    if a.is_null() || b.is_null() {
        return i32::from(a == b);
    }
    // Constructors canonicalize sign extension, so equality needs no temporary.
    i32::from(unsafe {
        crate::bigint::BigIntHeader::all_limbs(a) == crate::bigint::BigIntHeader::all_limbs(b)
    })
}
pub(crate) fn string_to_bigint(raw: &str) -> Option<*mut BigIntHeader> {
    convert::parse_bigint_string(raw)
        .ok()
        .map(bigint_alloc_with_limbs)
}
pub(crate) fn bigint_cmp_f64(x: *const BigIntHeader, y: f64) -> i32 {
    if y.is_nan() {
        return 2;
    }
    if y == f64::INFINITY {
        return -1;
    }
    if y == f64::NEG_INFINITY {
        return 1;
    }
    let floor = y.floor();
    let c = match bigint_small(x) {
        // Both bounds are exact: -2^63 is an i64 and 2^63 is above all of them.
        Some(_) if floor >= I64_LIMIT => return -1,
        Some(_) if floor < -I64_LIMIT => return 1,
        Some(x) => ordering(x.cmp(&(floor as i64))),
        None => ordering(bigint_integer(x).cmp(&BigInt::from_f64(floor).expect("finite integer"))),
    };
    if c == 0 && y > floor {
        -1
    } else {
        c
    }
}
