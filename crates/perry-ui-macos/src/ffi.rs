//! Canonical `extern "C"` declarations shared across this crate.
//!
//! Each is declared once, with the signature of its definition.

use std::ffi::c_void;

// ---------------------------------------------------------------------------
// perry-runtime symbols
// ---------------------------------------------------------------------------

unsafe extern "C" {
    /// Canonical: perry-runtime returns the array header pointer. Opaque here.
    pub fn js_array_push_f64(arr: *mut c_void, value: f64) -> *mut c_void;

    /// Canonical: perry-runtime `js_get_string_pointer_unified(value: f64) -> i64`.
    pub fn js_get_string_pointer_unified(value: f64) -> i64;
}

// ---------------------------------------------------------------------------
// Objective-C runtime symbols (system ABI)
// ---------------------------------------------------------------------------

unsafe extern "C" {
    /// objc `sel_registerName(const char *) -> SEL`. SEL is an opaque pointer.
    pub fn sel_registerName(name: *const i8) -> *const c_void;

    /// objc `class_addMethod(Class, SEL, IMP, const char *types) -> BOOL`.
    /// `imp` and `sel` are opaque pointers; pass function pointers via `as *const c_void`.
    pub fn class_addMethod(
        cls: *mut c_void,
        sel: *const c_void,
        imp: *const c_void,
        types: *const i8,
    ) -> bool;
}
