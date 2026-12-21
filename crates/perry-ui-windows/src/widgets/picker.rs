//! Picker widget — Win32 COMBOBOX control (CBS_DROPDOWNLIST)

use crate::wide::to_wide;
use perry_ui::geisterhand::{self, Event, Widget};

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{action, alloc_control_id, register_widget, WidgetKind};

use perry_ffi::copy_string_from_raw as str_from_header;

// Combobox messages
const CB_ADDSTRING: u32 = 0x0143;
const CB_SETCURSEL: u32 = 0x014E;
const CB_GETCURSEL: u32 = 0x0147;

/// Create a Picker (combo box). Returns widget handle.
/// label_ptr is currently unused (Win32 combobox has no built-in label).
/// on_change is a NaN-boxed closure called with the selected index on CBN_SELCHANGE.
/// style is reserved for future use (e.g., CBS_DROPDOWN vs CBS_DROPDOWNLIST).
pub fn create(label_ptr: *const u8, on_change: f64, _style: i64) -> i64 {
    let _label = unsafe { str_from_header(label_ptr) };
    let control_id = alloc_control_id();

    let class_name = to_wide("COMBOBOX");
    let window_text = to_wide("");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(window_text.as_ptr()),
            WINDOW_STYLE(
                CBS_DROPDOWNLIST as u32 | WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0 | WS_VSCROLL.0,
            ),
            0,
            0,
            200,
            200, // height includes dropdown area
            // WS_CHILD requires a parent HWND — the main app window
            // doesn't exist yet when widgets are constructed during
            // the body-builder closure, so use the parking window
            // (same approach as button/textfield/toggle/slider/etc).
            // layout::relayout() moves the widget to its real parent
            // once the App() container hierarchy is resolved.
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        )
        .unwrap();

        // The layout pass sizes the combo to one row, which would also
        // shrink its drop-down list; ask for a list of up to 10 rows.
        const CB_SETMINVISIBLE: u32 = 0x1701;
        SendMessageW(hwnd, CB_SETMINVISIBLE, Some(WPARAM(10)), Some(LPARAM(0)));
        let handle = register_widget(hwnd, WidgetKind::Picker, control_id);
        action::set(handle, on_change);

        geisterhand::register(
            handle,
            Widget::Picker,
            Event::Change,
            on_change,
            std::ptr::null(),
        );

        handle
    }
}

/// Add an item to the picker's dropdown list.
pub fn add_item(handle: i64, title_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };

    if let Some(hwnd) = super::get_hwnd(handle) {
        let wide = to_wide(&title);
        unsafe {
            SendMessageW(
                hwnd,
                CB_ADDSTRING,
                Some(WPARAM(0)),
                Some(LPARAM(wide.as_ptr() as isize)),
            );
        }
    }
}

/// Set the selected index of the picker.
pub fn set_selected(handle: i64, index: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        unsafe {
            SendMessageW(
                hwnd,
                CB_SETCURSEL,
                Some(WPARAM(index as usize)),
                Some(LPARAM(0)),
            );
        }
    }
}

/// Get the currently selected index of the picker. Returns -1 if no selection.
pub fn get_selected(handle: i64) -> i64 {
    if let Some(hwnd) = super::get_hwnd(handle) {
        let result = unsafe { SendMessageW(hwnd, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))) };
        return result.0 as i64;
    }
    -1
}

/// Handle CBN_SELCHANGE notification (notify_code == 1) from WM_COMMAND.
pub fn handle_selchange(handle: i64) {
    action::call(handle, || get_selected(handle) as f64);
}
