//! Haptics, notifications, the location, the image picker and deep links.

use crate::{deeplinks, image_picker, location, system};

/// Play a haptic feedback effect (perry/system hapticPlay) —
/// VibrationEffect.createPredefined on API 29+, vibrate(long) before.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(type_ptr: i64) {
    system::haptic_play(type_ptr as *const u8);
}

/// Real impl (#95): kick off FCM token fetch + register the JS closure that
/// fires when FCM hands us a registration token. Requires a real
/// `google-services.json` to actually work — the placeholder bundled with
/// the template lets the build succeed but the SDK rejects it at runtime.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_register_remote(callback: f64) {
    system::notification_register_remote(callback);
}

/// Real impl (#95): register the JS closure that fires for foreground FCM
/// payloads. `PerryFirebaseMessagingService.onMessageReceived` forwards
/// the JSON-serialized RemoteMessage to native via JNI.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_receive(callback: f64) {
    system::notification_on_receive(callback);
}

/// Real impl (#98): register the JS closure that fires for background FCM
/// payloads. Routes through the same `PerryFirebaseMessagingService`
/// pipeline as foreground delivery — Android doesn't split the two at the
/// service layer — so the callback fires for every payload that reaches
/// `nativeNotificationBackgroundReceive`. See system.rs for the v1
/// trade-offs around Promise gating and cold-start.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_background_receive(callback: f64) {
    system::notification_on_background_receive(callback);
}

/// Schedule a fire-after-N-seconds notification via AlarmManager (#96).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_interval(
    id_ptr: i64,
    title_ptr: i64,
    body_ptr: i64,
    seconds: f64,
    repeats: f64,
) {
    system::notification_schedule_interval(
        id_ptr as *const u8,
        title_ptr as *const u8,
        body_ptr as *const u8,
        seconds,
        repeats,
    );
}

/// Schedule a fire-at-wallclock-ms notification via AlarmManager (#96).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_calendar(
    id_ptr: i64,
    title_ptr: i64,
    body_ptr: i64,
    timestamp_ms: f64,
) {
    system::notification_schedule_calendar(
        id_ptr as *const u8,
        title_ptr as *const u8,
        body_ptr as *const u8,
        timestamp_ms,
    );
}

/// Logged no-op — Geofencing API requires `FUSED_LOCATION_PROVIDER` + a
/// runtime `ACCESS_FINE_LOCATION` grant. Deferred to #96 follow-up.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_schedule_location(
    id_ptr: i64,
    title_ptr: i64,
    body_ptr: i64,
    lat: f64,
    lon: f64,
    radius: f64,
) {
    system::notification_schedule_location(
        id_ptr as *const u8,
        title_ptr as *const u8,
        body_ptr as *const u8,
        lat,
        lon,
        radius,
    );
}

/// Cancel a scheduled or already-displayed notification by id (#96).
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_cancel(id_ptr: i64) {
    system::notification_cancel(id_ptr as *const u8);
}

/// Real impl (#97): register the tap callback so `PerryNotificationReceiver`
/// can dispatch back to it when the user taps a delivered notification.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_tap(callback: f64) {
    system::notification_on_tap(callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_request_location(callback: f64) {
    location::request_location(callback);
}

// ---- Geolocation + image picker (issue #552) ----
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_image_picker_pick(
    max_count: f64,
    allow_multiple: f64,
    callback: f64,
) {
    image_picker::pick(max_count, allow_multiple, callback);
}

// ---- Network reachability (issue #582) ----
// ---- Deep links (issue #583) ----
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_on_open_url(callback: f64) {
    deeplinks::set_handler(callback);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_get_launch_url() -> i64 {
    let s = deeplinks::launch_url();
    let bytes = s.as_bytes();
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i64) -> *const u8;
    }
    unsafe { js_string_from_bytes(bytes.as_ptr(), bytes.len() as i64) as i64 }
}

// ---- perry/background (issue #538) — WorkManager ----
