//! FFI exports: system APIs
//!
//! Extracted from `lib.rs` for file-size hygiene. No behavior changes.

use crate::*;

/// #917 — system share sheet (text): `UIActivityViewController`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_text(text_ptr: i64, _title_ptr: i64) {
    let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr as *const u8) }.to_string();
    crate::share::share(text, false);
}

/// #917 — system share sheet (URL): `UIActivityViewController`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_url(url_ptr: i64, _title_ptr: i64) {
    let url = unsafe { perry_ffi::copy_string_from_raw(url_ptr as *const u8) }.to_string();
    crate::share::share(url, true);
}

// ---- Haptics (perry/system hapticPlay) ----
//
// Maps the Perry HapticType vocabulary onto UIKit's three feedback
// generators. Enum raw values verified against the iOS 26.5 SDK headers:
// `UINotificationFeedbackType` Success=0 / Warning=1 / Error=2
// (UINotificationFeedbackGenerator.h) and `UIImpactFeedbackStyle`
// Light=0 / Medium=1 / Heavy=2 (UIImpactFeedbackGenerator.h).

#[derive(Copy, Clone)]
enum Haptic {
    /// UINotificationFeedbackGenerator notificationOccurred:
    Notification(i64),
    /// UIImpactFeedbackGenerator initWithStyle: + impactOccurred
    Impact(i64),
    /// UISelectionFeedbackGenerator selectionChanged
    Selection,
}

fn parse_haptic(name: &str) -> Haptic {
    match name {
        "success" => Haptic::Notification(0),
        "warning" => Haptic::Notification(1),
        "error" => Haptic::Notification(2),
        "light" => Haptic::Impact(0),
        "medium" => Haptic::Impact(1),
        "heavy" => Haptic::Impact(2),
        // No UIKit equivalent for the watch's direction/start/stop
        // haptics — approximate with light/medium impacts.
        "directionUp" | "directionDown" => Haptic::Impact(0),
        "start" | "stop" => Haptic::Impact(1),
        // click / selection / unknown — the neutral selection tick.
        _ => Haptic::Selection,
    }
}

unsafe fn haptic_fire(h: Haptic) {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    match h {
        Haptic::Notification(ty) => {
            if let Some(cls) = AnyClass::get(c"UINotificationFeedbackGenerator") {
                let generator: Retained<AnyObject> = objc2::msg_send![cls, new];
                let _: () = objc2::msg_send![&*generator, prepare];
                let _: () = objc2::msg_send![&*generator, notificationOccurred: ty];
            }
        }
        Haptic::Impact(style) => {
            if let Some(cls) = AnyClass::get(c"UIImpactFeedbackGenerator") {
                let alloc: *mut AnyObject = objc2::msg_send![cls, alloc];
                let generator: *mut AnyObject = objc2::msg_send![alloc, initWithStyle: style];
                // Adopt the +1 from `initWithStyle:` so the generator is
                // released after the trigger call.
                if let Some(generator) = Retained::from_raw(generator) {
                    let _: () = objc2::msg_send![&*generator, prepare];
                    let _: () = objc2::msg_send![&*generator, impactOccurred];
                }
            }
        }
        Haptic::Selection => {
            if let Some(cls) = AnyClass::get(c"UISelectionFeedbackGenerator") {
                let generator: Retained<AnyObject> = objc2::msg_send![cls, new];
                let _: () = objc2::msg_send![&*generator, prepare];
                let _: () = objc2::msg_send![&*generator, selectionChanged];
            }
        }
    }
}

/// Play a haptic feedback effect (perry/system hapticPlay).
///
/// UIFeedbackGenerator belongs to the main thread.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(type_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    let haptic = parse_haptic(&unsafe { str_from_header(type_ptr as *const u8) });
    perry_ui_apple::queue::on_main(move || unsafe { haptic_fire(haptic) });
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

perry_ui::export_geolocation!(crate::geolocation);
perry_ui::export_network!(crate::network);
