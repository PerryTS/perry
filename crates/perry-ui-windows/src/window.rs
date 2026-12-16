//! Multi-window support (Win32)

use crate::wide::to_wide;
use perry_ui::callback::Callback;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::HWND;

thread_local! {
    static WINDOWS: RefCell<HashMap<i64, windows::Win32::Foundation::HWND>> = RefCell::new(HashMap::new());
    /// Maps window id → root widget handle so we can re-layout on resize.
    static WINDOW_ROOTS: RefCell<HashMap<i64, i64>> = RefCell::new(HashMap::new());
    /// Reverse map: HWND (as isize) → window id, for the wndproc.
    static HWND_TO_WINDOW: RefCell<HashMap<isize, i64>> = RefCell::new(HashMap::new());
}

/// True when `hwnd` is a secondary Perry `Window(...)` top-level. Used by
/// the message pump's dialog-navigation gate (Tab focus movement must also
/// engage while focus sits on the window itself, before any control has
/// been focused).
pub fn is_perry_window_hwnd(hwnd_val: isize) -> bool {
    HWND_TO_WINDOW.with(|m| m.borrow().contains_key(&hwnd_val))
}

use perry_ffi::copy_string_from_raw as str_from_header;

unsafe extern "system" fn window_default_wnd_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    match msg {
        WM_ACTIVATE => {
            const WA_INACTIVE: usize = 0;
            if wparam.0 & 0xFFFF == WA_INACTIVE {
                focus_lost(hwnd);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCDESTROY => {
            forget(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SIZE => {
            let width = (lparam.0 & 0xFFFF) as i32;
            let height = ((lparam.0 >> 16) & 0xFFFF) as i32;
            let window_id = HWND_TO_WINDOW.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied());
            if let Some(wid) = window_id {
                let root = WINDOW_ROOTS.with(|m| m.borrow().get(&wid).copied());
                if let Some(root_handle) = root {
                    if let Some(child_hwnd) = crate::widgets::get_hwnd(root_handle) {
                        let _ = MoveWindow(child_hwnd, 0, 0, width, height, true);
                        crate::layout::layout_widget(root_handle, width, height);
                    }
                }
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            crate::theme::refresh_window_tree(hwnd);
            crate::dwm::apply_titlebar_theme(hwnd);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_COMMAND => {
            let control_id = (wparam.0 & 0xFFFF) as u16;
            let notify_code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            crate::widgets::handle_command(control_id, notify_code, lparam);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            use windows::Win32::Graphics::Gdi::HDC;
            let hdc = HDC(wparam.0 as *mut _);
            let child_hwnd = HWND(lparam.0 as *mut _);
            if let Some(result) = crate::widgets::text::handle_ctlcolor(hdc, child_hwnd) {
                return result;
            }
            if let Some(result) = crate::theme::handle_control_color(hdc, false) {
                return result;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        x if x == 0x0133 /* WM_CTLCOLOREDIT */ => {
            use windows::Win32::Graphics::Gdi::HDC;
            let hdc = HDC(wparam.0 as *mut _);
            let child_hwnd = HWND(lparam.0 as *mut _);
            if let Some(brush) = crate::widgets::textfield::handle_ctlcoloredit(hdc, child_hwnd) {
                return LRESULT(brush);
            }
            if let Some(result) = crate::theme::handle_control_color(hdc, true) {
                return result;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLORBTN => {
            use windows::Win32::Graphics::Gdi::{SetBkColor, SetBkMode, HDC, TRANSPARENT};
            let hdc = HDC(wparam.0 as *mut _);
            let mut walk = HWND(lparam.0 as *mut _);
            for _ in 0..10 {
                if let Ok(parent_hwnd) = GetParent(walk) {
                    if parent_hwnd.0.is_null() {
                        break;
                    }
                    let parent_handle = crate::widgets::find_handle_by_hwnd(parent_hwnd);
                    if parent_handle > 0 {
                        if let (Some(color), Some(brush)) = (
                            crate::widgets::get_bg_color(parent_handle),
                            crate::widgets::get_bg_brush(parent_handle),
                        ) {
                            SetBkColor(hdc, COLORREF(color));
                            SetBkMode(hdc, TRANSPARENT);
                            return LRESULT(brush.0 as isize);
                        }
                    }
                    walk = parent_hwnd;
                } else {
                    break;
                }
            }
            if let Some(result) = crate::theme::handle_control_color(hdc, true) {
                return result;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_DRAWITEM => {
            if crate::widgets::button::handle_draw_item(lparam) {
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => {
            use windows::Win32::Graphics::Gdi::HDC;
            let window_id = HWND_TO_WINDOW.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied());
            if let Some(wid) = window_id {
                if let Some(root) = WINDOW_ROOTS.with(|m| m.borrow().get(&wid).copied()) {
                    if let Some(brush) = crate::widgets::get_bg_brush(root) {
                        let hdc = HDC(wparam.0 as *mut _);
                        let mut rect = RECT::default();
                        let _ = GetClientRect(hwnd, &mut rect);
                        windows::Win32::Graphics::Gdi::FillRect(hdc, &rect, brush);
                        return LRESULT(1);
                    }
                }
            }
            crate::theme::erase_background(hwnd, HDC(wparam.0 as *mut _))
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

static WINDOW_OPS: perry_ui::window::WindowOps = perry_ui::window::WindowOps {
    set_body,
    show,
    hide,
    close,
    set_size,
    on_focus_lost,
};

/// Create a new window.
pub fn create(title_ptr: *const u8, width: f64, height: f64) -> i64 {
    let title = unsafe { str_from_header(title_ptr) };
    let id = perry_ui::window::next_id(&WINDOW_OPS);

    {
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::*;
        use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::*;

        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap();
            let class_name = to_wide("PerryWindow");

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_default_wnd_proc),
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);

            let title_wide = to_wide(&title);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title_wide.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                width as i32,
                height as i32,
                None,
                None,
                Some(HINSTANCE::from(hinstance)),
                None,
            )
            .unwrap();

            // Modern Win11 chrome by default (rounded corners + theme-aware
            // title bar) to match the main app window — issue #4681. Ignored
            // on Windows 10 and earlier.
            crate::dwm::apply_default_window_chrome(hwnd);

            HWND_TO_WINDOW.with(|m| m.borrow_mut().insert(hwnd.0 as isize, id));
            WINDOWS.with(|w| w.borrow_mut().insert(id, hwnd));
        }
    }

    id
}

/// Outside the borrow: the messages that a call on the window sends can run a callback.
fn hwnd_of(window_handle: i64) -> Option<HWND> {
    WINDOWS.with_borrow(|windows| windows.get(&window_handle).copied())
}

/// Drop what belongs to a window that is gone.
fn forget(hwnd: HWND) {
    let id = HWND_TO_WINDOW.with_borrow_mut(|windows| windows.remove(&(hwnd.0 as isize)));
    if let Some(id) = id {
        WINDOWS.with_borrow_mut(|windows| windows.remove(&id));
        WINDOW_ROOTS.with_borrow_mut(|roots| roots.remove(&id));
        ON_FOCUS_LOST.with_borrow_mut(|callbacks| callbacks.remove(&id));
    }
}

/// Give the root widget the size of the window.
unsafe fn layout(hwnd: HWND, widget: i64, child: HWND) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut rect = RECT::default();
    let _ = GetClientRect(hwnd, &mut rect);
    let _ = MoveWindow(child, 0, 0, rect.right, rect.bottom, true);
    crate::layout::layout_widget(widget, rect.right, rect.bottom);
}

/// Set the body (root widget) of a window.
pub extern "C" fn set_body(window_handle: i64, widget_handle: i64) {
    crate::toolbar::set_body(Some(window_handle), widget_handle);
}

/// Show a widget as the whole content of a window.
pub(crate) fn show_body(window_handle: i64, widget_handle: i64) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    WINDOW_ROOTS.with(|m| m.borrow_mut().insert(window_handle, widget_handle));
    let (Some(hwnd), Some(child)) = (
        hwnd_of(window_handle),
        crate::widgets::get_hwnd(widget_handle),
    ) else {
        return;
    };
    unsafe {
        let _ = SetParent(child, Some(hwnd));
        let style = GetWindowLongW(child, GWL_STYLE) as u32;
        SetWindowLongW(child, GWL_STYLE, (style | WS_CHILD.0) as i32);
        layout(hwnd, widget_handle, child);
    }
}

/// Lay out the content of a window again, after it changed.
pub(crate) fn relayout(window_handle: i64) {
    let root = WINDOW_ROOTS.with_borrow(|roots| roots.get(&window_handle).copied());
    let child = root.and_then(crate::widgets::get_hwnd);
    if let (Some(hwnd), Some(root), Some(child)) = (hwnd_of(window_handle), root, child) {
        unsafe { layout(hwnd, root, child) };
    }
}

/// Show a window.
pub extern "C" fn show(window_handle: i64) {
    use windows::Win32::Graphics::Gdi::UpdateWindow;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let Some(hwnd) = hwnd_of(window_handle) else {
        return;
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        // The window that lost the focus may have closed this one.
        if hwnd_of(window_handle).is_none() {
            return;
        }
        // `set_body` may have run while the window was hidden.
        relayout(window_handle);
        let _ = UpdateWindow(hwnd);
    }
}

/// Close a window.
pub extern "C" fn close(window_handle: i64) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    if let Some(hwnd) = hwnd_of(window_handle) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

thread_local! {
    static ON_FOCUS_LOST: RefCell<HashMap<i64, Callback>> = RefCell::new(HashMap::new());
}

/// Hide a window without destroying it.
pub extern "C" fn hide(window_handle: i64) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    if let Some(hwnd) = hwnd_of(window_handle) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// Set window size.
pub extern "C" fn set_size(window_handle: i64, width: f64, height: f64) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    if let Some(hwnd) = hwnd_of(window_handle) {
        let flags = SWP_NOMOVE | SWP_NOZORDER;
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, width as i32, height as i32, flags);
        }
    }
}

/// Register a callback for focus loss.
pub extern "C" fn on_focus_lost(window_handle: i64, callback: f64) {
    let callback = Callback::new(callback);
    ON_FOCUS_LOST.with_borrow_mut(|callbacks| callbacks.insert(window_handle, callback));
}

fn focus_lost(hwnd: HWND) {
    let window = HWND_TO_WINDOW.with_borrow(|windows| windows.get(&(hwnd.0 as isize)).copied());
    let callback =
        window.and_then(|id| ON_FOCUS_LOST.with_borrow(|callbacks| callbacks.get(&id).cloned()));
    if let Some(callback) = callback {
        callback.run();
    }
}
