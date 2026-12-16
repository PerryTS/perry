//! The calendar (`SysMonthCal32`) and the date field (`SysDateTimePick32`). Both read and write
//! their date with the same messages.

use crate::wide::to_wide;
use perry_ui::callback::Callback;
use perry_ui::js;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_DATE_CLASSES, INITCOMMONCONTROLSEX};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{alloc_control_id, register_widget, WidgetKind};

/// A month of days.
pub mod calendar {
    pub use super::{get_selected_date, set_date};

    pub fn create(year: i64, month: i64, on_change: f64) -> i64 {
        let kind = super::WidgetKind::Calendar;
        super::create("SysMonthCal32", (240, 180), kind, (year, month), on_change)
    }
}

/// A date that opens a calendar.
pub mod field {
    pub use super::{get_selected_date, set_date};

    pub fn create(year: i64, month: i64, on_change: f64) -> i64 {
        let kind = super::WidgetKind::DatePicker;
        super::create(
            "SysDateTimePick32",
            (160, 28),
            kind,
            (year, month),
            on_change,
        )
    }
}

// MCM_GETCURSEL and DTM_GETSYSTEMTIME, MCM_SETCURSEL and DTM_SETSYSTEMTIME.
const GET_DATE: u32 = 0x1001;
const SET_DATE: u32 = 0x1002;
/// The control sends the Unicode variant.
pub const DTN_DATETIMECHANGE: i32 = -759;

thread_local! {
    static CALLBACKS: RefCell<HashMap<i64, Callback>> = RefCell::new(HashMap::new());
}

/// `SYSTEMTIME`
#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millis: u16,
}

fn show(hwnd: HWND, year: i64, month: i64, day: i64) {
    let date = SystemTime {
        year: year.clamp(1, 9999) as u16,
        month: month.clamp(1, 12) as u16,
        day: day.clamp(1, 31) as u16,
        ..Default::default()
    };
    let date = LPARAM(&raw const date as isize);
    unsafe { SendMessageW(hwnd, SET_DATE, Some(WPARAM(0)), Some(date)) };
}

fn iso(hwnd: HWND) -> String {
    let mut date = SystemTime::default();
    let out = LPARAM(&raw mut date as isize);
    unsafe { SendMessageW(hwnd, GET_DATE, Some(WPARAM(0)), Some(out)) };
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

fn create(
    class: &str,
    (width, height): (i32, i32),
    kind: WidgetKind,
    (year, month): (i64, i64),
    on_change: f64,
) -> i64 {
    let control_id = alloc_control_id();
    let class = to_wide(class);
    let hwnd = unsafe {
        let classes = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_DATE_CLASSES,
        };
        let _ = InitCommonControlsEx(&classes);
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            0,
            0,
            width,
            height,
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(GetModuleHandleW(None).unwrap())),
            None,
        )
    };
    let Ok(hwnd) = hwnd else {
        return register_widget(HWND(std::ptr::null_mut()), kind, control_id);
    };
    let handle = register_widget(hwnd, kind, control_id);
    let year = if year > 0 { year } else { 2026 };
    let month = if (1..=12).contains(&month) { month } else { 1 };
    show(hwnd, year, month, 1);
    let on_change = Callback::new(on_change);
    CALLBACKS.with_borrow_mut(|callbacks| callbacks.insert(handle, on_change));
    handle
}

pub fn set_date(handle: i64, year: i64, month: i64, day: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        show(hwnd, year, month, day);
    }
}

/// `yyyy-MM-dd`, or `undefined` for a handle that names no control.
pub fn get_selected_date(handle: i64) -> f64 {
    js::optional_string(super::get_hwnd(handle).map(iso).as_deref())
}

/// The window that gets `WM_NOTIFY` calls it for `MCN_SELCHANGE` and `DTN_DATETIMECHANGE`.
pub fn handle_selection_change(handle: i64) {
    let on_change = CALLBACKS.with_borrow(|callbacks| callbacks.get(&handle).cloned());
    if let (Some(on_change), Some(hwnd)) = (on_change, super::get_hwnd(handle)) {
        let date = iso(hwnd);
        on_change.call(|| js::string(&date));
    }
}
