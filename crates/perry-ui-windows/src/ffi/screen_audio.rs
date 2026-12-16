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

/// perry_get_device_idiom() → "desktop" (raw `*mut StringHeader`,
/// NaN-boxed by the `ReturnKind::Str` dispatch row). Was the bare
/// numeric phone code 0.0.
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_device_idiom() -> i64 {
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(b"desktop".as_ptr(), 7) }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_device_model() -> i64 {
    audio::get_device_model()
}
/// Bug-report-flow utility: stable OS-version string. Windows stub —
/// native impl will use `GetVersionEx` / `RtlGetVersion`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_os_version() -> i64 {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_get_os_version",
        "Windows getOSVersion (RtlGetVersion) not yet implemented",
        None,
    );
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(std::ptr::null(), 0) }
}
