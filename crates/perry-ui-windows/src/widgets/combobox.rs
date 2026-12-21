//! Combobox widget — Win32 `COMBOBOX` with `CBS_DROPDOWN` style
//! (editable text + dropdown list). The picker widget already uses
//! `CBS_DROPDOWNLIST` (read-only); this is the editable variant.
//!
//! Edit-text changes route through `CBN_EDITCHANGE` (notify code 5);
//! dropdown picks route through `CBN_SELCHANGE` (notify code 1) which
//! the picker already handles. Both paths land in the central WM_COMMAND
//! dispatcher; we add a Combobox arm there.

use crate::wide::{to_wide, window_text};
use perry_ui::js;

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{action, alloc_control_id, register_widget, WidgetKind};

use perry_ffi::copy_string_from_raw as str_from_header;

const CB_ADDSTRING: u32 = 0x0143;
const CB_GETCURSEL: u32 = 0x0147;
const CB_GETLBTEXT: u32 = 0x0148;
const CB_GETLBTEXTLEN: u32 = 0x0149;

pub fn create(initial_ptr: *const u8, on_change: f64) -> i64 {
    let initial = unsafe { str_from_header(initial_ptr) };
    let control_id = alloc_control_id();

    let class_name = to_wide("COMBOBOX");
    let initial_w = to_wide(&initial);
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        // CBS_DROPDOWN = 0x0002 (editable text + dropdown list).
        // CBS_AUTOHSCROLL keeps the edit field horizontally scrolled
        // so long values don't visually truncate during typing.
        const CBS_DROPDOWN: u32 = 0x0002;
        const CBS_AUTOHSCROLL: u32 = 0x0040;
        let style = WINDOW_STYLE(
            CBS_DROPDOWN
                | CBS_AUTOHSCROLL
                | WS_CHILD.0
                | WS_VISIBLE.0
                | WS_TABSTOP.0
                | WS_VSCROLL.0,
        );
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(initial_w.as_ptr()),
            style,
            0,
            0,
            220,
            200,
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        );
        let Ok(hwnd) = hwnd else {
            return register_widget(HWND(std::ptr::null_mut()), WidgetKind::Combobox, control_id);
        };

        let handle = register_widget(hwnd, WidgetKind::Combobox, control_id);
        action::set(handle, on_change);
        handle
    }
}

pub fn add_item(handle: i64, value_ptr: *const u8) {
    let value = unsafe { str_from_header(value_ptr) };
    let Some(hwnd) = super::get_hwnd(handle) else {
        return;
    };
    let wide = to_wide(&value);
    unsafe {
        SendMessageW(
            hwnd,
            CB_ADDSTRING,
            Some(WPARAM(0)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
}

pub fn set_value(handle: i64, value_ptr: *const u8) {
    let value = unsafe { str_from_header(value_ptr) };
    let Some(hwnd) = super::get_hwnd(handle) else {
        return;
    };
    let wide = to_wide(&value);
    action::quietly(|| unsafe {
        SetWindowTextW(hwnd, windows::core::PCWSTR(wide.as_ptr())).ok();
    });
}

pub fn get_value(handle: i64) -> f64 {
    js::optional_string(super::get_hwnd(handle).map(window_text).as_deref())
}

/// Called by the WM_COMMAND router when CBN_EDITCHANGE (5) or
/// CBN_SELCHANGE (1) fires on a Combobox handle. Reads the current
/// edit-text value and fires onChange with it (NaN-boxed STRING).
pub fn handle_change(handle: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        action::call(handle, || js::string(&window_text(hwnd)));
    }
}

pub fn handle_dropdown_pick(handle: i64) {
    // Apply the picked item's text to the edit field and fire the same
    // change callback. CB_GETCURSEL gives the index, CB_GETLBTEXT
    // copies the text.
    let Some(hwnd) = super::get_hwnd(handle) else {
        return;
    };
    unsafe {
        let idx = SendMessageW(hwnd, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
        if idx < 0 {
            return;
        }
        let row = Some(WPARAM(idx as usize));
        let len = SendMessageW(hwnd, CB_GETLBTEXTLEN, row, Some(LPARAM(0))).0;
        let mut text = vec![0u16; len.max(0) as usize + 1];
        let target = Some(LPARAM(text.as_mut_ptr() as isize));
        SendMessageW(hwnd, CB_GETLBTEXT, row, target);
        action::quietly(|| {
            SetWindowTextW(hwnd, windows::core::PCWSTR(text.as_ptr())).ok();
        });
    }
    handle_change(handle);
}
