//! The canvas's window class.

use super::{draw, RECORDINGS};
use crate::wide::to_wide;
use crate::widgets::{find_handle_by_hwnd, get_hwnd, get_parking_hwnd};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

fn register_class() {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| unsafe {
        let class_name = to_wide("PerryCanvas");
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: GetModuleHandleW(None).unwrap().into(),
            hbrBackground: HBRUSH(GetStockObject(WHITE_BRUSH).0),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        });
    });
}

/// `None` when the system has no window left to give.
pub(super) fn create(width: i32, height: i32) -> Option<HWND> {
    register_class();
    let class_name = to_wide("PerryCanvas");
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(to_wide("").as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            0,
            0,
            width,
            height,
            Some(get_parking_hwnd()),
            None,
            Some(GetModuleHandleW(None).unwrap().into()),
            None,
        )
        .ok()
    }
}

pub(super) fn redraw(handle: i64) {
    if let Some(hwnd) = get_hwnd(handle) {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg != WM_PAINT {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    // BeginPaint and EndPaint validate the region, even with nothing to draw.
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    RECORDINGS.with(|all| {
        if let Some(recording) = all.borrow_mut().get_mut(&find_handle_by_hwnd(hwnd)) {
            let size = (client.right as f64, client.bottom as f64);
            draw::draw(hdc, recording.next_frame(size), client);
        }
    });
    let _ = EndPaint(hwnd, &ps);
    LRESULT(0)
}
