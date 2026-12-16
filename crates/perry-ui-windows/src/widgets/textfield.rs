//! TextField widget — Win32 EDIT control (ES_AUTOHSCROLL)

use crate::wide::to_wide;
use std::cell::RefCell;
use std::collections::HashMap;

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::*;
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, InvalidateRect, SetBkColor, SetTextColor, HBRUSH, HDC,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(target_os = "windows")]
use windows::Win32::UI::Controls::*;
#[cfg(target_os = "windows")]
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{alloc_control_id, register_widget, WidgetKind};

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_nanbox_string(ptr: i64) -> f64;
}

use perry_ffi::copy_string_from_raw as str_from_header;

thread_local! {
    static TEXTFIELD_CALLBACKS: RefCell<HashMap<i64, *const u8>> = RefCell::new(HashMap::new());
    // Guard against re-entrant EN_CHANGE notifications during set_string_value
    static SUPPRESS_CHANGE: RefCell<bool> = RefCell::new(false);
    /// Background color (COLORREF) and brush per textfield handle
    #[cfg(target_os = "windows")]
    static TEXTFIELD_BG: RefCell<HashMap<i64, (u32, HBRUSH)>> = RefCell::new(HashMap::new());
    /// Foreground COLORREF per textfield handle.
    #[cfg(target_os = "windows")]
    static TEXTFIELD_FG: RefCell<HashMap<i64, u32>> = RefCell::new(HashMap::new());
    /// Translucent backgrounds ((r, g, b, a), a < 1): blended over the
    /// container's colour when the field is drawn, since an EDIT can't be
    /// transparent (alpha 0, "clear", painted black before).
    #[cfg(target_os = "windows")]
    static TEXTFIELD_BG_ALPHA: RefCell<HashMap<i64, (f64, f64, f64, f64)>> = RefCell::new(HashMap::new());
    /// Solid brushes for blended backgrounds, by COLORREF.
    #[cfg(target_os = "windows")]
    static BLEND_BRUSHES: RefCell<HashMap<u32, HBRUSH>> = RefCell::new(HashMap::new());
}

/// Create a TextField. Returns widget handle.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    let placeholder = unsafe { str_from_header(placeholder_ptr) };
    let callback_ptr = unsafe { js_nanbox_get_pointer(on_change) } as *const u8;
    let control_id = alloc_control_id();

    #[cfg(target_os = "windows")]
    {
        let class_name = to_wide("EDIT");
        let window_text = to_wide("");
        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR(window_text.as_ptr()),
                WINDOW_STYLE(
                    ES_AUTOHSCROLL as u32
                        | ES_LEFT as u32
                        | WS_CHILD.0
                        | WS_VISIBLE.0
                        | WS_TABSTOP.0
                        | WS_BORDER.0,
                ),
                0,
                0,
                200,
                30,
                Some(super::get_parking_hwnd()),
                Some(HMENU(control_id as *mut _)),
                Some(HINSTANCE::from(hinstance)),
                None,
            )
            .unwrap();

            // Set placeholder text (cue banner)
            if !placeholder.is_empty() {
                let wide = to_wide(&placeholder);
                SendMessageW(
                    hwnd,
                    EM_SETCUEBANNER,
                    Some(WPARAM(0)),
                    Some(LPARAM(wide.as_ptr() as isize)),
                );
            }

            let handle = register_widget(hwnd, WidgetKind::TextField, control_id);
            // Same face as Text instead of the dialog font (textfieldSetFontSize replaces it).
            let font = super::text::create_font_with_family_pub(14, 400, "Segoe UI");
            if !font.is_invalid() {
                SendMessageW(
                    hwnd,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(0)),
                );
            }
            TEXTFIELD_CALLBACKS.with(|cb| {
                cb.borrow_mut().insert(handle, callback_ptr);
            });
            #[cfg(feature = "geisterhand")]
            {
                unsafe extern "C" {
                    fn perry_geisterhand_register(h: i64, wt: u8, ck: u8, cb: f64, lbl: *const u8);
                    fn perry_geisterhand_store_hwnd(handle: i64, hwnd: usize);
                }
                unsafe {
                    perry_geisterhand_register(handle, 1, 1, on_change, placeholder_ptr);
                    perry_geisterhand_store_hwnd(handle, hwnd.0 as usize);
                }
            }
            handle
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = placeholder;
        let handle = register_widget(0, WidgetKind::TextField, control_id);
        TEXTFIELD_CALLBACKS.with(|cb| {
            cb.borrow_mut().insert(handle, callback_ptr);
        });
        #[cfg(feature = "geisterhand")]
        {
            unsafe extern "C" {
                fn perry_geisterhand_register(h: i64, wt: u8, ck: u8, cb: f64, lbl: *const u8);
            }
            unsafe {
                perry_geisterhand_register(handle, 1, 1, on_change, placeholder_ptr);
            }
        }
        handle
    }
}

