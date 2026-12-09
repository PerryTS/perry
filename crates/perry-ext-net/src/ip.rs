//! The address classifier sockets use (`net.isIP` itself is the runtime's,
//! `perry_runtime::net_validate`) + the Happy-Eyeballs auto-select-family
//! default accessors. Pure string/global-flag helpers with no socket state. Split out of `lib.rs` (#1852) to keep that file
//! under the 2000-line gate.

use perry_ffi::JsValue;

unsafe extern "C" {
    fn js_net_classify_ip(text: *const u8, len: usize) -> i32;
    fn js_net_validate_default_auto_select_family(value: f64) -> i32;
    fn js_net_validate_default_auto_select_family_attempt_timeout(value: f64) -> i32;
}

/// The address class of `s` (0, 4 or 6): the runtime's, which `net.isIP`
/// reports (perry-runtime net_validate.rs `classify_ip`).
pub(crate) fn classify_ip(s: &str) -> i32 {
    unsafe { js_net_classify_ip(s.as_ptr(), s.len()) }
}

// Happy-Eyeballs (auto-select-family) defaults. Process-wide globals
// that `getDefault*` reads and `setDefault*` writes.
static AUTO_SELECT_FAMILY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
// Node's current default is 500ms (raised from 250 in v20.x); pin to
// 500 so byte-for-byte parity holds against `node --experimental-strip-types`.
static AUTO_SELECT_FAMILY_ATTEMPT_TIMEOUT_MS: std::sync::atomic::AtomicI32 =
    std::sync::atomic::AtomicI32::new(500);

pub(crate) fn auto_select_family_default() -> bool {
    AUTO_SELECT_FAMILY.load(std::sync::atomic::Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_get_default_auto_select_family() -> f64 {
    f64::from_bits(JsValue::from_bool(auto_select_family_default()).0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_set_default_auto_select_family(val_f64: f64) -> f64 {
    let val = unsafe { js_net_validate_default_auto_select_family(val_f64) } != 0;
    AUTO_SELECT_FAMILY.store(val, std::sync::atomic::Ordering::Relaxed);
    f64::from_bits(JsValue::UNDEFINED.0)
}

pub(crate) fn auto_select_family_attempt_timeout_default() -> u32 {
    AUTO_SELECT_FAMILY_ATTEMPT_TIMEOUT_MS
        .load(std::sync::atomic::Ordering::Relaxed)
        .max(10) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_get_default_auto_select_family_attempt_timeout() -> f64 {
    let v = AUTO_SELECT_FAMILY_ATTEMPT_TIMEOUT_MS.load(std::sync::atomic::Ordering::Relaxed);
    f64::from_bits(JsValue::from_number(v as f64).0)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_set_default_auto_select_family_attempt_timeout(ms_f64: f64) -> f64 {
    let ms = unsafe { js_net_validate_default_auto_select_family_attempt_timeout(ms_f64) };
    AUTO_SELECT_FAMILY_ATTEMPT_TIMEOUT_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
    f64::from_bits(JsValue::UNDEFINED.0)
}
