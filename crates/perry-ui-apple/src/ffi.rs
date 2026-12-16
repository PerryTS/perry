//! Runtime and Objective-C symbols used by more than one module.

use std::ffi::c_void;

unsafe extern "C" {
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    pub(crate) fn js_get_string_pointer_unified(value: f64) -> i64;
    #[cfg(not(target_os = "watchos"))]
    /// The runtime returns a `*mut StringHeader`; the UI ABI carries it as `i64`.
    pub(crate) fn js_string_from_bytes(data: *const u8, len: u32) -> *mut c_void;

    pub(crate) fn objc_allocateClassPair(
        superclass: *const c_void,
        name: *const i8,
        extra_bytes: usize,
    ) -> *mut c_void;
    pub(crate) fn objc_registerClassPair(cls: *mut c_void);
    pub(crate) fn objc_getClass(name: *const i8) -> *const c_void;
    pub(crate) fn sel_registerName(name: *const i8) -> *const c_void;
    pub(crate) fn class_addMethod(
        cls: *mut c_void,
        sel: *const c_void,
        imp: *const c_void,
        types: *const i8,
    ) -> bool;
}
