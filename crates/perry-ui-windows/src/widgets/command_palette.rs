//! Command palette: a popup window that holds a search field and a list box with the rows of
//! `perry_ui::command_palette`.

use crate::wide::to_wide;
use perry_ui::command_palette;
use std::cell::RefCell;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// The popup, its search field and its list, while the palette is open.
    static POPUP: RefCell<Option<(HWND, HWND, HWND)>> = const { RefCell::new(None) };
}

/// Draw the rows again, when the palette is open.
pub fn refresh() {
    let Some((_, _, list)) = POPUP.with_borrow(|popup| *popup) else {
        return;
    };
    let rows = command_palette::rows();
    unsafe {
        SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for row in &rows {
            let text = to_wide(row);
            let text_ptr = LPARAM(text.as_ptr() as isize);
            SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(text_ptr));
        }
        if !rows.is_empty() {
            SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
}

pub fn show() {
    {
        // Already showing? Re-focus + filter.
        let already = POPUP.with(|p| p.borrow().is_some());
        if already {
            command_palette::set_query("");
            refresh();
            POPUP.with(|p| {
                if let Some((popup, edit, _)) = *p.borrow() {
                    unsafe {
                        let _ = ShowWindow(popup, SW_SHOW);
                        let _ = SetFocus(Some(edit));
                    }
                }
            });
            return;
        }
        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap();
            let class_name = to_wide("PerryCommandPalette");
            // Idempotent class registration.
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(palette_wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                style: CS_DROPSHADOW,
                ..Default::default()
            };
            RegisterClassExW(&wc);

            // Center over the primary monitor.
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            let w = 540;
            let h = 380;
            let x = (screen_w - w) / 2;
            let y = (screen_h - h) / 3;

            let title = to_wide("");
            let popup = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP | WS_BORDER,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(HINSTANCE::from(hinstance)),
                None,
            )
            .unwrap();

            let edit_class = to_wide("EDIT");
            let edit_text = to_wide("");
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(edit_class.as_ptr()),
                PCWSTR(edit_text.as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                10,
                10,
                w - 20,
                28,
                Some(popup),
                Some(HMENU(1 as *mut _)),
                Some(HINSTANCE::from(hinstance)),
                None,
            )
            .unwrap();

            let list_class = to_wide("LISTBOX");
            let list_text = to_wide("");
            let list = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(list_class.as_ptr()),
                PCWSTR(list_text.as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_BORDER | WS_VSCROLL | WINDOW_STYLE(LBS_NOTIFY as u32),
                10,
                48,
                w - 20,
                h - 60,
                Some(popup),
                Some(HMENU(2 as *mut _)),
                Some(HINSTANCE::from(hinstance)),
                None,
            )
            .unwrap();
            crate::theme::refresh_window_tree(popup);

            POPUP.with(|p| *p.borrow_mut() = Some((popup, edit, list)));
            command_palette::set_query("");
            refresh();

            let _ = ShowWindow(popup, SW_SHOW);
            let _ = SetFocus(Some(edit));
        }
    }
}

pub fn hide() {
    // `WM_DESTROY` takes the cell again before `DestroyWindow` returns.
    if let Some((popup, _, _)) = POPUP.take() {
        let _ = unsafe { DestroyWindow(popup) };
    }
}

/// Take Return and Escape, whichever control of the palette has the focus.
pub fn take_key(message: &MSG) -> bool {
    let Some((popup, _, _)) = POPUP.with_borrow(|popup| *popup) else {
        return false;
    };
    let ours = unsafe { GetAncestor(message.hwnd, GA_ROOT) } == popup;
    if !ours || message.message != WM_KEYDOWN {
        return false;
    }
    match message.wParam.0 as u16 {
        key if key == VK_RETURN.0 => run_selected(),
        key if key == VK_ESCAPE.0 => hide(),
        _ => return false,
    }
    true
}

fn run_selected() {
    let row = POPUP.with(|p| {
        p.borrow().map(|(_, _, list)| unsafe {
            SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i64
        })
    });
    if let Some(row) = row.and_then(|row| usize::try_from(row).ok()) {
        command_palette::run(row, hide);
    }
}

unsafe extern "system" fn palette_wnd_proc(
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
    match msg {
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            crate::theme::refresh_window_tree(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => crate::theme::erase_background(hwnd, HDC(wparam.0 as *mut _)),
        WM_COMMAND => {
            let control_id = (wparam.0 & 0xFFFF) as u16;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u16;
            // EN_CHANGE = 0x0300 (search field) — re-filter listbox.
            if control_id == 1 && notify == 0x0300 {
                POPUP.with(|p| {
                    if let Some((_, edit, _)) = *p.borrow() {
                        let mut buf = [0u16; 256];
                        let len = GetWindowTextW(edit, &mut buf);
                        let s = String::from_utf16_lossy(&buf[..len as usize]);
                        command_palette::set_query(&s);
                    }
                });
                refresh();
            }
            // LBN_DBLCLK = 2 — double-click runs.
            if control_id == 2 && notify == 2 {
                run_selected();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            POPUP.with(|p| *p.borrow_mut() = None);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
