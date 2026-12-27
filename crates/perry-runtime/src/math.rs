//! Math operations runtime support

use rand::RngExt;

/// Math.trunc(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_trunc(value: f64) -> f64 {
    crate::builtins::js_number_coerce(value).trunc()
}

/// Math.round(x) -> number. ECMA-262 21.3.2.28 round-half-toward-+∞ with -0
/// preservation. The naive `floor(x + 0.5)` mis-rounds `0.5 - ε/4` (the `+ 0.5`
/// add pre-rounds up to 1.0) and large odd integers where the `.5` is lost; see
/// `js_math_round_value` (test262 Math/round/S15.8.2.15_A7).
#[unsafe(no_mangle)]
pub extern "C" fn js_math_round(value: f64) -> f64 {
    let rounded = crate::object::js_math_round_value(crate::builtins::js_number_coerce(value));
    // P3 B1 negative control (REVIEW-p3 D4): a runtime
    // built with `PERRY_FACTS_SABOTAGE=canonnum` returns an INT32-boxed word
    // from this declared-NUM builtin, so a consumer that trusts the NUM fact
    // must be caught by its check-mode witness (rc 86). Build-time, so an
    // ordinary build compiles the branch away.
    if matches!(option_env!("PERRY_FACTS_SABOTAGE"), Some("canonnum"))
        && rounded.fract() == 0.0
        && rounded.abs() < 2_147_483_648.0
    {
        return f64::from_bits(crate::value::INTERNAL_WORD_TAG | (rounded as i32 as u32 as u64));
    }
    rounded
}

/// Math.sign(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_sign(value: f64) -> f64 {
    let n = crate::builtins::js_number_coerce(value);
    if n == 0.0 || n.is_nan() {
        n
    } else if n.is_sign_negative() {
        -1.0
    } else {
        1.0
    }
}

fn js_math_to_int32(value: f64) -> i32 {
    let n = crate::builtins::js_number_coerce(value);
    // ES ToInt32 without a floating-point remainder (#10511): one
    // truncating conversion for |n| < 2^63, the exponent rule beyond.
    crate::value::dyn_to_int32(n)
}

/// Math.imul(a, b) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_imul(a: f64, b: f64) -> f64 {
    js_math_to_int32(a).wrapping_mul(js_math_to_int32(b)) as f64
}

/// Math.pow(base, exponent) -> number: the JavaScript cases (a NaN exponent,
/// `|base| == 1` with an infinite exponent) and then the C library's `pow`,
/// as Node: glibc's on Linux (perry-math's port), the platform's elsewhere.
#[unsafe(no_mangle)]
pub extern "C" fn js_math_pow(base: f64, exp: f64) -> f64 {
    perry_math::js_pow(base, exp)
}

/// Floating-point modulo using the C library's fmod
/// This is often faster than the inline computation a - trunc(a/b) * b
#[unsafe(no_mangle)]
pub extern "C" fn js_math_fmod(a: f64, b: f64) -> f64 {
    a % b // Rust's % operator maps to libm fmod
}

/// Math.log(x) -> number (natural logarithm)
#[unsafe(no_mangle)]
pub extern "C" fn js_math_log(x: f64) -> f64 {
    perry_math::log(x)
}

/// Math.log2(x) -> number (base-2 logarithm)
#[unsafe(no_mangle)]
pub extern "C" fn js_math_log2(x: f64) -> f64 {
    perry_math::log2(x)
}

/// Math.log10(x) -> number (base-10 logarithm)
#[unsafe(no_mangle)]
pub extern "C" fn js_math_log10(x: f64) -> f64 {
    perry_math::log10(x)
}

/// Math.sin(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_sin(x: f64) -> f64 {
    perry_math::sin(x)
}

/// Math.cos(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_cos(x: f64) -> f64 {
    perry_math::cos(x)
}

/// Math.tan(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_tan(x: f64) -> f64 {
    perry_math::tan(x)
}

/// Math.asin(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_asin(x: f64) -> f64 {
    perry_math::asin(x)
}

