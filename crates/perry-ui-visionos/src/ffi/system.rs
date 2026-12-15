//! `perry/system`.

/// #917 — system share sheet stub on visionOS. UIActivityViewController
/// is available but its presentation model on visionOS is different
/// (window-anchored rather than view-anchored). Stub + first-call
/// warning; the visionOS native impl is tracked under #917 follow-up.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_text(_text_ptr: i64, _title_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_share_text",
        "visionOS share sheet not yet implemented (#917 follow-up)",
        Some("#917"),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_url(_url_ptr: i64, _title_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_share_url",
        "visionOS share sheet not yet implemented (#917 follow-up)",
        Some("#917"),
    );
}

// #675 — App Group stubs on visionOS. Same UserDefaults(suiteName:)
// path as iOS will work; tracked as #675 follow-up.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_set(_key_ptr: i64, _value_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_app_group_set",
        "visionOS App Group not implemented (#675 follow-up)",
        Some("#675"),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_get(_key_ptr: i64) -> i64 {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_app_group_get",
        "visionOS App Group not implemented (#675 follow-up)",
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
        "visionOS App Group not implemented (#675 follow-up)",
        Some("#675"),
    );
}

/// Bug-report-flow utility: stable OS-version string. visionOS stub.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_os_version() -> i64 {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_get_os_version",
        "visionOS getOSVersion not yet implemented",
        None,
    );
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(std::ptr::null(), 0) }
}

/// perry/system hapticPlay — documented no-op: Vision Pro exposes no
/// app-facing haptic engine (UIFeedbackGenerator is unavailable on
/// visionOS; the API contract is "no-op on platforms without one", so
/// no stub warning).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(_type_ptr: i64) {}

/// perry_get_device_idiom() → "vision" — this crate only ever runs on
/// visionOS, so the form factor is static (mirrors Apple's
/// `UIUserInterfaceIdiom.vision`). Returns a raw `*mut StringHeader`
/// (i64); the `ReturnKind::Str` dispatch row NaN-boxes it with
/// STRING_TAG. (The previous body was an iOS copy-paste that probed
/// UIDevice.model for iPad/iPhone and reported a Vision Pro as the
/// numeric phone code.)
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_device_idiom() -> i64 {
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(b"vision".as_ptr(), 6) }
}
