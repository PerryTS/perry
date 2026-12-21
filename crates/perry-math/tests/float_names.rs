//! The single-precision C names and `exp2`: special values exactly (C Annex F),
//! and a sweep over the float bit patterns against the platform's libm (this
//! test binary links the system one: the `c-abi` feature is off here).

use perry_math::exp2::exp2;
use perry_math::float as f;

mod sys {
    unsafe extern "C" {
        pub fn acosf(x: f32) -> f32;
        pub fn acoshf(x: f32) -> f32;
        pub fn asinf(x: f32) -> f32;
        pub fn asinhf(x: f32) -> f32;
        pub fn atanf(x: f32) -> f32;
        pub fn atanhf(x: f32) -> f32;
        pub fn cosf(x: f32) -> f32;
        pub fn coshf(x: f32) -> f32;
        pub fn exp2f(x: f32) -> f32;
        pub fn expm1f(x: f32) -> f32;
        pub fn hypotf(x: f32, y: f32) -> f32;
        pub fn log10f(x: f32) -> f32;
        pub fn log1pf(x: f32) -> f32;
        pub fn sinhf(x: f32) -> f32;
        pub fn tanf(x: f32) -> f32;
        pub fn tanhf(x: f32) -> f32;
        pub fn exp2(x: f64) -> f64;
        pub fn acos(x: f64) -> f64;
        pub fn acosh(x: f64) -> f64;
        pub fn asin(x: f64) -> f64;
        pub fn asinh(x: f64) -> f64;
        pub fn atan(x: f64) -> f64;
        pub fn atanh(x: f64) -> f64;
        pub fn cos(x: f64) -> f64;
        pub fn cosh(x: f64) -> f64;
        pub fn expm1(x: f64) -> f64;
        pub fn log10(x: f64) -> f64;
        pub fn log1p(x: f64) -> f64;
        pub fn sinh(x: f64) -> f64;
        pub fn tan(x: f64) -> f64;
        pub fn tanh(x: f64) -> f64;
    }
}

type Unary = (
    &'static str,
    fn(f32) -> f32,
    unsafe extern "C" fn(f32) -> f32,
    unsafe extern "C" fn(f64) -> f64,
);

const UNARY: &[Unary] = &[
    ("acosf", f::acosf, sys::acosf, sys::acos),
    ("acoshf", f::acoshf, sys::acoshf, sys::acosh),
    ("asinf", f::asinf, sys::asinf, sys::asin),
    ("asinhf", f::asinhf, sys::asinhf, sys::asinh),
    ("atanf", f::atanf, sys::atanf, sys::atan),
    ("atanhf", f::atanhf, sys::atanhf, sys::atanh),
    ("cosf", f::cosf, sys::cosf, sys::cos),
    ("coshf", f::coshf, sys::coshf, sys::cosh),
    ("exp2f", f::exp2f, sys::exp2f, sys::exp2),
    ("expm1f", f::expm1f, sys::expm1f, sys::expm1),
    ("log10f", f::log10f, sys::log10f, sys::log10),
    ("log1pf", f::log1pf, sys::log1pf, sys::log1p),
    ("sinhf", f::sinhf, sys::sinhf, sys::sinh),
    ("tanf", f::tanf, sys::tanf, sys::tan),
    ("tanhf", f::tanhf, sys::tanhf, sys::tanh),
];

