//! Geolocation and the image picker (issue #552): the error and permission
//! callbacks get `"unsupported-platform"`, and the picker returns an empty array.

use crate::ffi::js_string_from_bytes;

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_nanbox_string(ptr: i64) -> f64;
    fn js_array_alloc(capacity: u32) -> *mut core::ffi::c_void;
    fn js_nanbox_pointer(ptr: i64) -> f64;
}

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

unsafe fn unsupported_string() -> f64 {
    let bytes = b"unsupported-platform";
    let s = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    js_nanbox_string(s as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_geolocation_get_current(_on_success: f64, on_error: f64) {
    unsafe {
        if on_error.to_bits() == TAG_UNDEFINED {
            return;
        }
        let nb = unsupported_string();
        let cb = js_nanbox_get_pointer(on_error) as *const u8;
        js_closure_call1(cb, perry_ffi::JsThis::UNDEFINED, nb);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_geolocation_watch(_callback: f64) -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_geolocation_stop_watch(_id: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_geolocation_request_permission(callback: f64) {
    unsafe {
        let nb = unsupported_string();
        let cb = js_nanbox_get_pointer(callback) as *const u8;
        js_closure_call1(cb, perry_ffi::JsThis::UNDEFINED, nb);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_image_picker_pick(
    _max_count: f64,
    _allow_multiple: f64,
    callback: f64,
) {
    unsafe {
        let arr = js_array_alloc(0);
        let nb = js_nanbox_pointer(arr as i64);
        let cb = js_nanbox_get_pointer(callback) as *const u8;
        js_closure_call1(cb, perry_ffi::JsThis::UNDEFINED, nb);
    }
}
