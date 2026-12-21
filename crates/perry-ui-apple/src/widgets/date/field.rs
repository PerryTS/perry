//! A date that opens a calendar when the user taps it.

pub use super::{get_selected_date, set_date};

use objc2::rc::{Allocated, Retained};
use objc2::{class, msg_send};

use super::NativeView;

pub fn create(year: i64, month: i64, on_change: f64) -> i64 {
    unsafe {
        let picker: Allocated<NativeView> = msg_send![class!(UIDatePicker), alloc];
        let picker: Retained<NativeView> = msg_send![picker, init];
        // UIDatePickerModeDate = 1, UIDatePickerStyleCompact = 2
        let _: () = msg_send![&*picker, setDatePickerMode: 1isize];
        let _: () = msg_send![&*picker, setPreferredDatePickerStyle: 2isize];
        super::adopt(picker, year, month, on_change)
    }
}
