//! A rich tooltip is a popup window around the content: the tooltip control of Win32 only takes
//! text.

use crate::wide::to_wide;
use perry_ui::tooltip::{self, Rect};
use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, COLOR_WINDOW, HBRUSH, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{WM_MOUSEHOVER, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

const SUBCLASS_ID: usize = 0x72_74_69_70; // "rtip"
const PADDING: i32 = 8;

struct Shown {
    widget: i64,
    content: HWND,
    popup: HWND,
}

impl Drop for Shown {
    fn drop(&mut self) {
        unsafe {
            // Destroying the popup would destroy the content with it.
            let _ = SetParent(self.content, Some(super::get_parking_hwnd()));
            let _ = DestroyWindow(self.popup);
        }
    }
}

thread_local! {
    /// There is one pointer, so one tooltip.
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

pub fn watch(widget: i64, first: bool) {
    if let Some(hwnd) = super::get_hwnd(widget).filter(|_| first) {
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(follow_pointer), SUBCLASS_ID, widget as usize);
        }
    }
}

unsafe extern "system" fn follow_pointer(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    widget: usize,
) -> LRESULT {
    let widget = widget as i64;
    match msg {
        WM_MOUSEMOVE => {
            if let Some(tip) = tooltip::get(widget) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_HOVER | TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: tip.delay.as_millis() as u32,
                };
                let _ = TrackMouseEvent(&mut track);
            }
        }
        WM_MOUSEHOVER => show(widget, hwnd),
        WM_MOUSELEAVE => {
            let gone = SHOWN.with_borrow_mut(|shown| shown.take_if(|tip| tip.widget == widget));
            drop(gone);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

fn rect(r: RECT) -> Rect {
    Rect {
        x: r.left.into(),
        y: r.top.into(),
        width: (r.right - r.left).into(),
        height: (r.bottom - r.top).into(),
    }
}

fn show(widget: i64, trigger: HWND) {
    let content = tooltip::get(widget).and_then(|tip| super::get_hwnd(tip.content));
    // The pointer can rest again without leaving first.
    let same = |tip: &Shown| tip.widget == widget && Some(tip.content) == content;
    if SHOWN.with_borrow(|shown| shown.as_ref().is_some_and(same)) {
        return;
    }
    drop(SHOWN.take());
    let Some(content) = content else {
        return;
    };
    unsafe {
        let mut trigger_rect = RECT::default();
        let _ = GetWindowRect(trigger, &mut trigger_rect);
        let mut content_rect = RECT::default();
        let _ = GetWindowRect(content, &mut content_rect);
        let width = (content_rect.right - content_rect.left).max(160);
        let height = (content_rect.bottom - content_rect.top).max(60);
        let (popup_width, popup_height) = (width + 2 * PADDING, height + 2 * PADDING);

        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(
            MonitorFromWindow(trigger, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        );
        let (x, y) = tooltip::place(
            rect(trigger_rect),
            popup_width.into(),
            popup_height.into(),
            rect(monitor.rcWork),
        );

        let hinstance = GetModuleHandleW(None).unwrap();
        unsafe extern "system" fn popup_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        let class_name = to_wide("PerryRichTooltip");
        // It fails without harm once the class is there.
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(popup_proc),
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        });
        let Ok(popup) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            WS_POPUP | WS_BORDER,
            x as i32,
            y as i32,
            popup_width,
            popup_height,
            None,
            None,
            Some(HINSTANCE::from(hinstance)),
            None,
        ) else {
            return;
        };
        let _ = SetParent(content, Some(popup));
        let _ = SetWindowPos(
            content,
            None,
            PADDING,
            PADDING,
            width,
            height,
            SWP_NOACTIVATE,
        );
        let _ = ShowWindow(popup, SW_SHOWNOACTIVATE);
        let tip = Shown {
            widget,
            content,
            popup,
        };
        let before = SHOWN.replace(Some(tip));
        drop(before);
    }
}
