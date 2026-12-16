// FFI: device/screen stubs + audio capture (WASAPI) + OS version + device model.
use crate::audio;

// =============================================================================
// Device / screen stubs (iOS-only on macOS, stubs everywhere else)
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_screen_width() -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_screen_height() -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_scale_factor() -> f64 {
    0.0
}

/// Layout-change callback registration — stub on every platform
/// (matches macOS shape). Real on-resize plumbing would wire WM_SIZE
/// → callback dispatch; for now apps poll dimensions via
/// `perry_get_screen_width` / `perry_get_screen_height`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_on_layout_change(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_orientation() -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_device_model() -> i64 {
    audio::get_device_model()
}
