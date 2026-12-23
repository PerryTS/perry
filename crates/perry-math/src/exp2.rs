//! IEEE `exp2`: a port of the ARM optimized-routines `exp2` (`math/exp2.c`),
//! the source glibc ships as its `exp2` since 2.28, with the table `pow`
//! already uses (`__exp_data`, 128 entries). Worst case 0.507 ulp (0.511
//! without fused multiply-adds).
//!
//! Copyright (c) 2018-2026, Arm Limited.
//! SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//!
//! glibc has one x86-64 build of it (no FMA ifunc variant), so
//! `exp2_impl::<false>` there gives glibc's bits. aarch64 GCC contracts every
//! multiply-add of the C source; the [`fm`] sites are those contractions.

use crate::pow_data::EXP_TAB;

const EXP_TABLE_BITS: u32 = 7;
const N: u64 = 1 << EXP_TABLE_BITS;
/// `0x1.8p52 / N`.
const SHIFT: f64 = f64::from_bits(0x42c8000000000000);
const C1: f64 = f64::from_bits(0x3fe62e42fefa39ef);
const C2: f64 = f64::from_bits(0x3fcebfbdff82c424);
const C3: f64 = f64::from_bits(0x3fac6b08d70cf4b5);
const C4: f64 = f64::from_bits(0x3f83b2abd24650cc);
const C5: f64 = f64::from_bits(0x3f55d7e09b4e3a84);

#[inline(always)]
fn top12(x: f64) -> u32 {
    (x.to_bits() >> 52) as u32
}

/// A multiply-add that the fused build computes with one rounding.
#[inline(always)]
fn fm<const F: bool>(a: f64, b: f64, c: f64) -> f64 {
    if F {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

/// Handles cases that may overflow or underflow when computing the result
/// that is scale*(1+TMP) without intermediate rounding. The bit
/// representation of scale is in SBITS, however it has a computed exponent
/// that may have overflown into the sign bit so that needs to be adjusted
/// before using it as a double. (int32_t)KI is the k used in the argument
/// reduction and exponent adjustment of scale, positive k here means the
/// result may overflow and negative k means the result may underflow.
#[inline(always)]
fn specialcase<const F: bool>(tmp: f64, mut sbits: u64, ki: u64) -> f64 {
    if (ki & 0x80000000) == 0 {
        // k > 0, the exponent of scale might have overflowed by 1.
        sbits = sbits.wrapping_sub(1u64 << 52);
        let scale = f64::from_bits(sbits);
        return 2.0 * fm::<F>(scale, tmp, scale);
    }
    // k < 0, need special care in the subnormal range.
    sbits = sbits.wrapping_add(1022u64 << 52);
    let scale = f64::from_bits(sbits);
    let mut y = fm::<F>(scale, tmp, scale);
    if y < 1.0 {
        // Round y to the right precision before scaling it into the subnormal
        // range to avoid double rounding that can cause 0.5+E/2 ulp error
        // where E is the worst-case ulp error outside the subnormal range.
        let mut lo = fm::<F>(scale, tmp, scale - y);
        let hi = 1.0 + y;
        lo += 1.0 - hi + y;
        y = (hi + lo) - 1.0;
    }
    f64::from_bits(0x0010000000000000) * y // 0x1p-1022
}

#[inline(always)]
fn exp2_impl<const F: bool>(x: f64) -> f64 {
    let mut abstop = top12(x) & 0x7ff;
    let tiny = top12(f64::from_bits(0x3c90000000000000)); // 0x1p-54
    if abstop.wrapping_sub(tiny) >= top12(512.0) - tiny {
        if abstop.wrapping_sub(tiny) >= 0x80000000 {
            // Avoid spurious underflow for tiny x. Note: 0 is common input.
            return 1.0 + x;
        }
        if abstop >= top12(1024.0) {
            if x.to_bits() == f64::NEG_INFINITY.to_bits() {
                return 0.0;
            }
            if abstop >= top12(f64::INFINITY) {
                return 1.0 + x;
            }
            if x.to_bits() >> 63 == 0 {
                return f64::from_bits(0x7000000000000000) * f64::from_bits(0x7000000000000000);
            } else if x.to_bits() >= (-1075.0f64).to_bits() {
                return f64::from_bits(0x1000000000000000) * f64::from_bits(0x1000000000000000);
            }
        }
        if x.to_bits() << 1 > 928.0f64.to_bits() << 1 {
            // Large x is special cased below.
            abstop = 0;
        }
    }

    // exp2(x) = 2^(k/N) * 2^r, with 2^r in [2^(-1/2N),2^(1/2N)].
    // x = k/N + r, with int k and r in [-1/2N, 1/2N].
    let kd = x + SHIFT;
    let ki = kd.to_bits(); // k
    let kd = kd - SHIFT; // k/N for int k
    let r = x - kd;
    // 2^(k/N) ~= scale * (1 + tail).
    let idx = (2 * (ki % N)) as usize;
    let top = ki << (52 - EXP_TABLE_BITS);
    let tail = f64::from_bits(EXP_TAB[idx]);
    // This is only a valid scale when -1023*N < k < 1024*N.
    let sbits = EXP_TAB[idx + 1].wrapping_add(top);
    // exp2(x) = 2^(k/N) * 2^r ~= scale + scale * (tail + 2^r - 1).
    let r2 = r * r;
    // Worst case error is less than 0.5+0.86/N+(abs poly error * 2^53) ulp.
    let tmp = fm::<F>(
        r2 * r2,
        fm::<F>(r, C5, C4),
        fm::<F>(r2, fm::<F>(r, C3, C2), fm::<F>(r, C1, tail)),
    );
    if abstop == 0 {
        return specialcase::<F>(tmp, sbits, ki);
    }
    let scale = f64::from_bits(sbits);
    // Note: tmp == 0 or |tmp| > 2^-65 and scale > 2^-928, so there is no
    // spurious underflow here even without fma.
    fm::<F>(scale, tmp, scale)
}

/// The plain build (glibc's x86-64 `exp2`).
pub fn exp2_plain(x: f64) -> f64 {
    exp2_impl::<false>(x)
}

/// The build with every multiply-add fused (aarch64 GCC's contractions).
pub fn exp2_fused(x: f64) -> f64 {
    exp2_impl::<true>(x)
}

/// IEEE `exp2(x)` (2 to the power `x`) as glibc computes it on this target.
pub fn exp2(x: f64) -> f64 {
    #[cfg(target_arch = "aarch64")]
    {
        exp2_impl::<true>(x)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        exp2_impl::<false>(x)
    }
}
