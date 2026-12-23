//! perry's own math: `Math.*` exactly as Node 26 computes it, and the C
//! library names a native glibc Linux executable would otherwise load
//! `libm.so` for (feature `c-abi`).
//!
//! - [`fdlibm`]: V8 14.6 `base::ieee754` (fdlibm), every `Math` function but
//!   `pow` and `hypot`.
//! - [`hypot`]: V8's Torque `Math.hypot`.
//! - [`pow`]: glibc's `pow` (ARM optimized-routines), which is what Node's
//!   `Math.pow` calls on Linux. [`js_pow`] is `Math.pow` on every platform:
//!   off glibc Linux it is the platform's `pow`, as in Node.
//! - [`exp2`]: glibc's `exp2` (ARM optimized-routines), for the C name only.
//! - [`float`]: the single-precision C names, each the double function above
//!   rounded once to `f32`.
//!
//! Nothing here may call a C math function: on glibc Linux those names
//! resolve to this crate. Only `sqrt` (an instruction) and the `libm` crate's
//! exact `floor`/`scalbn` are used.

pub mod exp2;
pub mod fdlibm;
pub mod float;
pub mod hypot;
pub mod pow;
mod pow_data;

#[cfg(all(feature = "c-abi", target_os = "linux", target_env = "gnu"))]
pub mod c_abi;

pub use fdlibm::{
    acos, acosh, asin, asinh, atan, atan2, atanh, cbrt, cos, cosh, exp, expm1, log, log10, log1p,
    log2, sin, sinh, tan, tanh,
};
pub use hypot::{hypot2, hypot3, hypot_n};

/// `Math.pow(base, exponent)` / `base ** exponent` (numbers already).
///
/// ECMAScript differs from IEEE `pow` in two cases: a NaN exponent is always
/// NaN (IEEE `pow(1, NaN)` is 1), and `|base| == 1` with an infinite exponent
/// is NaN (IEEE gives 1). Everything else is the C library's `pow`, as in
/// Node: glibc's on Linux (ported here, so no `libm.so`), the platform's
/// elsewhere.
pub fn js_pow(base: f64, exponent: f64) -> f64 {
    if exponent.is_nan() {
        return f64::NAN;
    }
    if exponent.is_infinite() && fabs(base) == 1.0 {
        return f64::NAN;
    }
    platform_pow(base, exponent)
}

/// `base ** exponent` for a compile-time fold: `Some` only when the result
/// does not depend on the CPU that runs the program or the compiler, i.e. when
/// the plain and the FMA build of glibc `pow` return the same bits (and, off
/// linux-gnu, the platform `pow` of the compile host agrees too). Otherwise
/// `None`: leave the expression to the runtime call.
pub fn js_pow_const(base: f64, exponent: f64) -> Option<f64> {
    if exponent.is_nan() || (exponent.is_infinite() && fabs(base) == 1.0) {
        return Some(f64::NAN);
    }
    let plain = pow::pow_plain(base, exponent);
    let fused = pow::pow_fused_portable(base, exponent);
    let agree = |a: f64, b: f64| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan());
    if !agree(plain, fused) {
        return None;
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    if !agree(plain, base.powf(exponent)) {
        return None;
    }
    Some(plain)
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[inline(always)]
fn platform_pow(x: f64, y: f64) -> f64 {
    pow::pow(x, y)
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
#[inline(always)]
fn platform_pow(x: f64, y: f64) -> f64 {
    x.powf(y)
}

#[inline(always)]
fn fabs(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & 0x7FFF_FFFF_FFFF_FFFF)
}

/// High word of `x` as a signed int (fdlibm `GET_HIGH_WORD`).
#[inline(always)]
pub(crate) fn hi(x: f64) -> i32 {
    (x.to_bits() >> 32) as i32
}

/// Low word of `x` (fdlibm `GET_LOW_WORD`).
#[inline(always)]
pub(crate) fn lo(x: f64) -> u32 {
    x.to_bits() as u32
}

/// fdlibm `INSERT_WORDS`.
#[inline(always)]
pub(crate) fn from_words(hi: u32, lo: u32) -> f64 {
    f64::from_bits(((hi as u64) << 32) | lo as u64)
}

/// fdlibm `SET_HIGH_WORD`.
#[inline(always)]
pub(crate) fn with_hi(x: f64, hi: u32) -> f64 {
    f64::from_bits((x.to_bits() & 0xFFFF_FFFF) | ((hi as u64) << 32))
}

/// fdlibm `SET_LOW_WORD`.
#[inline(always)]
pub(crate) fn with_lo(x: f64, lo: u32) -> f64 {
    f64::from_bits((x.to_bits() & 0xFFFF_FFFF_0000_0000) | lo as u64)
}

/// `a * b + c` the way clang compiles it in V8 (`-ffp-contract=on`): one fused
/// multiply-add on aarch64, a multiply and an add on targets without a
/// baseline FMA. The two Nodes disagree in the last bit for about 1 in 4000
/// inputs; this makes the same choice per target (Rust never contracts on its
/// own).
#[inline(always)]
pub(crate) fn madd(a: f64, b: f64, c: f64) -> f64 {
    #[cfg(target_arch = "aarch64")]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        a * b + c
    }
}

#[cfg(test)]
mod const_fold_tests {
    use super::*;

    #[test]
    fn pow_const_folds_only_when_fma_and_plain_agree() {
        assert_eq!(js_pow_const(2.0, 3.0), Some(8.0));
        assert!(js_pow_const(1.0, f64::INFINITY).unwrap().is_nan());
        // Search for operand pairs where the two builds differ.
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let (mut differ, mut agree) = (None, None);
        for _ in 0..200_000 {
            let x = 0.5 + (next() >> 11) as f64 / (1u64 << 53) as f64 * 9.5;
            let y = 0.5 + (next() >> 11) as f64 / (1u64 << 53) as f64 * 40.0;
            let (p, f) = (pow::pow_plain(x, y), pow::pow_fused_portable(x, y));
            if p.to_bits() != f.to_bits() {
                differ.get_or_insert((x, y));
            } else {
                agree.get_or_insert((x, y));
            }
            if differ.is_some() && agree.is_some() {
                break;
            }
        }
        let (x, y) = differ.expect("no pair where plain and fused pow differ");
        assert_eq!(js_pow_const(x, y), None, "{x} ** {y}");
        let (x, y) = agree.unwrap();
        assert_eq!(
            js_pow_const(x, y).map(f64::to_bits),
            Some(pow::pow_plain(x, y).to_bits())
        );
    }
}
