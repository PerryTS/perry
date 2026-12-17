//! perry/system hapticPlay — WKInterfaceDevice playHaptic:.
//!
//! watchOS is the platform where `hapticPlay` matters most (Taptic
//! Engine on the wrist), so every semantic HapticType maps to a real
//! WatchKit haptic. The raw values below are verified against the
//! watchOS 26.5 SDK's `WatchKit/WKInterfaceDevice.h`:
//!
//! ```c
//! typedef NS_ENUM(NSInteger, WKHapticType) {
//!     WKHapticTypeNotification,   // 0
//!     WKHapticTypeDirectionUp,    // 1
//!     WKHapticTypeDirectionDown,  // 2
//!     WKHapticTypeSuccess,        // 3
//!     WKHapticTypeFailure,        // 4  (double buzz)
//!     WKHapticTypeRetry,          // 5
//!     WKHapticTypeStart,          // 6
//!     WKHapticTypeStop,           // 7
//!     WKHapticTypeClick,          // 8
//!     ...
//! };
//! ```

use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};

/// Map a Perry `HapticType` name to the WKHapticType raw value.
fn wk_haptic_type(name: &str) -> i64 {
    match name {
        "success" => 3,       // WKHapticTypeSuccess
        "error" => 4,         // WKHapticTypeFailure — double buzz
        "warning" => 5,       // WKHapticTypeRetry
        "directionUp" => 1,   // WKHapticTypeDirectionUp
        "directionDown" => 2, // WKHapticTypeDirectionDown
        "start" => 6,         // WKHapticTypeStart
        "stop" => 7,          // WKHapticTypeStop
        // light / medium / heavy / click / selection — WatchKit has no
        // intensity-graded impact haptics; Click is the closest neutral
        // tap. Unknown names also land here.
        _ => 8, // WKHapticTypeClick
    }
}

unsafe fn play(kind: i64) {
    if let Some(device_cls) = AnyClass::get(c"WKInterfaceDevice") {
        let device: *mut AnyObject = msg_send![device_cls, currentDevice];
        if !device.is_null() {
            let _: () = msg_send![device, playHaptic: kind];
        }
    }
}

/// Play a haptic effect via the Taptic Engine.
///
/// `WKInterfaceDevice` belongs to the main thread.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(type_ptr: i64) {
    let kind = wk_haptic_type(&unsafe { crate::str_from_header(type_ptr as *const u8) });
    perry_ui_apple::queue::on_main(move || unsafe { play(kind) });
}
