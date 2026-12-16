//! Sharing, app groups, the locale and the location.

use crate::location;

// =============================================================================
// System API
// =============================================================================

/// #917 — system share sheet stub on GTK4 / Linux. A real
/// implementation would launch the XDG desktop portal's
/// "Open URI" / "Send" flow via `org.freedesktop.portal.Email` /
/// `Sharing`; landed as a #917 follow-up. MVP stub + first-call
/// warning.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_text(_text_ptr: i64, _title_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_share_text",
        "GTK4/Linux XDG share portal not yet wired (#917 follow-up)",
        Some("#917"),
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_url(_url_ptr: i64, _title_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_share_url",
        "GTK4/Linux XDG share portal not yet wired (#917 follow-up)",
        Some("#917"),
    );
}

// #675 — App Group stubs on GTK4 / Linux. Native impl will use a
// per-user XDG path (`$XDG_DATA_HOME/<bundle_id>/shared/`) for the
// blob shape and a small JSON-backed kv store; tracked as #675
// follow-up.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_set(_key_ptr: i64, _value_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_app_group_set",
        "GTK4/Linux XDG-backed App Group not implemented (#675 follow-up)",
        Some("#675"),
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_get(_key_ptr: i64) -> i64 {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_app_group_get",
        "GTK4/Linux XDG-backed App Group not implemented (#675 follow-up)",
        Some("#675"),
    );
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(std::ptr::null(), 0) }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_delete(_key_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_app_group_delete",
        "GTK4/Linux XDG-backed App Group not implemented (#675 follow-up)",
        Some("#675"),
    );
}

/// perry/system hapticPlay — documented no-op: Linux desktops have no
/// general haptic engine (the API contract is "no-op on platforms
/// without one", so no stub warning).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(_type_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_locale() -> i64 {
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i64) -> *const u8;
    }
    let lang = std::env::var("LANG")
        .or_else(|_| std::env::var("LC_ALL"))
        .or_else(|_| std::env::var("LANGUAGE"))
        .unwrap_or_else(|_| "en".to_string());
    // Extract language code: "de_DE.UTF-8" -> "de"
    let code = if lang.len() >= 2 { &lang[..2] } else { "en" };
    unsafe { js_string_from_bytes(code.as_ptr(), code.len() as i64) as i64 }
}

// =============================================================================
// Weather App Extensions
// =============================================================================

/// Request location via IP geolocation (async, calls back on main thread).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_request_location(callback: f64) {
    location::request_location(callback);
}
