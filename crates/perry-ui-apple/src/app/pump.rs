//! Runs JavaScript while UIKit owns the run loop.

use crate::callbacks::action::every;
use perry_ui::pump::{frames, turn, INTERVAL};

pub(super) fn start() {
    every(INTERVAL.as_secs_f64(), || {
        // The timer also runs while a scroll view slows down. A change of the widgets must not
        // overlap the layout of UIKit for it.
        if crate::uikit::scrollview::defer_runtime_pump_for_touch_scroll() {
            return;
        }
        turn(frames);
        #[cfg(target_os = "ios")]
        super::root_health::check();
    });
    // The Swift host of visionOS takes the screenshot of its own container and exits.
    #[cfg(not(target_os = "visionos"))]
    if let Some(delay) = perry_ui::test_mode::exit_delay() {
        every(delay.as_secs_f64(), || {
            perry_ui::test_mode::save_screenshot(
                crate::uikit::screenshot::perry_ui_screenshot_capture,
            );
            perry_ui::test_mode::exit();
        });
    }
}