/// Math.acos(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_acos(x: f64) -> f64 {
    perry_math::acos(x)
}

/// Math.atan(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_atan(x: f64) -> f64 {
    perry_math::atan(x)
}

/// Math.atan2(y, x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_atan2(y: f64, x: f64) -> f64 {
    perry_math::atan2(y, x)
}

/// Math.cbrt(x) -> number — cube root
#[unsafe(no_mangle)]
pub extern "C" fn js_math_cbrt(x: f64) -> f64 {
    perry_math::cbrt(x)
}

/// Math.fround(x) -> number — nearest 32-bit float
#[unsafe(no_mangle)]
pub extern "C" fn js_math_fround(x: f64) -> f64 {
    x as f32 as f64
}

/// IEEE-754 binary16 bits of `x`: round to nearest, ties to even, on the bits
/// (exact, no float arithmetic). NaN packs as the quiet NaN 0x7E00, like V8.
pub(crate) fn f64_to_binary16(x: f64) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 48) & 0x8000) as u16;
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let mant = bits & 0x000f_ffff_ffff_ffff;
    if exp == 0x7ff {
        return sign | if mant != 0 { 0x7e00 } else { 0x7c00 };
    }
    // The binary16 biased exponent of `x`, before rounding.
    let e = exp - 1023 + 15;
    if e >= 31 {
        return sign | 0x7c00;
    }
    // Keep the top bits of the significand that binary16 holds (10 for a
    // normal, fewer for a subnormal) and round the dropped ones; a carry out
    // of the significand moves into the exponent, up to infinity.
    let (kept, shift) = if e > 0 {
        (((e as u64) << 52) | mant, 42u32)
    } else if e >= -10 {
        (mant | (1u64 << 52), (43 - e) as u32)
    } else {
        return sign; // below half the smallest subnormal: +-0
    };
    let mut half = kept >> shift;
    let rest = kept & ((1u64 << shift) - 1);
    let tie = 1u64 << (shift - 1);
    if rest > tie || (rest == tie && half & 1 == 1) {
        half += 1;
    }
    sign | half as u16
}

/// The number an IEEE-754 binary16 bit pattern denotes.
pub(crate) fn binary16_to_f64(bits: u16) -> f64 {
    let sign = ((bits & 0x8000) as u64) << 48;
    let exp = ((bits >> 10) & 0x1f) as u64;
    let mant = (bits & 0x3ff) as u64;
    let magnitude = match exp {
        // m * 2^-24, exact
        0 => mant as f64 * (1.0 / 16_777_216.0),
        31 if mant == 0 => f64::INFINITY,
        31 => return f64::NAN,
        e => f64::from_bits(((e + 1023 - 15) << 52) | (mant << 42)),
    };
    f64::from_bits(magnitude.to_bits() | sign)
}

/// Math.f16round(x) -> number — nearest IEEE-754 binary16 value
#[unsafe(no_mangle)]
pub extern "C" fn js_math_f16round(value: f64) -> f64 {
    let x = crate::builtins::js_number_coerce(value);
    if x.is_nan() {
        return x;
    }
    binary16_to_f64(f64_to_binary16(x))
}

/// Math.clz32(x) -> number — count leading zeros of 32-bit integer
#[unsafe(no_mangle)]
pub extern "C" fn js_math_clz32(x: f64) -> f64 {
    // JS spec: ToUint32(x) first. `x as i64 as u32` SATURATES for |x| >= 2^63
    // (Math.clz32(1e20) came out 0 instead of 1); use truncate-mod-2^32.
    let n = if !x.is_finite() {
        0u32
    } else {
        x.trunc().rem_euclid(4_294_967_296.0) as u32
    };
    n.leading_zeros() as f64
}

