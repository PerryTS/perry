//! Haptics and the location.

use crate::location;

/// perry/system hapticPlay — documented no-op: Linux desktops have no
/// general haptic engine (the API contract is "no-op on platforms
/// without one", so no stub warning).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(_type_ptr: i64) {}

/// Request location via IP geolocation (async, calls back on main thread).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_request_location(callback: f64) {
    location::request_location(callback);
}
