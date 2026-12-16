//! ZStack widget — custom window class where all children are positioned at (0,0)
//! overlapping each other (z-order determines visual stacking).

use crate::wide::to_wide;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{register_widget_with_layout, WidgetKind};

static ZSTACK_CLASS_REGISTERED: std::sync::Once = std::sync::Once::new();

fn ensure_class_registered() {
    ZSTACK_CLASS_REGISTERED.call_once(|| {
        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap();
            let class_name = to_wide("PerryZStack");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(zstack_wnd_proc),
                hInstance: hinstance.into(),
                hbrBackground: HBRUSH(std::ptr::null_mut()), // transparent
                lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        }
    });
}

unsafe extern "system" fn zstack_wnd_proc(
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

/// Create a ZStack. Returns widget handle.
/// All children are placed at (0,0) and overlap — z-order determines visual stacking.
pub fn create() -> i64 {
    ensure_class_registered();
    let class_name = to_wide("PerryZStack");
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

        register_widget_with_layout(hwnd, WidgetKind::ZStack, 0.0, (0.0, 0.0, 0.0, 0.0))
    }
}
