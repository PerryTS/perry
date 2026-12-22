//! IEEE `pow`: a port of the ARM optimized-routines `pow` (`math/pow.c`), the
//! source glibc ships as its `pow` since 2.28, so the results equal glibc's
//! (and so Node's on Linux, whose `Math.pow` is the C library's `pow`).
//!
//! Copyright (c) 2018-2026, Arm Limited.
//! SPDX-License-Identifier: MIT OR Apache-2.0 WITH LLVM-exception
//!
//! glibc builds it twice on x86-64 and picks one per CPU (ifunc): the baseline
//! build, and one compiled with `-mfma -mavx2`, where `HAVE_FAST_FMA` selects
//! the explicit `fma` code and GCC (`-ffp-contract=fast`) fuses 18 further
//! multiply-adds, across statements too. `pow_impl::<true>` is that second
//! build: every [`fm`] site below is one of the 21 `vfmadd` of glibc's
//! `__pow_fma` (GCC's GIMPLE `.FMA` list for `pow.c`), and nothing else is
//! fused. [`pow`] makes glibc's choice: FMA and AVX2 usable means the fused
//! path. aarch64 glibc always has FMA, and also rounds to integer with
//! `round`/`lround` (`TOINT_INTRINSICS`).

use crate::pow_data::*;

const POW_LOG_TABLE_BITS: u32 = 7;
const N_LOG: u64 = 1 << POW_LOG_TABLE_BITS;
const EXP_TABLE_BITS: u32 = 7;
const N_EXP: u64 = 1 << EXP_TABLE_BITS;
const OFF: u64 = 0x3fe6955500000000;
const SIGN_BIAS: u32 = 0x800 << EXP_TABLE_BITS;

#[inline(always)]
fn asdouble(u: u64) -> f64 {
    f64::from_bits(u)
}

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

/// Returns 0 if not int, 1 if odd int, 2 if even int. The argument is the bit
/// representation of a non-zero finite floating-point value.
#[inline(always)]
fn checkint(iy: u64) -> i32 {
    let e = (iy >> 52 & 0x7ff) as i32;
    if e < 0x3ff {
        return 0;
    }
    if e > 0x3ff + 52 {
        return 2;
    }
    if iy & ((1u64 << (0x3ff + 52 - e)) - 1) != 0 {
        return 0;
    }
    if iy & (1u64 << (0x3ff + 52 - e)) != 0 {
        return 1;
    }
    2
}

/// Returns true if input is the bit representation of 0, infinity or nan.
#[inline(always)]
fn zeroinfnan(i: u64) -> bool {
    (2u64.wrapping_mul(i)).wrapping_sub(1) >= 2 * f64::INFINITY.to_bits() - 1
}

#[inline(always)]
fn issignaling(x: f64) -> bool {
    let ix = x.to_bits();
    2u64.wrapping_mul(ix ^ 0x0008000000000000) > 2u64.wrapping_mul(0x7ff8000000000000)
}

#[inline(never)]
fn xflow(sign: u32, y: f64) -> f64 {
    core::hint::black_box(if sign != 0 { -y } else { y }) * y
}

fn math_uflow(sign: u32) -> f64 {
    xflow(sign, f64::from_bits(0x1000000000000000)) // 0x1p-767
}

fn math_oflow(sign: u32) -> f64 {
    xflow(sign, f64::from_bits(0x7000000000000000)) // 0x1p769
}

