//! A month of days.

pub use super::{get_selected_date, set_date};

use objc2::rc::{Allocated, Retained};
use objc2::{class, msg_send};

use super::NativeView;

#[cfg(target_os = "macos")]
pub fn create(year: i64, month: i64, on_change: f64) -> i64 {
    use objc2_app_kit::{NSDatePickerElementFlags, NSDatePickerStyle};
    unsafe {
        let picker: Allocated<NativeView> = msg_send![class!(NSDatePicker), alloc];
        let frame = crate::widgets::frame(220.0, 154.0);
        let picker: Retained<NativeView> = msg_send![picker, initWithFrame: frame];
        let _: () = msg_send![&*picker, setDatePickerStyle: NSDatePickerStyle::ClockAndCalendar];
        let _: () =
            msg_send![&*picker, setDatePickerElements: NSDatePickerElementFlags::YearMonthDay];
        let _: () = msg_send![&*picker, setBordered: false];
        super::adopt(picker, year, month, on_change)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn create(year: i64, month: i64, on_change: f64) -> i64 {
    unsafe {
        let picker: Allocated<NativeView> = msg_send![class!(UIDatePicker), alloc];
        let picker: Retained<NativeView> = msg_send![picker, init];
        // UIDatePickerModeDate = 1, UIDatePickerStyleInline = 3
        let _: () = msg_send![&*picker, setDatePickerMode: 1isize];
        let _: () = msg_send![&*picker, setPreferredDatePickerStyle: 3isize];
        super::adopt(picker, year, month, on_change)
    }
}
