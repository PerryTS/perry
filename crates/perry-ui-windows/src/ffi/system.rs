//! Haptics and screenshots.

/// perry/system hapticPlay — documented no-op: desktop Windows has no
/// haptic engine (the API contract is "no-op on platforms without
/// one", so no stub warning).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(_type_ptr: i64) {}

// ---- In-app screen capture (issue #918) ----