/// Compute y+tail = log(x) where the rounded result is y and tail has about
/// additional 15 bits precision. ix is the bit representation of x, but
/// normalized in the subnormal range using the sign bit for the exponent.
#[inline(always)]
fn log_inline<const F: bool>(ix: u64) -> (f64, f64) {
    let ln2hi = asdouble(LN2HI);
    let ln2lo = asdouble(LN2LO);
    let a = |i: usize| asdouble(POLY[i]);

    // x = 2^k z; where z is in range [OFF,2*OFF) and exact.
    // The range is split into N subintervals.
    // The ith subinterval contains z and c is near its center.
    let tmp = ix.wrapping_sub(OFF);
    let i = ((tmp >> (52 - POW_LOG_TABLE_BITS)) % N_LOG) as usize;
    let k = ((tmp as i64) >> 52) as i32; // arithmetic shift
    let iz = ix.wrapping_sub(tmp & (0xfffu64 << 52));
    let z = asdouble(iz);
    let kd = k as f64;

    // log(x) = k*Ln2 + log(c) + log1p(z/c-1).
    let invc = asdouble(LOG_TAB[i][0]);
    let logc = asdouble(LOG_TAB[i][1]);
    let logctail = asdouble(LOG_TAB[i][2]);

    // Note: 1/c is j/N or j/N/2 where j is an integer in [N,2N) and
    // |z/c - 1| < 1/N, so r = z/c - 1 is exactly representible.
    let (mut rhi, mut rlo) = (0.0, 0.0);
    let r = if F {
        z.mul_add(invc, -1.0)
    } else {
        // Split z such that rhi, rlo and rhi*rhi are exact and not subnormal.
        let zhi = asdouble(iz.wrapping_add(1u64 << 31) & (u64::MAX << 32));
        let zlo = z - zhi;
        rhi = zhi * invc - 1.0;
        rlo = zlo * invc;
        rhi + rlo
    };

    // k*Ln2 + log(c) + r.
    let t1 = fm::<F>(kd, ln2hi, logc);
    let t2 = t1 + r;
    let lo1 = fm::<F>(kd, ln2lo, logctail);
    let lo2 = t1 - t2 + r;

    // Evaluation is optimized assuming superscalar pipelined execution.
    let ar = a(0) * r; // A[0] = -0.5.
    let ar2 = r * ar;
    let ar3 = r * ar2;
    // k*Ln2 + log(c) + r + A[0]*r*r.
    let hi;
    let (lo3, lo4) = if F {
        hi = t2 + ar2;
        (ar.mul_add(r, -ar2), t2 - hi + ar2)
    } else {
        let arhi = a(0) * rhi;
        let arhi2 = rhi * arhi;
        hi = t2 + arhi2;
        (rlo * (ar + arhi), t2 - hi + arhi2)
    };
    // p = log1p(r) - r - A[0]*r*r.
    let q = fm::<F>(
        ar2,
        fm::<F>(ar2, fm::<F>(r, a(6), a(5)), fm::<F>(r, a(4), a(3))),
        fm::<F>(r, a(2), a(1)),
    );
    let lo = fm::<F>(ar3, q, lo1 + lo2 + lo3 + lo4);
    let y = hi + lo;
    let tail = hi - y + lo;
    (y, tail)
}

/// Handle cases that may overflow or underflow when computing the result that
/// is scale*(1+TMP) without intermediate rounding. The bit representation of
/// scale is in SBITS, however it has a computed exponent that may have
/// overflown into the sign bit so that needs to be adjusted before using it as
/// a double. (int32_t)KI is the k used in the argument reduction and exponent
/// adjustment of scale, positive k here means the result may overflow and
/// negative k means the result may underflow.
#[inline(always)]
fn specialcase<const F: bool>(tmp: f64, mut sbits: u64, ki: u64) -> f64 {
    if (ki & 0x80000000) == 0 {
        // k > 0, the exponent of scale might have overflowed by <= 460.
        sbits = sbits.wrapping_sub(1009u64 << 52);
        let scale = asdouble(sbits);
        let y = fm::<F>(tmp, scale, scale);
        // (The non-FMA build's y == 0x1p15 check only acts in non-nearest
        // rounding modes.)
        return y * f64::from_bits(0x7F00000000000000); // 0x1p1009
    }
    // k < 0, need special care in the subnormal range.
    sbits = sbits.wrapping_add(1022u64 << 52);
    let scale = asdouble(sbits);
    let st = scale * tmp;
    let mut y = scale + st;
    if y.abs() < 1.0 {
        // Round y to the right precision before scaling it into the subnormal
        // range to avoid double rounding that can cause 0.5+E/2 ulp error
        // where E is the worst-case ulp error outside the subnormal range. So
        // this is only useful if the goal is better than 1 ulp worst-case
        // error.
        let one = if y < 0.0 { -1.0 } else { 1.0 };
        let mut lo = scale - y + st;
        let hi = one + y;
        lo += one - hi + y;
        y = (hi + lo) - one;
        // Fix the sign of 0.
        if y == 0.0 {
            y = asdouble(sbits & 0x8000000000000000);
        }
    }
    f64::from_bits(0x0010000000000000) * y // 0x1p-1022
}

