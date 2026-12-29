//! A toast is a layered popup near the bottom of the main window, or of the screen without one.

use crate::wide::to_wide;
use perry_ui::toast::{self, DURATION, FADE};
use std::cell::RefCell;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateRoundRectRgn, CreateSolidBrush, DT_CENTER, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW, EndPaint, FillRect, HBRUSH, HGDIOBJ,
    PAINTSTRUCT, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TRANSPARENT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const TOAST_WIDTH: i32 = 320;
const TOAST_HEIGHT: i32 = 56;
const TOAST_BOTTOM_MARGIN: i32 = 48;
const TICK_MS: u32 = 50;
const FADE_TICKS: u32 = FADE.as_millis() as u32 / TICK_MS;
const TICKS: u32 = DURATION.as_millis() as u32 / TICK_MS;
const TIMER_ID: usize = 6001;

/// Dark background colour (0x00BBGGRR COLORREF — no alpha, handled by LWA_ALPHA).
const BG_COLOR: u32 = 0x00_22_22_22;
/// Corner radius for the rounded clip region.
const CORNER_RADIUS: i32 = 14;

struct Shown {
    message: String,
    /// Since it is on the screen.
    ticks: u32,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

pub fn show(message: String) {
    toast::show(message, present);
}

static CLASS_INIT: std::sync::Once = std::sync::Once::new();

fn ensure_class_registered() {
    CLASS_INIT.call_once(|| unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let class_name = to_wide("PerryToastClass");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(toast_wnd_proc),
            hInstance: HINSTANCE::from(hinstance),
            // NULL background brush — we fill in WM_ERASEBKGND / WM_PAINT.
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        // RegisterClassExW returns 0 on failure (e.g. already registered) — ignore.
        RegisterClassExW(&wc);
    });
}

fn present(message: &str) -> bool {
    unsafe {
        ensure_class_registered();

        // Position: bottom-center of the main app window, or near the bottom
        // of the primary monitor if no app window exists yet.
        let (x, y) = if let Some(main_hwnd) = crate::app::get_main_hwnd() {
            let mut rect = RECT::default();
            let _ = GetWindowRect(main_hwnd, &mut rect);
            let cx = rect.left + (rect.right - rect.left - TOAST_WIDTH) / 2;
            let cy = rect.bottom - TOAST_HEIGHT - TOAST_BOTTOM_MARGIN;
            (cx, cy)
        } else {
            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            (
                (screen_w - TOAST_WIDTH) / 2,
                screen_h - TOAST_HEIGHT - TOAST_BOTTOM_MARGIN,
            )
        };

        let hinstance = GetModuleHandleW(None).unwrap();
        let class_name = to_wide("PerryToastClass");

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(std::ptr::null()),
            WS_POPUP,
            x,
            y,
            TOAST_WIDTH,
            TOAST_HEIGHT,
            None,
            None,
            Some(HINSTANCE::from(hinstance)),
            None,
        ) else {
            // The next one can still show.
            toast::finished();
            return true;
        };

        // Clip the window to a rounded rectangle.
        let rgn = CreateRoundRectRgn(
            0,
            0,
            TOAST_WIDTH,
            TOAST_HEIGHT,
            CORNER_RADIUS,
            CORNER_RADIUS,
        );
        if !rgn.is_invalid() {
            SetWindowRgn(hwnd, Some(rgn), false);
            // SetWindowRgn takes ownership of the region — don't DeleteObject(rgn).
        }

        // Start fully transparent; the timer fades it in.
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA).ok();

        // Store state before ShowWindow so WM_PAINT has a message to draw.
        SHOWN.set(Some(Shown {
            message: message.to_owned(),
            ticks: 0,
        }));

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(hwnd);

        let _ = SetTimer(Some(hwnd), TIMER_ID, TICK_MS, None);
    }
    true
}

/// How opaque a toast is, up to 255.
fn alpha(ticks: u32) -> u8 {
    let fading = ticks.min(TICKS.saturating_sub(ticks)).min(FADE_TICKS);
    (fading * 255 / FADE_TICKS) as u8
}

fn tick(hwnd: HWND) {
    let Some(ticks) = SHOWN.with_borrow_mut(|shown| {
        let shown = shown.as_mut()?;
        shown.ticks += 1;
        Some(shown.ticks)
    }) else {
        return;
    };
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha(ticks), LWA_ALPHA);
    }
    if ticks >= TICKS {
        SHOWN.take();
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        toast::finished();
    }
}

/// Draw the dark background and centered white message text.
unsafe fn paint_toast(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);

    // Fill the dark background.
    let bg_brush = CreateSolidBrush(COLORREF(BG_COLOR));
    let mut client_rect = RECT::default();
    GetClientRect(hwnd, &mut client_rect).ok();
    FillRect(hdc, &client_rect, bg_brush);
    let _ = DeleteObject(bg_brush.into());

    // Draw white text, centered.
    let mut wide: Vec<u16> = SHOWN.with_borrow(|shown| {
        let message = shown.as_ref().map_or("", |toast| &toast.message);
        message.encode_utf16().collect()
    });
    if !wide.is_empty() {
        SetTextColor(hdc, COLORREF(0x00_FF_FF_FF));
        SetBkMode(hdc, TRANSPARENT);

        let font_family = to_wide("Segoe UI");
        let scaled_size = (14.0 * crate::app::get_dpi_scale()) as i32;
        let hfont = CreateFontW(
            -scaled_size,
            0,
            0,
            0,
            400, // FW_NORMAL
            0,
            0,
            0,
            windows::Win32::Graphics::Gdi::FONT_CHARSET(0),
            windows::Win32::Graphics::Gdi::FONT_OUTPUT_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_CLIP_PRECISION(0),
            windows::Win32::Graphics::Gdi::FONT_QUALITY(0),
            0,
            windows::core::PCWSTR(font_family.as_ptr()),
        );
        let old_font: HGDIOBJ = if !hfont.is_invalid() {
            SelectObject(hdc, hfont.into())
        } else {
            HGDIOBJ::default()
        };

        let padding = (12.0 * crate::app::get_dpi_scale()) as i32;
        let mut text_rect = RECT {
            left: padding,
            top: 0,
            right: client_rect.right - padding,
            bottom: client_rect.bottom,
        };
        DrawTextW(
            hdc,
            &mut wide,
            &mut text_rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        if !old_font.is_invalid() {
            SelectObject(hdc, old_font);
        }
        if !hfont.is_invalid() {
            let _ = DeleteObject(hfont.into());
        }
    }

    let _ = EndPaint(hwnd, &ps);
}

/// WndProc for `"PerryToastClass"` windows.
unsafe extern "system" fn toast_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        x if x == WM_PAINT => {
            paint_toast(hwnd);
            LRESULT(0)
        }
        x if x == WM_ERASEBKGND => {
            // Handled in WM_PAINT — tell Windows we erased.
            LRESULT(1)
        }
        x if x == WM_TIMER => {
            if wparam.0 == TIMER_ID {
                tick(hwnd);
            }
            LRESULT(0)
        }
        x if x == WM_DESTROY => {
            // Kill the timer defensively in case DestroyWindow is called
            // externally (e.g. app shutdown before the fade completes).
            let _ = KillTimer(Some(hwnd), TIMER_ID);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_fades_in_and_out() {
        let at = [0, 1, FADE_TICKS, TICKS - FADE_TICKS, TICKS - 1, TICKS];
        assert_eq!(at.map(alpha), [0, 51, 255, 255, 51, 0]);
    }
}
