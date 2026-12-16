//! The calendar and the date field: one picker of the system in two styles.

pub mod calendar;
#[cfg(not(target_os = "macos"))]
pub mod field;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_foundation::{NSObject, NSString};
use perry_ui::js;

use super::{get_widget, register_widget, NativeView};
use crate::callbacks::HeldCallback;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "PerryDateTarget"]
    #[ivars = HeldCallback]
    struct DateTarget;

    impl DateTarget {
        #[unsafe(method(dateChanged:))]
        fn date_changed(&self, picker: &NativeView) {
            let date = js::string(&iso(&date_of(picker)));
            self.ivars().call("date onChange", Some(date));
        }
    }
);

/// Register `picker`, showing the first day of a month, and tell `on_change` each date that the
/// user picks.
///
/// # Safety
/// `picker` is an `NSDatePicker` or a `UIDatePicker`.
pub unsafe fn adopt(picker: Retained<NativeView>, year: i64, month: i64, on_change: f64) -> i64 {
    let year = if year > 0 { year } else { 2026 };
    let month = if (1..=12).contains(&month) { month } else { 1 };
    show(&picker, year, month, 1);

    let target = DateTarget::alloc().set_ivars(HeldCallback::new(on_change));
    let target: Retained<DateTarget> = unsafe { msg_send![super(target), init] };
    #[cfg(target_os = "macos")]
    unsafe {
        let _: () = msg_send![&*picker, setTarget: &*target];
        let _: () = msg_send![&*picker, setAction: sel!(dateChanged:)];
    }
    #[cfg(not(target_os = "macos"))]
    unsafe {
        // UIControlEventValueChanged = 1 << 12
        let _: () = msg_send![&*picker, addTarget: &*target, action: sel!(dateChanged:), forControlEvents: 1usize << 12];
    }
    super::keep_alive(&picker, &target);
    register_widget(picker)
}

pub fn set_date(handle: i64, year: i64, month: i64, day: i64) {
    if let Some(picker) = get_widget(handle) {
        show(&picker, year, month, day);
    }
}

/// `yyyy-MM-dd`, or `undefined` for a handle that names no picker.
pub fn get_selected_date(handle: i64) -> f64 {
    js::optional_string(
        get_widget(handle)
            .map(|picker| iso(&date_of(&picker)))
            .as_deref(),
    )
}

fn show(picker: &NativeView, year: i64, month: i64, day: i64) {
    let Some(date) = date(year, month, day) else {
        return;
    };
    #[cfg(target_os = "macos")]
    let _: () = unsafe { msg_send![picker, setDateValue: &*date] };
    #[cfg(not(target_os = "macos"))]
    let _: () = unsafe { msg_send![picker, setDate: &*date] };
}

fn date_of(picker: &NativeView) -> Retained<AnyObject> {
    #[cfg(target_os = "macos")]
    return unsafe { msg_send![picker, dateValue] };
    #[cfg(not(target_os = "macos"))]
    return unsafe { msg_send![picker, date] };
}

/// The calendar that the program counts years in, whichever one the user prefers.
fn gregorian() -> Retained<AnyObject> {
    let name = NSString::from_str("gregorian");
    unsafe { msg_send![class!(NSCalendar), calendarWithIdentifier: &*name] }
}

fn date(year: i64, month: i64, day: i64) -> Option<Retained<AnyObject>> {
    unsafe {
        let parts: Retained<AnyObject> = msg_send![class!(NSDateComponents), new];
        let _: () = msg_send![&*parts, setYear: year as isize];
        let _: () = msg_send![&*parts, setMonth: month as isize];
        let _: () = msg_send![&*parts, setDay: day as isize];
        msg_send![&*gregorian(), dateFromComponents: &*parts]
    }
}

fn iso(date: &AnyObject) -> String {
    unsafe {
        let formatter: Retained<AnyObject> = msg_send![class!(NSDateFormatter), new];
        let posix: Allocated<AnyObject> = msg_send![class!(NSLocale), alloc];
        let name = NSString::from_str("en_US_POSIX");
        let posix: Retained<AnyObject> = msg_send![posix, initWithLocaleIdentifier: &*name];
        let _: () = msg_send![&*formatter, setLocale: &*posix];
        let _: () = msg_send![&*formatter, setCalendar: &*gregorian()];
        let _: () = msg_send![&*formatter, setDateFormat: &*NSString::from_str("yyyy-MM-dd")];
        let text: Retained<NSString> = msg_send![&*formatter, stringFromDate: date];
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_prints_as_its_parts() {
        for (parts, text) in [((2026, 2, 28), "2026-02-28"), ((1999, 12, 1), "1999-12-01")] {
            let (year, month, day) = parts;
            assert_eq!(iso(&date(year, month, day).unwrap()), text);
        }
    }
}
