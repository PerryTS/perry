//! Toolbar (Win32 — simple button bar in a container)

use crate::wide::to_wide;
use perry_ui::callback::Callback;
use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Toolbar {
    hwnd: HWND,
    /// The live buttons and what each runs.
    buttons: Vec<(HWND, Callback)>,
}

thread_local! {
    /// The handle of a toolbar is its position, from one.
    static TOOLBARS: RefCell<Vec<Toolbar>> = const { RefCell::new(Vec::new()) };
}

use perry_ffi::copy_string_from_raw as str_from_header;

unsafe extern "system" fn toolbar_default_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COMMAND {
        run_action(hwnd, wparam, HWND(lparam.0 as *mut _));
        return LRESULT(0);
    }
    if let Some(result) =
        unsafe { crate::theme::handle_container_message(hwnd, msg, wparam, lparam) }
    {
        return result;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn run_action(toolbar: HWND, wparam: WPARAM, button: HWND) {
    let notification = (wparam.0 >> 16) as u32 & 0xFFFF;
    if notification != BN_CLICKED {
        return;
    }
    // Outside the borrow: the action may add buttons.
    let action = TOOLBARS.with_borrow(|toolbars| {
        let toolbar = toolbars.iter().find(|entry| entry.hwnd == toolbar)?;
        let (_, action) = toolbar.buttons.iter().find(|(hwnd, _)| *hwnd == button)?;
        Some(action.clone())
    });
    if let Some(action) = action {
        action.run();
    }
}

fn hwnd_of(toolbar_handle: i64) -> Option<HWND> {
    let index = usize::try_from(toolbar_handle).ok()?.checked_sub(1)?;
    TOOLBARS.with_borrow(|toolbars| toolbars.get(index).map(|toolbar| toolbar.hwnd))
}

/// Create a toolbar (horizontal button container).
pub fn create() -> i64 {
    let hwnd = unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let class_name = to_wide("PerryToolbar");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(toolbar_default_wnd_proc),
            hInstance: hinstance.into(),
            hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as *mut _),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);

        // A child window needs a parent: the parking window, until `attach`.
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            800,
            32,
            Some(crate::widgets::get_parking_hwnd()),
            None,
            Some(HINSTANCE::from(hinstance)),
            None,
        )
        .unwrap()
    };
    crate::theme::apply_control_theme(hwnd);
    TOOLBARS.with_borrow_mut(|toolbars| {
        toolbars.push(Toolbar {
            hwnd,
            buttons: Vec::new(),
        });
        toolbars.len() as i64
    })
}

/// Add a button item to the toolbar. Win32 buttons show no icon.
pub fn add_item(toolbar_handle: i64, label_ptr: *const u8, _icon_ptr: *const u8, callback: f64) {
    let label = to_wide(&unsafe { str_from_header(label_ptr) });
    let action = Callback::new(callback);
    let Some(parent) = hwnd_of(toolbar_handle) else {
        return;
    };
    let index = toolbar_handle as usize - 1;
    let count = TOOLBARS.with_borrow(|toolbars| toolbars[index].buttons.len());
    let class = to_wide("BUTTON");
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let button = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR(label.as_ptr()),
            WINDOW_STYLE(BS_PUSHBUTTON as u32 | WS_CHILD.0 | WS_VISIBLE.0),
            count as i32 * 80,
            2,
            76,
            28,
            Some(parent),
            None,
            Some(HINSTANCE::from(hinstance)),
            None,
        );
        if let Ok(button) = button {
            crate::theme::apply_control_theme(button);
            TOOLBARS.with_borrow_mut(|toolbars| toolbars[index].buttons.push((button, action)));
        }
    }
}

/// Attach toolbar to the main app window.
pub fn attach(toolbar_handle: i64) {
    if let (Some(toolbar), Some(app)) = (hwnd_of(toolbar_handle), crate::app::get_main_hwnd()) {
        unsafe {
            let _ = SetParent(toolbar, Some(app));
        }
    }
}
