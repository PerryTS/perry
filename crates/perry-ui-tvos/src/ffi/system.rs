//! `perry/system`.

/// perry_get_device_idiom() → "tv" — this crate only ever runs on tvOS,
/// so the form factor is static. Returns a raw `*mut StringHeader` (i64);
/// the `ReturnKind::Str` dispatch row NaN-boxes it with STRING_TAG. (The
/// previous body was an iOS copy-paste that probed UIDevice.model for
/// iPad/iPhone and reported an Apple TV as the numeric phone code.)
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_device_idiom() -> i64 {
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(b"tv".as_ptr(), 2) }
}

/// #917 — system share sheet stub on tvOS. Apple's tvOS doesn't
/// expose UIActivityViewController; the typical tvOS share flow uses
/// AirDrop only and isn't programmatically invokable. Stub + first-
/// call warning.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_text(_text_ptr: i64, _title_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_share_text",
        "tvOS does not expose a programmatic share sheet (#917)",
        Some("#917"),
    );
}

/// #917 — system share sheet stub on tvOS.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_url(_url_ptr: i64, _title_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_share_url",
        "tvOS does not expose a programmatic share sheet (#917)",
        Some("#917"),
    );
}

// #675 — App Group / cross-process shared storage. MVP stubs on
// tvOS; tvOS user apps don't typically share data cross-process,
// and the matching real impl (UserDefaults(suiteName:)) isn't
// commonly used here. Stub + first-call warning so callers know.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_set(_key_ptr: i64, _value_ptr: i64) {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_app_group_set",
        "tvOS App Group not implemented (#675 follow-up)",
        Some("#675"),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_get(_key_ptr: i64) -> i64 {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_app_group_get",
        "tvOS App Group not implemented (#675 follow-up)",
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
        "tvOS App Group not implemented (#675 follow-up)",
        Some("#675"),
    );
}

/// Bug-report-flow utility: stable OS-version string. tvOS stub —
/// native impl can mirror iOS's `[[UIDevice currentDevice] systemVersion]`
/// (UIDevice is available on tvOS).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_os_version() -> i64 {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_get_os_version",
        "tvOS getOSVersion not yet implemented",
        None,
    );
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(std::ptr::null(), 0) }
}

/// perry/system hapticPlay — documented no-op: Apple TV has no haptic
/// engine reachable from the app process (the API contract is "no-op
/// on platforms without one", so no stub warning).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(_type_ptr: i64) {}