/// Handle EN_CHANGE notification — read text and call the on_change callback.
pub fn handle_change(handle: i64) {
    let suppressed = SUPPRESS_CHANGE.with(|s| *s.borrow());
    if suppressed {
        return;
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            let text = unsafe {
                let len = GetWindowTextLengthW(hwnd);
                if len == 0 {
                    String::new()
                } else {
                    let mut buf = vec![0u16; (len + 1) as usize];
                    GetWindowTextW(hwnd, &mut buf);
                    String::from_utf16_lossy(&buf[..len as usize])
                }
            };

            let ptr = TEXTFIELD_CALLBACKS.with(|cb| {
                let callbacks = cb.borrow();
                callbacks.get(&handle).copied()
            });
            if let Some(ptr) = ptr {
                let bytes = text.as_bytes();
                let str_ptr =
                    perry_runtime::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
                let nanboxed = unsafe { js_nanbox_string(str_ptr as i64) };
                unsafe { js_closure_call1(ptr, perry_ffi::JsThis::UNDEFINED, nanboxed) };
            }
        }
    }
}

/// Focus a TextField (SetFocus).
pub fn focus(handle: i64) {
    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = handle;
    }
}

/// Set whether the text field is borderless.
pub fn set_borderless(handle: i64, borderless: f64) {
    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                if borderless > 0.5 {
                    let new_style = style & !(WS_BORDER.0);
                    SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);
                } else {
                    let new_style = style | WS_BORDER.0;
                    SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);
                }
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, borderless);
    }
}

/// Set the background color of the text field.
pub fn set_background_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    #[cfg(target_os = "windows")]
    {
        TEXTFIELD_BG_ALPHA.with(|m| {
            if a < 0.999 {
                m.borrow_mut().insert(handle, (r, g, b, a.max(0.0)));
            } else {
                m.borrow_mut().remove(&handle);
            }
        });
        let ri = (r * 255.0).round().min(255.0).max(0.0) as u32;
        let gi = (g * 255.0).round().min(255.0).max(0.0) as u32;
        let bi = (b * 255.0).round().min(255.0).max(0.0) as u32;
        let colorref = ri | (gi << 8) | (bi << 16);
        let brush = unsafe { CreateSolidBrush(COLORREF(colorref)) };
        TEXTFIELD_BG.with(|bg| {
            bg.borrow_mut().insert(handle, (colorref, brush));
        });
        if let Some(hwnd) = super::get_hwnd(handle) {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, r, g, b, a);
    }
}

