//! Continuous pointer events for perry/ui on Windows (issue #1868).
//!
//! Wires `onMouseDown`, `onMouseUp`, `onMouseMove` (and the
//! `(isHovering)` flavor of `onHover`) and generic `onClick` by subclassing
//! each registered widget's HWND with `SetWindowSubclass`. The subclass proc
//! intercepts `WM_MOUSEMOVE`, `WM_*BUTTONDOWN`, `WM_*BUTTONUP`,
//! `WM_XBUTTONDOWN/UP` and `WM_MOUSELEAVE`, then forwards the rest to
//! `DefSubclassProc` so the underlying control keeps behaving normally.
//!
//! Coordinates from `LPARAM` are client-area pixels; we divide by the
//! app DPI scale so callbacks receive widget-local *points* (top-left
//! origin), matching the macOS / GTK4 backends.
//!
//! `TrackMouseEvent` is registered on the first `WM_MOUSEMOVE` per
//! widget so `WM_MOUSELEAVE` actually fires — that's also what drives
//! the `onHover(false)` callback on exit.

use perry_ui::callback::Callback;
use perry_ui::pointer::{self, Device, Event, Pointer};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::SystemServices::SS_NOTIFY;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowLongW, SetWindowLongW, GWL_STYLE, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN,
    WM_XBUTTONUP,
};

const SUBCLASS_ID: usize = 0xAFA_1868;

thread_local! {
    /// By widget handle.
    static CLICK_CB: RefCell<HashMap<i64, Callback>> = RefCell::default();
    /// HWND addresses that already have our subclass proc installed.
    static SUBCLASSED: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    /// HWNDs that called TrackMouseEvent during their last WM_MOUSEMOVE
    /// — we re-arm after every WM_MOUSELEAVE because Win32's tracking
    /// is one-shot.
    static TRACKING: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
}

fn listen(handle: i64, event: Event, callback: f64) {
    pointer::listen(handle, event, callback);
    install_subclass(handle);
}

fn install_subclass(handle: i64) {
    let Some(hwnd) = crate::widgets::get_hwnd(handle) else {
        return;
    };
    let key = hwnd.0 as isize;
    let already = SUBCLASSED.with(|s| s.borrow().contains(&key));
    if already {
        return;
    }
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(pointer_subclass_proc), SUBCLASS_ID, 0);
    }
    SUBCLASSED.with(|s| {
        s.borrow_mut().insert(key);
    });
}

fn enable_static_notifications(handle: i64) {
    let Some(hwnd) = crate::widgets::get_hwnd(handle) else {
        return;
    };
    let mut class_name = [0u16; 32];
    let length = unsafe { GetClassNameW(hwnd, &mut class_name) };
    if length <= 0 {
        return;
    }
    let class_name = String::from_utf16_lossy(&class_name[..length as usize]);
    if !class_name.eq_ignore_ascii_case("STATIC") {
        return;
    }
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        SetWindowLongW(hwnd, GWL_STYLE, (style | SS_NOTIFY.0) as i32);
    }
}

fn arm_mouse_leave(hwnd: HWND) {
    let key = hwnd.0 as isize;
    let already = TRACKING.with(|s| s.borrow().contains(&key));
    if already {
        return;
    }
    let mut tme = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut tme);
    }
    TRACKING.with(|s| {
        s.borrow_mut().insert(key);
    });
}

/// Decode `LPARAM` into widget-local *points* (top-left origin),
/// dividing by the app DPI scale so callbacks see the same coordinate
/// space as the macOS / GTK4 backends. `LPARAM` is `(y_hi, x_lo)` of
/// signed 16-bit client-area pixels.
fn decode_xy(lparam: LPARAM) -> (f64, f64) {
    let raw = lparam.0 as u32;
    let x_px = (raw & 0xFFFF) as i16 as f64;
    let y_px = ((raw >> 16) & 0xFFFF) as i16 as f64;
    let scale = crate::app::get_dpi_scale().max(1.0);
    (x_px / scale, y_px / scale)
}

fn js_button_from_x_wparam(wparam: WPARAM) -> u32 {
    // X-button HIWORD: XBUTTON1=1 → web "back", XBUTTON2=2 → "forward".
    match (wparam.0 >> 16) & 0xFFFF {
        1 => 3, // Back
        2 => 4, // Forward
        _ => 0,
    }
}

