//! The options of the main window.
//!
//! A Win32 call can send messages to the window procedure, which reads the app table: no
//! function here calls one while it has the table borrowed.

use super::{app_hwnd, AppEntry, APPS};
use perry_ui::frame::WindowState;
use perry_ui::main_window::{ActivationPolicy, WindowLevel};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn change(app: i64, change: impl FnOnce(&mut AppEntry)) {
    APPS.with_borrow_mut(|apps| apps.get_mut(app).map(change));
}

pub fn set_min_size(app: i64, width: f64, height: f64) {
    change(app, |entry| entry.min_size = Some((width, height)));
}

pub fn set_max_size(app: i64, width: f64, height: f64) {
    change(app, |entry| entry.max_size = Some((width, height)));
}

/// `app_run` restores the frame, after the window is set up and before it shows.
pub fn set_frame_autosave_name(app: i64, name: Option<String>) {
    change(app, |entry| entry.frame_autosave_name = name);
}

/// For `app_run`: the state needs a window that is ready to show.
pub fn set_window_state(app: i64, state: WindowState) {
    change(app, |entry| entry.window_state = state);
}

pub fn app_set_size(app: i64, width: f64, height: f64) {
    if let Some(hwnd) = app_hwnd(app) {
        let flags = SWP_NOMOVE | SWP_NOZORDER;
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, width as i32, height as i32, flags);
        }
    }
}

pub fn app_set_frameless(app: i64) {
    let Some(hwnd) = app_hwnd(app) else {
        return;
    };
    let style = WS_POPUP | WS_CLIPCHILDREN | WS_VISIBLE;
    // A new style shows once the frame is told that it changed.
    let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
    unsafe {
        SetWindowLongW(hwnd, GWL_STYLE, style.0 as i32);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
    }
    crate::dwm::apply_rounded_corners(hwnd);
}

/// Windows has one level above the normal one.
pub fn app_set_level(app: i64, level: WindowLevel) {
    if let Some(hwnd) = app_hwnd(app) {
        let after = match level {
            WindowLevel::Normal => HWND_NOTOPMOST,
            WindowLevel::Floating | WindowLevel::StatusBar | WindowLevel::Modal => HWND_TOPMOST,
        };
        unsafe {
            let _ = SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        }
    }
}

/// The whole window, with what it contains, at 90 % opacity.
pub fn app_set_transparent(app: i64) {
    if let Some(hwnd) = app_hwnd(app) {
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            SetWindowLongW(hwnd, GWL_EXSTYLE, (style | WS_EX_LAYERED.0) as i32);
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 230, LWA_ALPHA);
        }
    }
}

/// The backdrop closest to an AppKit material, on Windows 11 22H2 and later.
pub fn app_set_vibrancy(app: i64, material: &str) {
    const MICA: i32 = 2;
    const ACRYLIC: i32 = 3;
    const MICA_ALT: i32 = 4;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let Some(hwnd) = app_hwnd(app) else {
        return;
    };
    let backdrop = match material {
        "sidebar" | "underWindowBackground" | "behindWindow" => MICA,
        "titlebar" | "headerView" => MICA_ALT,
        _ => ACRYLIC,
    };
    unsafe {
        crate::dwm::set_backdrop(hwnd, backdrop);
        crate::dwm::set_attr_i32(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
        // The frame covers the whole client area, so the backdrop shows there too. The test
        // harness links without the dwmapi.lib of an app.
        #[link(name = "dwmapi")]
        unsafe extern "system" {
            fn DwmExtendFrameIntoClientArea(hwnd: isize, margins: *const [i32; 4]) -> i32;
        }
        let _ = DwmExtendFrameIntoClientArea(hwnd.0 as isize, &[-1; 4]);
    }
}

/// A tool window has no button in the taskbar.
pub fn apply_activation_policy(policy: ActivationPolicy) {
    let windows: Vec<HWND> =
        APPS.with_borrow(|apps| apps.iter().map(|(_, app)| app.hwnd).collect());
    for hwnd in windows {
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let new = if policy.hides_main_window() {
                (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0
            } else {
                style & !WS_EX_TOOLWINDOW.0
            };
            if new == style {
                continue;
            }
            // The taskbar looks at the style of a window when it shows.
            let visible = IsWindowVisible(hwnd).as_bool();
            // Hiding the window that has the keyboard gives it to another app.
            let show = if GetForegroundWindow() == hwnd {
                SW_SHOW
            } else {
                SW_SHOWNA
            };
            if visible {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            SetWindowLongW(hwnd, GWL_EXSTYLE, new as i32);
            if visible {
                let _ = ShowWindow(hwnd, show);
            }
        }
    }
}