/// Math.exp(x) -> number: V8's `base::ieee754::exp` (perry-math).
///
/// ECMAScript leaves the result implementation-approximated, and the platform
/// libms (glibc, Apple's libm) round differently from V8 in the last bit for
/// some inputs: `Math.exp(-0.5 * 16 / (22 / 3) ** 2)` is `0.8617756314171563`
/// in Node and `...564` from libm. Programs print, hash and generate code from
/// these values (three.js bakes Gaussian blur weights into its WGSL), so
/// Perry computes every `Math` function with V8's algorithm.
#[unsafe(no_mangle)]
pub extern "C" fn js_math_exp(x: f64) -> f64 {
    perry_math::exp(x)
}

/// Math.expm1(x) -> number — exp(x) - 1 with high precision near 0
#[unsafe(no_mangle)]
pub extern "C" fn js_math_expm1(x: f64) -> f64 {
    perry_math::expm1(x)
}

/// Math.log1p(x) -> number — log(1 + x) with high precision near 0
#[unsafe(no_mangle)]
pub extern "C" fn js_math_log1p(x: f64) -> f64 {
    perry_math::log1p(x)
}

/// Math.sinh(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_sinh(x: f64) -> f64 {
    perry_math::sinh(x)
}

/// Math.cosh(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_cosh(x: f64) -> f64 {
    perry_math::cosh(x)
}

/// Math.tanh(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_tanh(x: f64) -> f64 {
    perry_math::tanh(x)
}

/// Math.asinh(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_asinh(x: f64) -> f64 {
    perry_math::asinh(x)
}

/// Math.acosh(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_acosh(x: f64) -> f64 {
    perry_math::acosh(x)
}

/// Math.atanh(x) -> number
#[unsafe(no_mangle)]
pub extern "C" fn js_math_atanh(x: f64) -> f64 {
    perry_math::atanh(x)
}

/// Math.hypot(a, b) -> number, V8's algorithm (perry-math).
#[unsafe(no_mangle)]
pub extern "C" fn js_math_hypot(a: f64, b: f64) -> f64 {
    perry_math::hypot2(a, b)
}

/// `Math.hypot(a1..an)` over `n` numbers at `args` (ToNumber already done by
/// the caller). Three arguments and more than three use V8's own algorithms,
/// which are not pairwise `hypot`.
///
/// # Safety
/// `args` must point at `n` readable `f64`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_math_hypot_n(args: *const f64, n: u32) -> f64 {
    // SAFETY: the caller passes `n` readable doubles.
    let values = unsafe { std::slice::from_raw_parts(args, n as usize) };
    perry_math::hypot_n(values)
}

/// Math.random() -> number (0 <= x < 1)
#[unsafe(no_mangle)]
pub extern "C" fn js_math_random() -> f64 {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("random.Math", &format!("{:?}", ()), || {
            crate::effect!(host_read, random);
            let mut rng = rand::rng();
            rng.random::<f64>()
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        {
            crate::effect!(host_read, random);
            let mut rng = rand::rng();
            rng.random::<f64>()
        }
    }
}

/// `Math.min(...value)` when `is_min` is not 0, else `Math.max(...value)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_math_minmax_spread(value: f64, is_min: i32) -> f64 {
    let is_min = is_min != 0;
    if let Some(arr) = crate::array::dense_spread_source(value) {
        let mut acc = MinMax::new(is_min);
        // SAFETY: nothing ran since `arr` was answered, and `add` only compares.
        let (done, len) = unsafe {
            (
                crate::array::number_prefix_resolved(arr, |n| acc.add(n)),
                (*arr).length,
            )
        };
        if done == len {
            return acc.finish();
        }
        return math_minmax_from(acc, arr, done, len);
    }
    let list = crate::object::js_array_like_to_array(value);
    math_minmax_array(list as i64, is_min)
}

/// The running result of `Math.min` / `Math.max` (sec-math.min step 4). NaN
/// wins, but only at the end: every argument is converted first, observably
/// (test262 min/Math.min_each-element-coerced).
struct MinMax {
    is_min: bool,
    result: f64,
    saw_nan: bool,
}

