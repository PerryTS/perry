//! Toggle widget — Win32 BUTTON with BS_AUTOCHECKBOX style

use crate::wide::to_wide;
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui::js;

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{action, alloc_control_id, register_widget, WidgetKind};

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a Toggle (checkbox). Returns widget handle.
pub fn create(label_ptr: *const u8, on_change: f64) -> i64 {
    let label = unsafe { str_from_header(label_ptr) };
    let control_id = alloc_control_id();

    let wide = to_wide(&label);
    let class_name = to_wide("BUTTON");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(wide.as_ptr()),
            WINDOW_STYLE(BS_AUTOCHECKBOX as u32 | WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0),
            0,
            0,
            100,
            24,
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        )
        .unwrap();

        let handle = register_widget(hwnd, WidgetKind::Toggle, control_id);
        action::set(handle, on_change);
        geisterhand::register(handle, Widget::Toggle, Event::Change, on_change, label_ptr);
        handle
    }
}

/// Handle toggle click (BN_CLICKED on checkbox).
pub fn handle_click(handle: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        let checked = unsafe {
            SendMessageW(hwnd, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))).0
                == BST_CHECKED.0 as isize
        };
        action::call(handle, || js::boolean(checked));
    }
}

/// Set the checked state of a toggle (for two-way state binding).
pub fn set_state(handle: i64, on: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        let check = if on != 0 { BST_CHECKED } else { BST_UNCHECKED };
        unsafe {
            SendMessageW(
                hwnd,
                BM_SETCHECK,
                Some(WPARAM(check.0 as usize)),
                Some(LPARAM(0)),
            );
        }
    }
}