/// Computes sign*exp(x+xtail) where |xtail| < 2^-8/N and |xtail| <= |x|.
/// The sign_bias argument is SIGN_BIAS or 0 and sets the sign to -1 or 1.
#[inline(always)]
fn exp_inline<const F: bool>(x: f64, xtail: f64, sign_bias: u32) -> f64 {
    let invln2n = asdouble(INVLN2N);
    let negln2hin = asdouble(NEGLN2HIN);
    let negln2lon = asdouble(NEGLN2LON);
    let c = |i: usize| asdouble(EXP_POLY[i]);

    let mut abstop = top12(x) & 0x7ff;
    if abstop.wrapping_sub(top12(f64::from_bits(0x3c90000000000000)))
        >= top12(512.0) - top12(f64::from_bits(0x3c90000000000000))
    {
        if abstop.wrapping_sub(top12(f64::from_bits(0x3c90000000000000))) >= 0x80000000 {
            // Avoid spurious underflow for tiny x.
            // Note: 0 is common input.
            let one = 1.0 + x;
            return if sign_bias != 0 { -one } else { one };
        }
        if abstop >= top12(1024.0) {
            // Note: inf and nan are already handled.
            if x.to_bits() >> 63 != 0 {
                return math_uflow(sign_bias);
            } else {
                return math_oflow(sign_bias);
            }
        }
        // Large x is special cased below.
        abstop = 0;
    }

    // exp(x) = 2^(k/N) * exp(r), with exp(r) in [2^(-1/2N),2^(1/2N)].
    // x = ln2/N*k + r, with int k and r in [-ln2/2N, ln2/2N].
    let kd;
    let ki: u64;
    #[cfg(target_arch = "aarch64")]
    {
        let z = invln2n * x;
        kd = z.round();
        ki = (z.round() as i64) as u64;
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let shift = asdouble(SHIFT);
        // z - kd is in [-1, 1] in non-nearest rounding modes.
        let k = fm::<F>(invln2n, x, shift);
        ki = k.to_bits();
        kd = k - shift;
    }
    let mut r = fm::<F>(kd, negln2lon, fm::<F>(kd, negln2hin, x));
    // The code assumes 2^-200 < |xtail| < 2^-8/N.
    r += xtail;
    // 2^(k/N) ~= scale * (1 + tail).
    let idx = (2 * (ki % N_EXP)) as usize;
    let top = ki.wrapping_add(sign_bias as u64) << (52 - EXP_TABLE_BITS);
    let tail = asdouble(EXP_TAB[idx]);
    // This is only a valid scale when -1023*N < k < 1024*N.
    let sbits = EXP_TAB[idx + 1].wrapping_add(top);
    // exp(x) = 2^(k/N) * exp(r) ~= scale + scale * (tail + exp(r) - 1).
    // Evaluation is optimized assuming superscalar pipelined execution.
    let r2 = r * r;
    // Without fma the worst case error is 0.25/N ulp larger.
    // Worst case error is less than 0.5+1.11/N+(abs poly error * 2^53) ulp.
    let tmp = fm::<F>(
        r2 * r2,
        fm::<F>(r, c(3), c(2)),
        fm::<F>(r2, fm::<F>(r, c(1), c(0)), tail + r),
    );
    if abstop == 0 {
        return specialcase::<F>(tmp, sbits, ki);
    }
    let scale = asdouble(sbits);
    // Note: tmp == 0 or |tmp| > 2^-200 and scale > 2^-739, so there
    // is no spurious underflow here even without fma.
    fm::<F>(tmp, scale, scale)
}