impl MinMax {
    #[inline(always)]
    fn new(is_min: bool) -> Self {
        let result = if is_min {
            f64::INFINITY
        } else {
            f64::NEG_INFINITY
        };
        Self {
            is_min,
            result,
            saw_nan: false,
        }
    }

    /// -0 is smaller than +0 here; IEEE `<` and `>` treat them as equal.
    #[inline(always)]
    fn add(&mut self, num: f64) {
        let result = self.result;
        if num.is_nan() {
            self.saw_nan = true;
        } else if self.is_min {
            if num < result || (num == 0.0 && result == 0.0 && num.is_sign_negative()) {
                self.result = num;
            }
        } else if num > result || (num == 0.0 && result == 0.0 && num.is_sign_positive()) {
            self.result = num;
        }
    }

    #[inline(always)]
    fn finish(self) -> f64 {
        if self.saw_nan {
            f64::NAN
        } else {
            self.result
        }
    }
}

/// `Math.min` / `Math.max` over the elements of an array a spread passes.
fn math_minmax_array(arr_ptr: i64, is_min: bool) -> f64 {
    let mut acc = MinMax::new(is_min);
    if arr_ptr == 0 {
        return acc.finish();
    }
    let arr = arr_ptr as *const crate::ArrayHeader;
    let len = crate::array::js_array_length(arr);
    let done = crate::array::dense_number_prefix(arr, |n| acc.add(n));
    if done == len {
        return acc.finish();
    }
    math_minmax_from(acc, arr, done, len)
}

/// Goes on from `acc`, the result over the first `done` of the `len` elements
/// of `arr`, which were Numbers. The elements are the arguments: all are read
/// before the first is converted. A `valueOf` can collect and can change the
/// array, so the rest is listed first, in roots.
fn math_minmax_from(mut acc: MinMax, arr: *const crate::ArrayHeader, done: u32, len: u32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_raw_const_ptr(arr);
    let values: Vec<_> = (done..len)
        .map(|i| {
            scope.root_nanbox_f64(source.with_const_ptr::<crate::ArrayHeader, _>(|arr| {
                crate::array::js_array_get_f64(arr, i)
            }))
        })
        .collect();
    for value in &values {
        acc.add(crate::builtins::js_number_coerce(value.get_nanbox_f64()));
    }
    acc.finish()
}

/// ToNumber over `n` already-evaluated arguments, in order, then the spec
/// reduction (`min`: NaN wins, -0 < +0). The arguments are copied into temp
/// roots first and re-read one at a time, so a `valueOf` that collects cannot
/// leave a later argument stale. Called by generated code for a `Math.min` /
/// `Math.max` with at least one argument not proven to be a plain number.
#[inline(never)]
unsafe fn math_minmax_n(args: *const f64, n: u32, is_min: bool) -> f64 {
    use crate::gc::{js_gc_temp_root_get, js_gc_temp_root_push, js_gc_temp_root_truncate};
    let mut acc = MinMax::new(is_min);
    if n == 0 {
        return acc.finish();
    }
    let mut base = 0;
    for i in 0..n as usize {
        let idx = js_gc_temp_root_push((*args.add(i)).to_bits());
        if i == 0 {
            base = idx;
        }
    }
    for i in 0..n {
        acc.add(crate::builtins::js_number_coerce(f64::from_bits(
            js_gc_temp_root_get(base + i),
        )));
    }
    js_gc_temp_root_truncate(base);
    acc.finish()
}

/// `Math.min(a1..an)` over `n` NaN-boxed values at `args` (see [`math_minmax_n`]).
///
/// # Safety
/// `args` must point at `n` readable `f64`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_math_min_n(args: *const f64, n: u32) -> f64 {
    math_minmax_n(args, n, true)
}

/// `Math.max(a1..an)` over `n` NaN-boxed values at `args` (see [`math_minmax_n`]).
///
/// # Safety
/// `args` must point at `n` readable `f64`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_math_max_n(args: *const f64, n: u32) -> f64 {
    math_minmax_n(args, n, false)
}

