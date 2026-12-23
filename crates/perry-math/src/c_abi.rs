//! The C library's math names, defined by perry so a native glibc Linux
//! executable resolves them here and no longer loads `libm.so` (std's `f64`
//! methods, `num-bigint`, `rav1e`, `image`, SQLite and the rest call these
//! names). Built only with the `c-abi` feature, which perry-runtime turns on;
//! the compiler, which links this crate for constant folding, keeps glibc's.
//!
//! The double functions are V8's (Node's) and glibc's `pow` and `exp2`;
//! `errno` is not set (the Rust and JavaScript callers never read it). The
//! `float` names are the double functions rounded once ([`crate::float`]),
//! except `atan2f`, `expf`, `logf`, `log2f`, `powf`, `sinf` and `sincosf`,
//! which come from the `libm` crate. `cbrt`, `cbrtf`, `fmod`, `fmodf` and the
//! rounding and min/max names are not here: Rust's `compiler_builtins`
//! already defines them in every perry archive.

#[unsafe(no_mangle)]
pub extern "C" fn acos(x: f64) -> f64 {
    crate::acos(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn acosh(x: f64) -> f64 {
    crate::acosh(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn asin(x: f64) -> f64 {
    crate::asin(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn asinh(x: f64) -> f64 {
    crate::asinh(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn atan(x: f64) -> f64 {
    crate::atan(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn atanh(x: f64) -> f64 {
    crate::atanh(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn atan2(y: f64, x: f64) -> f64 {
    crate::atan2(y, x)
}
#[unsafe(no_mangle)]
pub extern "C" fn cos(x: f64) -> f64 {
    crate::cos(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn cosh(x: f64) -> f64 {
    crate::cosh(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn exp(x: f64) -> f64 {
    crate::exp(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn exp2(x: f64) -> f64 {
    crate::exp2::exp2(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn expm1(x: f64) -> f64 {
    crate::expm1(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn hypot(x: f64, y: f64) -> f64 {
    crate::hypot2(x, y)
}
#[unsafe(no_mangle)]
pub extern "C" fn log(x: f64) -> f64 {
    crate::log(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn log10(x: f64) -> f64 {
    crate::log10(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn log1p(x: f64) -> f64 {
    crate::log1p(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn log2(x: f64) -> f64 {
    crate::log2(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn pow(x: f64, y: f64) -> f64 {
    crate::pow::pow(x, y)
}
#[unsafe(no_mangle)]
pub extern "C" fn sin(x: f64) -> f64 {
    crate::sin(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn sinh(x: f64) -> f64 {
    crate::sinh(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn tan(x: f64) -> f64 {
    crate::tan(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn tanh(x: f64) -> f64 {
    crate::tanh(x)
}
/// GNU `sincos`: LLVM merges a `sin` and a `cos` of one value into it.
///
/// # Safety
/// `s` and `c` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sincos(x: f64, s: *mut f64, c: *mut f64) {
    // SAFETY: the caller passes two writable doubles.
    unsafe {
        *s = crate::sin(x);
        *c = crate::cos(x);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn acosf(x: f32) -> f32 {
    crate::float::acosf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn acoshf(x: f32) -> f32 {
    crate::float::acoshf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn asinf(x: f32) -> f32 {
    crate::float::asinf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn asinhf(x: f32) -> f32 {
    crate::float::asinhf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn atanf(x: f32) -> f32 {
    crate::float::atanf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn atanhf(x: f32) -> f32 {
    crate::float::atanhf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn cosf(x: f32) -> f32 {
    crate::float::cosf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn coshf(x: f32) -> f32 {
    crate::float::coshf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn exp2f(x: f32) -> f32 {
    crate::float::exp2f(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn expm1f(x: f32) -> f32 {
    crate::float::expm1f(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn hypotf(x: f32, y: f32) -> f32 {
    crate::float::hypotf(x, y)
}
#[unsafe(no_mangle)]
pub extern "C" fn log10f(x: f32) -> f32 {
    crate::float::log10f(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn log1pf(x: f32) -> f32 {
    crate::float::log1pf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn sinhf(x: f32) -> f32 {
    crate::float::sinhf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn tanf(x: f32) -> f32 {
    crate::float::tanf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn tanhf(x: f32) -> f32 {
    crate::float::tanhf(x)
}

#[unsafe(no_mangle)]
pub extern "C" fn atan2f(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}
#[unsafe(no_mangle)]
pub extern "C" fn expf(x: f32) -> f32 {
    libm::expf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn logf(x: f32) -> f32 {
    libm::logf(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn log2f(x: f32) -> f32 {
    libm::log2f(x)
}
#[unsafe(no_mangle)]
pub extern "C" fn powf(x: f32, y: f32) -> f32 {
    libm::powf(x, y)
}
#[unsafe(no_mangle)]
pub extern "C" fn sinf(x: f32) -> f32 {
    libm::sinf(x)
}
/// GNU `sincosf`.
///
/// # Safety
/// `s` and `c` must be valid for writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sincosf(x: f32, s: *mut f32, c: *mut f32) {
    let (sv, cv) = libm::sincosf(x);
    // SAFETY: the caller passes two writable floats.
    unsafe {
        *s = sv;
        *c = cv;
    }
}