/// Same bits, or both NaN.
fn same(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// Distance in floats between two non-NaN values (adjacent = 1, +0/-0 = 1).
fn ulps(a: f32, b: f32) -> u32 {
    let key = |v: f32| {
        let i = v.to_bits() as i32;
        if i < 0 {
            i32::MIN.wrapping_sub(i)
        } else {
            i
        }
    };
    (key(a) as i64 - key(b) as i64).unsigned_abs() as u32
}

const INF: f32 = f32::INFINITY;
const NAN: f32 = f32::NAN;
const TINY: f32 = f32::from_bits(1); // smallest subnormal
const SUB: f32 = f32::from_bits(0x0040_0000); // a mid subnormal
const HALF_PI: f32 = std::f32::consts::FRAC_PI_2;

type Case = (&'static str, fn(f32) -> f32, f32, f32);

#[test]
fn special_values() {
    #[rustfmt::skip]
    let cases: &[Case] = &[
        ("acosf", f::acosf, 1.0, 0.0), ("acosf", f::acosf, 0.0, HALF_PI),
        ("acosf", f::acosf, -0.0, HALF_PI), ("acosf", f::acosf, -1.0, std::f32::consts::PI),
        ("acosf", f::acosf, 1.0000001, NAN), ("acosf", f::acosf, INF, NAN), ("acosf", f::acosf, NAN, NAN),
        ("acoshf", f::acoshf, 1.0, 0.0), ("acoshf", f::acoshf, 0.5, NAN), ("acoshf", f::acoshf, INF, INF),
        ("acoshf", f::acoshf, -INF, NAN), ("acoshf", f::acoshf, NAN, NAN),
        ("asinf", f::asinf, 0.0, 0.0), ("asinf", f::asinf, -0.0, -0.0), ("asinf", f::asinf, 1.0, HALF_PI),
        ("asinf", f::asinf, -1.0, -HALF_PI), ("asinf", f::asinf, 2.0, NAN), ("asinf", f::asinf, TINY, TINY),
        ("asinf", f::asinf, -SUB, -SUB), ("asinf", f::asinf, NAN, NAN),
        ("asinhf", f::asinhf, 0.0, 0.0), ("asinhf", f::asinhf, -0.0, -0.0), ("asinhf", f::asinhf, INF, INF),
        ("asinhf", f::asinhf, -INF, -INF), ("asinhf", f::asinhf, TINY, TINY), ("asinhf", f::asinhf, NAN, NAN),
        ("atanf", f::atanf, 0.0, 0.0), ("atanf", f::atanf, -0.0, -0.0), ("atanf", f::atanf, INF, HALF_PI),
        ("atanf", f::atanf, -INF, -HALF_PI), ("atanf", f::atanf, -TINY, -TINY), ("atanf", f::atanf, NAN, NAN),
        ("atanhf", f::atanhf, 0.0, 0.0), ("atanhf", f::atanhf, -0.0, -0.0), ("atanhf", f::atanhf, 1.0, INF),
        ("atanhf", f::atanhf, -1.0, -INF), ("atanhf", f::atanhf, 1.5, NAN), ("atanhf", f::atanhf, SUB, SUB),
        ("atanhf", f::atanhf, NAN, NAN),
        ("cosf", f::cosf, 0.0, 1.0), ("cosf", f::cosf, -0.0, 1.0), ("cosf", f::cosf, TINY, 1.0),
        ("cosf", f::cosf, INF, NAN), ("cosf", f::cosf, -INF, NAN), ("cosf", f::cosf, NAN, NAN),
        ("coshf", f::coshf, 0.0, 1.0), ("coshf", f::coshf, -0.0, 1.0), ("coshf", f::coshf, INF, INF),
        ("coshf", f::coshf, -INF, INF), ("coshf", f::coshf, 89.5, INF), ("coshf", f::coshf, -89.5, INF),
        ("coshf", f::coshf, NAN, NAN),
        ("exp2f", f::exp2f, 0.0, 1.0), ("exp2f", f::exp2f, -0.0, 1.0), ("exp2f", f::exp2f, 10.0, 1024.0),
        ("exp2f", f::exp2f, 127.0, f32::from_bits(0x7f00_0000)), ("exp2f", f::exp2f, 128.0, INF),
        ("exp2f", f::exp2f, -126.0, f32::MIN_POSITIVE), ("exp2f", f::exp2f, -149.0, TINY),
        // 2^-150 is half the smallest subnormal: ties to even, 0.
        ("exp2f", f::exp2f, -150.0, 0.0), ("exp2f", f::exp2f, -149.5, TINY),
        ("exp2f", f::exp2f, -200.0, 0.0), ("exp2f", f::exp2f, INF, INF), ("exp2f", f::exp2f, -INF, 0.0),
        ("exp2f", f::exp2f, TINY, 1.0), ("exp2f", f::exp2f, NAN, NAN),
        ("expm1f", f::expm1f, 0.0, 0.0), ("expm1f", f::expm1f, -0.0, -0.0), ("expm1f", f::expm1f, INF, INF),
        ("expm1f", f::expm1f, -INF, -1.0), ("expm1f", f::expm1f, 89.0, INF), ("expm1f", f::expm1f, -SUB, -SUB),
        ("expm1f", f::expm1f, NAN, NAN),
        ("log10f", f::log10f, 1.0, 0.0), ("log10f", f::log10f, 1000.0, 3.0), ("log10f", f::log10f, 0.0, -INF),
        ("log10f", f::log10f, -0.0, -INF), ("log10f", f::log10f, -1.0, NAN), ("log10f", f::log10f, INF, INF),
        ("log10f", f::log10f, NAN, NAN),
        ("log1pf", f::log1pf, 0.0, 0.0), ("log1pf", f::log1pf, -0.0, -0.0), ("log1pf", f::log1pf, -1.0, -INF),
        ("log1pf", f::log1pf, -2.0, NAN), ("log1pf", f::log1pf, INF, INF), ("log1pf", f::log1pf, TINY, TINY),
        ("log1pf", f::log1pf, NAN, NAN),
        ("sinhf", f::sinhf, 0.0, 0.0), ("sinhf", f::sinhf, -0.0, -0.0), ("sinhf", f::sinhf, INF, INF),
        ("sinhf", f::sinhf, -INF, -INF), ("sinhf", f::sinhf, 89.5, INF), ("sinhf", f::sinhf, -89.5, -INF),
        ("sinhf", f::sinhf, TINY, TINY), ("sinhf", f::sinhf, NAN, NAN),
        ("tanf", f::tanf, 0.0, 0.0), ("tanf", f::tanf, -0.0, -0.0), ("tanf", f::tanf, TINY, TINY),
        ("tanf", f::tanf, -SUB, -SUB), ("tanf", f::tanf, INF, NAN), ("tanf", f::tanf, NAN, NAN),
        ("tanhf", f::tanhf, 0.0, 0.0), ("tanhf", f::tanhf, -0.0, -0.0), ("tanhf", f::tanhf, INF, 1.0),
        ("tanhf", f::tanhf, -INF, -1.0), ("tanhf", f::tanhf, 20.0, 1.0), ("tanhf", f::tanhf, TINY, TINY),
        ("tanhf", f::tanhf, NAN, NAN),
    ];
    let mut bad = Vec::new();
    for &(name, func, x, want) in cases {
        let got = func(x);
        if !same(got, want) {
            bad.push(format!("{name}({x:e}) = {got:e}, want {want:e}"));
        }
    }
    #[rustfmt::skip]
    let hyp: &[(f32, f32, f32)] = &[
        (3.0, 4.0, 5.0), (0.0, -0.0, 0.0), (-0.0, -0.0, 0.0), (INF, NAN, INF), (NAN, -INF, INF),
        (NAN, 1.0, NAN), (f32::MAX, f32::MAX, INF), (TINY, TINY, TINY), (-5.0, 12.0, 13.0),
        (f32::MAX, 1.0, f32::MAX),
    ];
    for &(x, y, want) in hyp {
        let got = f::hypotf(x, y);
        if !same(got, want) {
            bad.push(format!("hypotf({x:e}, {y:e}) = {got:e}, want {want:e}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn exp2_special_values() {
    #[rustfmt::skip]
    let cases: &[(f64, f64)] = &[
        (0.0, 1.0), (-0.0, 1.0), (1.0, 2.0), (-1.0, 0.5), (52.0, 4503599627370496.0),
        (0.5, std::f64::consts::SQRT_2), (1023.0, f64::from_bits(0x7fe0_0000_0000_0000)),
        (1024.0, f64::INFINITY), (-1022.0, f64::MIN_POSITIVE), (-1074.0, f64::from_bits(1)),
        // 2^-1075 is half the smallest subnormal: ties to even, 0.
        (-1075.0, 0.0), (-1074.5, f64::from_bits(1)), (-2000.0, 0.0), (5000.0, f64::INFINITY),
        (f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, 0.0), (f64::from_bits(1), 1.0),
    ];
    let mut bad = Vec::new();
    for &(x, want) in cases {
        let got = exp2(x);
        if got.to_bits() != want.to_bits() {
            bad.push(format!("exp2({x:e}) = {got:e}, want {want:e}"));
        }
    }
    assert!(exp2(f64::NAN).is_nan());
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Every 4099th float bit pattern (both signs, all exponents, subnormals,
/// NaN payloads). Against the platform's float function, which the C
/// libraries document at up to 2 ulp (glibc: `acoshf`, `atanhf`, `log10f`,
/// `sinhf`, `tanhf` ...): within 2 ulp. Against the platform's double
/// function rounded once to float: the same float but for inputs next to a
/// halfway point (both doubles are within 1 ulp), and then 1 ulp away.
/// Specials (NaN, infinities, zeros) identical to both.
#[test]
fn unary_floats_match_platform_libm() {
    let mut bad = Vec::new();
    for &(name, ours, theirs, theirs_double) in UNARY {
        let (mut worst, mut worst_double, mut differ_double, mut total) = (0u32, 0u32, 0u32, 0u32);
        let mut bits = 0u32;
        loop {
            let x = f32::from_bits(bits);
            let a = ours(x);
            let b = unsafe { theirs(x) };
            let c = unsafe { theirs_double(x as f64) } as f32;
            for (other, worst) in [(b, &mut worst), (c, &mut worst_double)] {
                let special = |v: f32| v.is_nan() || v.is_infinite() || v == 0.0;
                if special(a) || special(other) {
                    if !same(a, other) && bad.len() < 50 {
                        bad.push(format!("{name}({x:e}) = {a:e}, platform {other:e}"));
                    }
                } else {
                    *worst = (*worst).max(ulps(a, other));
                }
            }
            if !same(a, c) {
                differ_double += 1;
            }
            total += 1;
            match bits.checked_add(4099) {
                Some(n) => bits = n,
                None => break,
            }
        }
        if worst > 2 {
            bad.push(format!(
                "{name}: {worst} ulp from the platform's float function"
            ));
        }
        if worst_double > 1 || differ_double > total / 100_000 {
            bad.push(format!(
                "{name}: {differ_double} of {total} differ from the platform's double function \
                 rounded (up to {worst_double} ulp)"
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn hypotf_matches_platform_libm() {
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut worst = 0;
    for _ in 0..200_000 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let (x, y) = (
            f32::from_bits(state as u32),
            f32::from_bits((state >> 32) as u32),
        );
        let (a, b) = (f::hypotf(x, y), unsafe { sys::hypotf(x, y) });
        if a.is_nan() || b.is_nan() || a.is_infinite() || b.is_infinite() {
            assert!(same(a, b), "hypotf({x:e}, {y:e}) = {a:e}, platform {b:e}");
        } else {
            worst = worst.max(ulps(a, b));
        }
    }
    assert!(worst <= 1, "hypotf: {worst} ulp from the platform");
}

/// glibc's own `exp2` on x86-64 Linux gives the same bits (one build, no FMA
/// variant); elsewhere within 1 ulp of the platform's.
#[test]
fn exp2_matches_platform_libm() {
    let exact = cfg!(all(
        target_arch = "x86_64",
        target_os = "linux",
        target_env = "gnu"
    ));
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut bad = Vec::new();
    for i in 0..400_000u64 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        // Half uniform in [-1100, 1100] (every range of the code), half raw
        // bit patterns.
        let x = if i % 2 == 0 {
            (state >> 11) as f64 / (1u64 << 53) as f64 * 2200.0 - 1100.0
        } else {
            f64::from_bits(state)
        };
        let (a, b) = (exp2(x), unsafe { sys::exp2(x) });
        let ok = if a.is_nan() || b.is_nan() {
            a.is_nan() && b.is_nan()
        } else if exact {
            a.to_bits() == b.to_bits()
        } else {
            a == b || (a.to_bits() as i64 - b.to_bits() as i64).abs() <= 1
        };
        if !ok && bad.len() < 20 {
            bad.push(format!(
                "exp2({x:e}) = {a:e} ({:x}), platform {b:e} ({:x})",
                a.to_bits(),
                b.to_bits()
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