/// Fixed-arity entry points for `Math.min/max` with 2, 3 or 4 operands: the
/// operands arrive in registers (no stack buffer at the call site), are spilled
/// into a callee-local array and handed to the one implementation,
/// [`math_minmax_n`], so the semantics cannot drift from the N-ary helper.
macro_rules! math_minmax_fixed {
    ($name:ident, $is_min:expr_2021, $n:expr_2021, $($arg:ident),+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name($($arg: f64),+) -> f64 {
            let args = [$($arg),+];
            // SAFETY: `args` holds exactly `$n` readable f64s.
            unsafe { math_minmax_n(args.as_ptr(), $n, $is_min) }
        }
    };
}
math_minmax_fixed!(js_math_min_2, true, 2, a, b);
math_minmax_fixed!(js_math_min_3, true, 3, a, b, c);
math_minmax_fixed!(js_math_min_4, true, 4, a, b, c, d);
math_minmax_fixed!(js_math_max_2, false, 2, a, b);
math_minmax_fixed!(js_math_max_3, false, 3, a, b, c);
math_minmax_fixed!(js_math_max_4, false, 4, a, b, c, d);

#[cfg(test)]
mod tests {
    use super::*;

    /// `js_math_exp` is Node's `Math.exp` bit for bit. The first three inputs
    /// are ones where arm64 and x86-64 Node disagree (FMA contraction in V8's
    /// build, see `js_math_exp`); the rest agree on both.
    #[test]
    fn js_math_exp_matches_node_bits() {
        let split: [(f64, f64, f64); 3] = [
            // (x, arm64 Node, x86-64 Node)
            (-0.27762589510530233, 0.7575801829621506, 0.7575801829621505),
            (1.0231953831389546, 2.782070356661735, 2.7820703566617344),
            (
                -25.956580764614046,
                5.335808135302985e-12,
                5.335808135302986e-12,
            ),
        ];
        for (x, arm64, x86) in split {
            let want = if cfg!(target_arch = "aarch64") {
                arm64
            } else {
                x86
            };
            assert_eq!(js_math_exp(x).to_bits(), want.to_bits(), "exp({x})");
        }
        let common: [(f64, f64); 8] = [
            // three.js BloomNode's 22-tap Gaussian weight: libm gives ...564.
            (
                -0.5 * 16.0 / ((22.0 / 3.0) * (22.0 / 3.0)),
                0.8617756314171563,
            ),
            (1.0, std::f64::consts::E),
            (-1.0, 0.36787944117144233),
            (709.78, 1.7928227943945155e308),
            (-745.13, 5e-324),
            (1e-300, 1.0),
            (f64::INFINITY, f64::INFINITY),
            (f64::NEG_INFINITY, 0.0),
        ];
        for (x, want) in common {
            assert_eq!(js_math_exp(x).to_bits(), want.to_bits(), "exp({x})");
        }
        assert_eq!(js_math_exp(-0.0).to_bits(), 1.0f64.to_bits());
        assert!(js_math_exp(f64::NAN).is_nan());
        assert_eq!(js_math_exp(710.0), f64::INFINITY);
        assert_eq!(js_math_exp(-746.0).to_bits(), 0.0f64.to_bits());
    }

