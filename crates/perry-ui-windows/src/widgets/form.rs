//! Form/Section widgets — Form is a VStack-like container, Section is a BS_GROUPBOX frame

use crate::wide::to_wide;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{alloc_control_id, register_widget_with_layout, WidgetKind};

use perry_ffi::copy_string_from_raw as str_from_header;

static FORM_CLASS_REGISTERED: std::sync::Once = std::sync::Once::new();

fn ensure_form_class_registered() {
    FORM_CLASS_REGISTERED.call_once(|| unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let class_name = to_wide("PerryForm");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(form_wnd_proc),
            hInstance: hinstance.into(),
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
}

unsafe extern "system" fn form_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(result) =
        unsafe { crate::theme::handle_container_message(hwnd, msg, wparam, lparam) }
    {
        return result;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Create a Form (VStack-like container with default spacing=16 and insets of 20 on all sides).
/// Returns widget handle.
pub fn create() -> i64 {
    ensure_form_class_registered();
    let class_name = to_wide("PerryForm");
    let window_text = to_wide("");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            // WS_EX_CONTROLPARENT: dialog manager recurses into
            // containers for Tab navigation (see vstack.rs).
            WINDOW_EX_STYLE(WS_EX_CONTROLPARENT.0),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(window_text.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            0,
            0,
            100,
            100,
            Some(super::get_parking_hwnd()),
            None,
            Some(HINSTANCE::from(hinstance)),
            None,
        )
        .unwrap();

        register_widget_with_layout(hwnd, WidgetKind::Form, 16.0, (20.0, 20.0, 20.0, 20.0))
    }
}

/// Create a Section (BS_GROUPBOX frame with title + inner VStack).
/// Returns widget handle of the groupbox container.
pub fn section_create(title_ptr: *const u8) -> i64 {
    let title = unsafe { str_from_header(title_ptr) };

    let control_id = alloc_control_id();
    let wide_title = to_wide(&title);
    let class_name = to_wide("BUTTON");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();

        // Create the BS_GROUPBOX frame
        let groupbox_hwnd = CreateWindowExW(
            // WS_EX_CONTROLPARENT: dialog manager recurses into
            // containers for Tab navigation (see vstack.rs).
            WINDOW_EX_STYLE(WS_EX_CONTROLPARENT.0),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(wide_title.as_ptr()),
            WINDOW_STYLE(BS_GROUPBOX as u32 | WS_CHILD.0 | WS_VISIBLE.0 | WS_CLIPCHILDREN.0),
            0,
            0,
            200,
            100,
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        )
        .unwrap();

        // Register the groupbox as a VStack-like container with spacing and insets
        // The top inset is larger (24) to account for the groupbox title bar
        register_widget_with_layout(
            groupbox_hwnd,
            WidgetKind::Section,
            8.0,
            (24.0, 12.0, 12.0, 12.0),
        )
    }
}