/// Handle WM_CTLCOLOREDIT for TextField foreground/background styling.
///
/// Returns a brush when either color is customized. Returning a brush is
/// required even for a foreground-only override; otherwise the parent window's
/// default handler can overwrite the HDC text color before the EDIT is drawn.
#[cfg(target_os = "windows")]
pub fn handle_ctlcoloredit(hdc: HDC, child_hwnd: HWND) -> Option<isize> {
    let handle = super::find_handle_by_hwnd(child_hwnd);
    if handle <= 0 {
        return None;
    }

    let foreground = TEXTFIELD_FG.with(|fg| fg.borrow().get(&handle).copied());
    let background = TEXTFIELD_BG.with(|bg| bg.borrow().get(&handle).copied());
    if foreground.is_none() && background.is_none() {
        return None;
    }

    let translucent = TEXTFIELD_BG_ALPHA.with(|m| m.borrow().get(&handle).copied());
    let background = match translucent {
        Some((r, g, b, a)) => {
            let under = super::find_ancestor_hwnd_bg_color(child_hwnd)
                .unwrap_or(crate::theme::control_background_color().0);
            let mix = |c: f64, shift: u32| {
                let base = ((under >> shift) & 0xFF) as f64 / 255.0;
                ((c * a + base * (1.0 - a)) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u32
            };
            let color = mix(r, 0) | (mix(g, 8) << 8) | (mix(b, 16) << 16);
            let brush = BLEND_BRUSHES.with(|m| {
                *m.borrow_mut()
                    .entry(color)
                    .or_insert_with(|| unsafe { CreateSolidBrush(COLORREF(color)) })
            });
            Some((color, brush))
        }
        None => background,
    };
    let (background_color, brush) = background
        .map(|(color, brush)| (COLORREF(color), brush))
        .unwrap_or_else(|| {
            (
                crate::theme::control_background_color(),
                crate::theme::control_brush(),
            )
        });
    unsafe {
        SetBkColor(hdc, background_color);
        SetTextColor(
            hdc,
            foreground
                .map(COLORREF)
                .unwrap_or_else(crate::theme::text_color),
        );
    }
    Some(brush.0 as isize)
}

/// Set the font size of the text field.
pub fn set_font_size(handle: i64, size: f64) {
    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            let font = super::text::create_font_with_family_pub(size as i32, 400, "Segoe UI");
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, size);
    }
}

/// Set the foreground color of the TextField's EDIT control.
pub fn set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    #[cfg(target_os = "windows")]
    {
        let _ = a;
        let ri = (r * 255.0).round().clamp(0.0, 255.0) as u32;
        let gi = (g * 255.0).round().clamp(0.0, 255.0) as u32;
        let bi = (b * 255.0).round().clamp(0.0, 255.0) as u32;
        TEXTFIELD_FG.with(|fg| {
            fg.borrow_mut().insert(handle, ri | (gi << 8) | (bi << 16));
        });
        if let Some(hwnd) = super::get_hwnd(handle) {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, r, g, b, a);
    }
}

/// Not implemented: only Geisterhand can run it.
pub fn set_on_submit(_handle: i64, _callback: f64) {
    #[cfg(feature = "geisterhand")]
    super::register_for_tests(_handle, 1, 2, _callback);
}

/// Get the current text from a TextField. Returns a perry string pointer (i64).
pub fn get_string(handle: i64) -> i64 {
    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            let text = unsafe {
                let len = GetWindowTextLengthW(hwnd);
                if len == 0 {
                    return perry_runtime::string::js_string_from_bytes(b"".as_ptr(), 0) as i64;
                }
                let mut buf = vec![0u16; (len + 1) as usize];
                GetWindowTextW(hwnd, &mut buf);
                String::from_utf16_lossy(&buf[..len as usize])
            };
            let bytes = text.as_bytes();
            return perry_runtime::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
                as i64;
        }
    }
    0
}

/// Set the text value of a TextField programmatically.
pub fn set_string_value(handle: i64, text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) };
    set_string_str(handle, &text);
}

/// Set the text value from backend-neutral state binding code.
pub fn set_string_str(handle: i64, text: &str) {
    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            SUPPRESS_CHANGE.with(|s| *s.borrow_mut() = true);
            let wide = to_wide(text);
            unsafe {
                let _ = SetWindowTextW(hwnd, windows::core::PCWSTR(wide.as_ptr()));
            }
            SUPPRESS_CHANGE.with(|s| *s.borrow_mut() = false);
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, text);
    }
}
