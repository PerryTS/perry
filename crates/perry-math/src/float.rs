//! Single-precision functions: the double function of this crate on the exact
//! widening of the argument, rounded once to `f32`.
//!
//! The double result is within 1 ulp of the exact value (fdlibm, glibc's
//! `exp2`), and a double ulp is 2^-29 of a float ulp, so the one rounding to
//! float gives the correctly rounded result unless the exact value lies
//! within about 2^-29 float ulp of a halfway point between two floats; there
//! the result is the other neighbour, at most 0.5 + 2^-29 ulp away. Ranges
//! (overflow to infinity, subnormal results, signed zeros, NaN) follow from
//! the double function and the one rounding.

/// `acosf`.
pub fn acosf(x: f32) -> f32 {
    crate::acos(x as f64) as f32
}
/// `acoshf`.
pub fn acoshf(x: f32) -> f32 {
    crate::acosh(x as f64) as f32
}
/// `asinf`.
pub fn asinf(x: f32) -> f32 {
    crate::asin(x as f64) as f32
}
/// `asinhf`.
pub fn asinhf(x: f32) -> f32 {
    crate::asinh(x as f64) as f32
}
/// `atanf`.
pub fn atanf(x: f32) -> f32 {
    crate::atan(x as f64) as f32
}
/// `atanhf`.
pub fn atanhf(x: f32) -> f32 {
    crate::atanh(x as f64) as f32
}
/// `cosf`.
pub fn cosf(x: f32) -> f32 {
    crate::cos(x as f64) as f32
}
/// `coshf`.
pub fn coshf(x: f32) -> f32 {
    crate::cosh(x as f64) as f32
}
/// `exp2f`.
pub fn exp2f(x: f32) -> f32 {
    crate::exp2::exp2(x as f64) as f32
}
/// `expm1f`.
pub fn expm1f(x: f32) -> f32 {
    crate::expm1(x as f64) as f32
}
/// `hypotf`.
pub fn hypotf(x: f32, y: f32) -> f32 {
    crate::hypot2(x as f64, y as f64) as f32
}
/// `log10f`.
pub fn log10f(x: f32) -> f32 {
    crate::log10(x as f64) as f32
}
/// `log1pf`.
pub fn log1pf(x: f32) -> f32 {
    crate::log1p(x as f64) as f32
}
/// `sinhf`.
pub fn sinhf(x: f32) -> f32 {
    crate::sinh(x as f64) as f32
}
/// `tanf`.
pub fn tanf(x: f32) -> f32 {
    crate::tan(x as f64) as f32
}
/// `tanhf`.
pub fn tanhf(x: f32) -> f32 {
    crate::tanh(x as f64) as f32
}
