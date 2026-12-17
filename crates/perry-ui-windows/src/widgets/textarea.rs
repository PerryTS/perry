//! TextArea widget — Win32 EDIT control with ES_MULTILINE | WS_VSCROLL.
//!
//! macOS uses NSTextView inside an NSScrollView; the Win32 equivalent
//! is the same EDIT class as TextField but with ES_MULTILINE +
//! ES_AUTOVSCROLL + WS_VSCROLL so the control wraps lines and grows a
//! scrollbar past its viewport. ES_WANTRETURN is set so Enter inserts
//! a newline instead of being eaten by the parent dialog's default
//! button (#3 Win32 multiline EDIT control).

use crate::wide::{to_wide, window_text};
use perry_ui::js;

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{action, alloc_control_id, register_widget, WidgetKind};

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a multi-line text area. Returns widget handle.
/// An edit control of many lines cannot show the placeholder.
pub fn create(_placeholder_ptr: *const u8, on_change: f64) -> i64 {
    let control_id = alloc_control_id();

    let class_name = to_wide("EDIT");
    let window_text = to_wide("");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(window_text.as_ptr()),
            WINDOW_STYLE(
                ES_MULTILINE as u32
                    | ES_AUTOVSCROLL as u32
                    | ES_WANTRETURN as u32
                    | ES_LEFT as u32
                    | WS_CHILD.0
                    | WS_VISIBLE.0
                    | WS_TABSTOP.0
                    | WS_BORDER.0
                    | WS_VSCROLL.0,
            ),
            0,
            0,
            400,
            200,
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        )
        .unwrap();

        let handle = register_widget(hwnd, WidgetKind::TextArea, control_id);
        action::set(handle, on_change);
        handle
    }
}

/// Set the text of a TextArea, without calling `onChange`.
pub fn set_string(handle: i64, text_ptr: *const u8) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        let text = unsafe { str_from_header(text_ptr) };
        let wide = to_wide(&text);
        action::quietly(|| unsafe {
            let _ = SetWindowTextW(hwnd, windows::core::PCWSTR(wide.as_ptr()));
        });
    }
}

/// The text of a TextArea as a raw string pointer.
pub fn get_string(handle: i64) -> i64 {
    js::raw_string(&super::get_hwnd(handle).map(window_text).unwrap_or_default())
}

/// Handle EN_CHANGE: call `onChange` with the text.
pub fn handle_change(handle: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        action::call(handle, || js::string(&window_text(hwnd)));
    }
}
