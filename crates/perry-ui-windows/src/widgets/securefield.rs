//! SecureField widget — Win32 EDIT control with ES_PASSWORD flag

use crate::wide::{to_wide, window_text};
use perry_ui::js;

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{action, alloc_control_id, register_widget, WidgetKind};

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a SecureField (password input). Returns widget handle.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    let placeholder = unsafe { str_from_header(placeholder_ptr) };
    let control_id = alloc_control_id();

    let class_name = to_wide("EDIT");
    let window_text = to_wide("");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(window_text.as_ptr()),
            WINDOW_STYLE(
                ES_PASSWORD as u32
                    | ES_AUTOHSCROLL as u32
                    | ES_LEFT as u32
                    | WS_BORDER.0
                    | WS_CHILD.0
                    | WS_VISIBLE.0
                    | WS_TABSTOP.0,
            ),
            0,
            0,
            200,
            24,
            // WS_CHILD requires a parent HWND; same pattern as picker/
            // button/textfield — use the parking window until
            // layout::relayout() moves the control to its real parent.
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        )
        .unwrap();

        // Set placeholder text (cue banner)
        if !placeholder.is_empty() {
            let wide = to_wide(&placeholder);
            SendMessageW(
                hwnd,
                EM_SETCUEBANNER,
                Some(WPARAM(0)),
                Some(LPARAM(wide.as_ptr() as isize)),
            );
        }

        let handle = register_widget(hwnd, WidgetKind::SecureField, control_id);
        // Same face as Text instead of the dialog font (textfieldSetFontSize replaces it).
        let font = super::text::create_font_with_family_pub(14, 400, "Segoe UI");
        if !font.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
        }
        action::set(handle, on_change);
        handle
    }
}

/// Handle EN_CHANGE: call `onChange` with the text.
pub fn handle_change(handle: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        action::call(handle, || js::string(&window_text(hwnd)));
    }
}