#[inline(always)]
fn pow_impl<const F: bool>(x: f64, y: f64) -> f64 {
    let mut sign_bias: u32 = 0;
    let mut ix = x.to_bits();
    let iy = y.to_bits();
    let mut topx = top12(x);
    let topy = top12(y);
    if topx.wrapping_sub(0x001) >= 0x7ff - 0x001
        || (topy & 0x7ff).wrapping_sub(0x3be) >= 0x43e - 0x3be
    {
        // Note: if |y| > 1075 * ln2 * 2^53 ~= 0x1.749p62 then pow(x,y) = inf/0
        // and if |y| < 2^-54 / 1075 ~= 0x1.e7b6p-65 then pow(x,y) = +-1.
        // Special cases: (x < 0x1p-126 or inf or nan) or
        // (|y| < 0x1p-65 or |y| >= 0x1p63 or nan).
        if zeroinfnan(iy) {
            if iy.wrapping_mul(2) == 0 {
                return if issignaling(x) { x + y } else { 1.0 };
            }
            if ix == 1.0f64.to_bits() {
                return if issignaling(y) { x + y } else { 1.0 };
            }
            if ix.wrapping_mul(2) > 2 * f64::INFINITY.to_bits()
                || iy.wrapping_mul(2) > 2 * f64::INFINITY.to_bits()
            {
                return x + y;
            }
            if ix.wrapping_mul(2) == 2 * 1.0f64.to_bits() {
                return 1.0;
            }
            if (ix.wrapping_mul(2) < 2 * 1.0f64.to_bits()) == (iy >> 63 == 0) {
                return 0.0; // |x|<1 && y==inf or |x|>1 && y==-inf.
            }
            return y * y;
        }
        if zeroinfnan(ix) {
            let mut x2 = x * x;
            if ix >> 63 != 0 && checkint(iy) == 1 {
                x2 = -x2;
            }
            // Without the barrier some versions of clang hoist the 1/x2 and
            // thus division by zero exception can be signaled spuriously.
            return if iy >> 63 != 0 {
                core::hint::black_box(1.0 / x2)
            } else {
                x2
            };
        }
        // Here x and y are non-zero finite.
        if ix >> 63 != 0 {
            // Finite x < 0.
            let yint = checkint(iy);
            if yint == 0 {
                return f64::NAN; // __math_invalid
            }
            if yint == 1 {
                sign_bias = SIGN_BIAS;
            }
            ix &= 0x7fffffffffffffff;
            topx &= 0x7ff;
        }
        if (topy & 0x7ff).wrapping_sub(0x3be) >= 0x43e - 0x3be {
            // Note: sign_bias == 0 here because y is not odd.
            if ix == 1.0f64.to_bits() {
                return 1.0;
            }
            if (topy & 0x7ff) < 0x3be {
                // |y| < 2^-65, x^y ~= 1 + y*log(x).
                return if ix > 1.0f64.to_bits() {
                    1.0 + y
                } else {
                    1.0 - y
                };
            }
            return if (ix > 1.0f64.to_bits()) == (topy < 0x800) {
                math_oflow(0)
            } else {
                math_uflow(0)
            };
        }
        if topx == 0 {
            // Normalize subnormal x so exponent becomes negative.
            ix = (core::hint::black_box(x) * f64::from_bits(0x4330000000000000)).to_bits(); // 0x1p52
            ix &= 0x7fffffffffffffff;
            ix = ix.wrapping_sub(52u64 << 52);
        }
    }

    let (hi, lo) = log_inline::<F>(ix);
    let ehi;
    let elo;
    if F {
        ehi = y * hi;
        elo = y.mul_add(lo, y.mul_add(hi, -ehi));
    } else {
        let yhi = asdouble(iy & (u64::MAX << 27));
        let ylo = y - yhi;
        let lhi = asdouble(hi.to_bits() & (u64::MAX << 27));
        let llo = hi - lhi + lo;
        ehi = yhi * lhi;
        elo = ylo * lhi + y * llo; // |elo| < |y| * 0x1p-25.
    }
    exp_inline::<F>(ehi, elo, sign_bias)
}

/// The plain build (glibc's baseline x86-64 `pow`).
pub fn pow_plain(x: f64, y: f64) -> f64 {
    pow_impl::<false>(x, y)
}

/// The fused build (glibc's `__pow_fma`). Callers must check that the CPU has
/// FMA, as [`pow`] does.
///
/// # Safety
/// The CPU must support FMA.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "fma")]
pub unsafe fn pow_fused(x: f64, y: f64) -> f64 {
    pow_impl::<true>(x, y)
}

/// The fused build on any CPU (`mul_add` falls back to a correct software FMA),
/// for compile-time folds that must not depend on the build host.
pub fn pow_fused_portable(x: f64, y: f64) -> f64 {
    pow_impl::<true>(x, y)
}

/// IEEE `pow(x, y)` as glibc computes it on this CPU.
pub fn pow(x: f64, y: f64) -> f64 {
    #[cfg(target_arch = "aarch64")]
    {
        pow_impl::<true>(x, y)
    }
    #[cfg(target_arch = "x86_64")]
    {
        if cfg!(target_feature = "fma")
            || (std::is_x86_feature_detected!("fma") && std::is_x86_feature_detected!("avx2"))
        {
            // SAFETY: the CPU has FMA.
            unsafe { pow_fused(x, y) }
        } else {
            pow_impl::<false>(x, y)
        }
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        pow_impl::<false>(x, y)
    }
}