    #[test]
    fn js_math_minmax_fixed_arity_matches_n() {
        let cases: [[f64; 4]; 4] = [
            [3.0, -0.0, 0.0, 1.0],
            [0.0, -0.0, -0.0, 5.0],
            [1.0, f64::NAN, 2.0, 0.5],
            [-7.0, 2.0, 9.0, -0.0],
        ];
        for c in cases {
            let same = |x: f64, y: f64| x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan());
            unsafe {
                assert!(same(
                    js_math_min_2(c[0], c[1]),
                    js_math_min_n(c.as_ptr(), 2)
                ));
                assert!(same(
                    js_math_max_2(c[0], c[1]),
                    js_math_max_n(c.as_ptr(), 2)
                ));
                assert!(same(
                    js_math_min_3(c[0], c[1], c[2]),
                    js_math_min_n(c.as_ptr(), 3)
                ));
                assert!(same(
                    js_math_max_3(c[0], c[1], c[2]),
                    js_math_max_n(c.as_ptr(), 3)
                ));
                assert!(same(
                    js_math_min_4(c[0], c[1], c[2], c[3]),
                    js_math_min_n(c.as_ptr(), 4)
                ));
                assert!(same(
                    js_math_max_4(c[0], c[1], c[2], c[3]),
                    js_math_max_n(c.as_ptr(), 4)
                ));
            }
        }
    }

    fn is_neg_zero(value: f64) -> bool {
        value == 0.0 && value.is_sign_negative()
    }

    #[test]
    fn js_math_minmax_n_orders_and_signed_zero() {
        let a = [3.0f64, -0.0, 0.0];
        unsafe {
            assert!(js_math_min_n(a.as_ptr(), 3).is_sign_negative());
            assert_eq!(js_math_max_n(a.as_ptr(), 3), 3.0);
            let z = [-0.0f64, 0.0];
            assert!(js_math_max_n(z.as_ptr(), 2).is_sign_positive());
            let nan = [1.0f64, f64::NAN, 2.0];
            assert!(js_math_min_n(nan.as_ptr(), 3).is_nan());
            assert!(js_math_max_n(nan.as_ptr(), 3).is_nan());
        }
    }

    #[test]
    fn js_math_sign_preserves_nan_and_signed_zero() {
        assert_eq!(js_math_sign(7.0), 1.0);
        assert_eq!(js_math_sign(-7.0), -1.0);
        assert!(js_math_sign(f64::NAN).is_nan());
        assert!(is_neg_zero(js_math_sign(-0.0)));
        assert_eq!(js_math_sign(0.0).to_bits(), 0.0f64.to_bits());
    }

    #[test]
    fn js_math_trunc_preserves_nan_infinity_and_signed_zero() {
        assert_eq!(js_math_trunc(7.9), 7.0);
        assert_eq!(js_math_trunc(-7.9), -7.0);
        assert!(js_math_trunc(f64::NAN).is_nan());
        assert_eq!(js_math_trunc(f64::INFINITY), f64::INFINITY);
        assert_eq!(js_math_trunc(f64::NEG_INFINITY), f64::NEG_INFINITY);
        assert!(is_neg_zero(js_math_trunc(-0.0)));
    }

    #[test]
    fn js_math_round_matches_spec_half_and_neg_zero() {
        // Half rounds toward +∞.
        assert_eq!(js_math_round(0.5), 1.0);
        assert_eq!(js_math_round(2.5), 3.0);
        assert_eq!(js_math_round(-0.5), 0.0);
        assert!(is_neg_zero(js_math_round(-0.5)));
        assert!(is_neg_zero(js_math_round(-0.25)));
        // `0.5 - ε/4` is strictly below a half → +0, where floor(x+0.5) gives 1.
        let x = 0.5 - f64::EPSILON / 4.0;
        assert_eq!(js_math_round(x), 0.0);
        assert!(!is_neg_zero(js_math_round(x)));
        // Large odd integers are returned unchanged (the `.5` add would vanish).
        let big = 1.0 / f64::EPSILON + 1.0;
        assert_eq!(js_math_round(big), big);
        assert_eq!(js_math_round(-big), -big);
        // NaN / ±0 / ±Infinity pass through.
        assert!(js_math_round(f64::NAN).is_nan());
        assert!(is_neg_zero(js_math_round(-0.0)));
        assert_eq!(js_math_round(f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn js_math_imul_applies_to_int32_semantics() {
        assert_eq!(js_math_imul(2.0, 4.0), 8.0);
        assert_eq!(js_math_imul(f64::NAN, 5.0), 0.0);
        assert_eq!(js_math_imul(f64::INFINITY, 5.0), 0.0);
        assert_eq!(js_math_imul(4_294_967_295.0, 5.0), -5.0);
        assert_eq!(js_math_imul(2_147_483_647.0, 2.0), -2.0);
    }
}