unsafe extern "system" fn pointer_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _refdata: usize,
) -> LRESULT {
    let handle = crate::widgets::find_handle_by_hwnd(hwnd);
    if handle > 0 {
        dispatch_message(handle, hwnd, msg, wparam, lparam);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn dispatch_message(handle: i64, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    match msg {
        m if m == WM_MOUSEMOVE => {
            arm_mouse_leave(hwnd);
            let (x, y) = decode_xy(lparam);
            pointer::hover(handle, true);
            fire(handle, Event::Move, x, y, 0);
        }
        m if m == WM_MOUSELEAVE => {
            TRACKING.with(|s| {
                s.borrow_mut().remove(&(hwnd.0 as isize));
            });
            pointer::hover(handle, false);
        }
        m if m == WM_LBUTTONDOWN => {
            let (x, y) = decode_xy(lparam);
            fire(handle, Event::Down, x, y, 0);
        }
        m if m == WM_LBUTTONUP => {
            let (x, y) = decode_xy(lparam);
            fire(handle, Event::Up, x, y, 0);
            fire_click(handle);
        }
        m if m == WM_RBUTTONDOWN => {
            let (x, y) = decode_xy(lparam);
            fire(handle, Event::Down, x, y, 2);
        }
        m if m == WM_RBUTTONUP => {
            let (x, y) = decode_xy(lparam);
            fire(handle, Event::Up, x, y, 2);
        }
        m if m == WM_MBUTTONDOWN => {
            let (x, y) = decode_xy(lparam);
            fire(handle, Event::Down, x, y, 1);
        }
        m if m == WM_MBUTTONUP => {
            let (x, y) = decode_xy(lparam);
            fire(handle, Event::Up, x, y, 1);
        }
        m if m == WM_XBUTTONDOWN => {
            let (x, y) = decode_xy(lparam);
            let btn = js_button_from_x_wparam(wparam);
            fire(handle, Event::Down, x, y, btn);
        }
        m if m == WM_XBUTTONUP => {
            let (x, y) = decode_xy(lparam);
            let btn = js_button_from_x_wparam(wparam);
            fire(handle, Event::Up, x, y, btn);
        }
        _ => {}
    }
}

fn fire_click(handle: i64) {
    // Outside the borrow: a callback may create widgets.
    let callback = CLICK_CB.with_borrow(|callbacks| callbacks.get(&handle).cloned());
    if let Some(callback) = callback {
        callback.run();
    }
}

fn fire(handle: i64, event: Event, x: f64, y: f64, button: u32) {
    let device = Device::Mouse;
    let pointer = Pointer {
        x,
        y,
        button,
        device,
    };
    pointer::fire(handle, event, pointer);
}

// ---------------------------------------------------------------------------
// Public registration. Mirrors the macOS / GTK4 / iOS surface.
// ---------------------------------------------------------------------------

pub fn set_on_mouse_down(handle: i64, callback: f64) {
    listen(handle, Event::Down, callback);
}

pub fn set_on_mouse_up(handle: i64, callback: f64) {
    listen(handle, Event::Up, callback);
}

pub fn set_on_mouse_move(handle: i64, callback: f64) {
    listen(handle, Event::Move, callback);
}

pub fn set_on_hover(handle: i64, callback: f64) {
    listen(handle, Event::Hover, callback);
}

pub fn set_on_click(handle: i64, callback: f64) {
    enable_static_notifications(handle);
    let callback = Callback::new(callback);
    CLICK_CB.with_borrow_mut(|callbacks| callbacks.insert(handle, callback));
    install_subclass(handle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_registration_replaces_the_previous_callback() {
        let handle = i64::MAX - 6614;
        let registered = || CLICK_CB.with_borrow(|callbacks| callbacks.len());
        let before = registered();
        set_on_click(handle, 1.25);
        set_on_click(handle, 2.5);
        assert_eq!(registered(), before + 1);
    }
}

// Wheel and pointer lock are not wired on this platform yet: the callbacks are kept but never
// called, and the pointer cannot be locked (`lock_pointer` gives false).

pub fn set_on_wheel(handle: i64, callback: f64) {
    perry_ui::pointer::listen(handle, perry_ui::pointer::Event::Wheel, callback);
}

pub fn lock_pointer(_handle: i64) -> bool {
    false
}

pub fn unlock_pointer() {}

pub fn set_on_pointer_delta(callback: f64) {
    perry_ui::pointer::set_on_delta(callback);
}

/// Not wired on this platform yet: the callback is kept but never called.
pub fn set_on_resize(handle: i64, callback: f64) {
    perry_ui::resize::listen(handle, callback);
}
