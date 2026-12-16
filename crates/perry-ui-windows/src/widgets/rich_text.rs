//! Rich text editor — Win32 RichEdit control (`MSFTEDIT_CLASS` =
//! `RichEdit50W`). Bold / italic / underline applied to the current
//! selection via `EM_SETCHARFORMAT` + `CHARFORMAT2W`.
//!
//! HTML round-trip is a v1 placeholder: RichEdit's native serialised
//! format is RTF (via `EM_STREAMIN` / `EM_STREAMOUT`), not HTML, so a
//! proper round-trip would need an RTF↔HTML converter. For v1
//! `setHtml` strips tags and inserts the result as plain text;
//! `getHtml` wraps the plain text in `<p>...</p>` with HTML escaping.
//! Tracked as a #478 follow-up.

use crate::wide::{to_wide, window_text};
use perry_ui::js;
use std::sync::OnceLock;

use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{action, alloc_control_id, register_widget, WidgetKind};

use perry_ffi::copy_string_from_raw as str_from_header;

const EM_SETCHARFORMAT: u32 = 0x0444;
const EM_SETEVENTMASK: u32 = 0x0445;
const ENM_CHANGE: isize = 0x0001;
const SCF_SELECTION: u32 = 0x0001;
const CFM_BOLD: u32 = 0x0001;
const CFM_ITALIC: u32 = 0x0002;
const CFM_UNDERLINE: u32 = 0x0004;
const CFE_BOLD: u32 = CFM_BOLD;
const CFE_ITALIC: u32 = CFM_ITALIC;
const CFE_UNDERLINE: u32 = CFM_UNDERLINE;
const ES_MULTILINE: u32 = 0x0004;
const ES_AUTOVSCROLL: u32 = 0x0040;
const ES_WANTRETURN: u32 = 0x1000;

#[repr(C)]
#[derive(Default)]
struct CharFormat2W {
    cb_size: u32,
    dw_mask: u32,
    dw_effects: u32,
    y_height: i32,
    y_offset: i32,
    cr_text_color: u32,
    b_char_set: u8,
    b_pitch_and_family: u8,
    sz_face_name: [u16; 32],
    w_weight: u16,
    s_spacing: i16,
    cr_back_color: u32,
    lcid: u32,
    dw_reserved: u32,
    s_style: i16,
    w_kerning: u16,
    b_underline_type: u8,
    b_animation: u8,
    b_rev_author: u8,
    b_underline_color: u8,
}

fn ensure_richedit_loaded() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let dll = to_wide("Msftedit.dll");
        unsafe {
            let _ = LoadLibraryW(windows::core::PCWSTR(dll.as_ptr()));
        }
    });
}

pub fn create(width: f64, height: f64, on_change: f64) -> i64 {
    let control_id = alloc_control_id();

    ensure_richedit_loaded();
    // MSFTEDIT_CLASS = "RichEdit50W" (the post-1.0 RichEdit class).
    let class_name = to_wide("RichEdit50W");
    let style = WINDOW_STYLE(
        ES_MULTILINE
            | ES_AUTOVSCROLL
            | ES_WANTRETURN
            | WS_CHILD.0
            | WS_VISIBLE.0
            | WS_TABSTOP.0
            | WS_VSCROLL.0
            | WS_BORDER.0,
    );
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::PCWSTR(class_name.as_ptr()),
            windows::core::PCWSTR(std::ptr::null()),
            style,
            0,
            0,
            width.max(40.0) as i32,
            height.max(40.0) as i32,
            Some(super::get_parking_hwnd()),
            Some(HMENU(control_id as *mut _)),
            Some(HINSTANCE::from(hinstance)),
            None,
        );
        let Ok(hwnd) = hwnd else {
            return register_widget(HWND(std::ptr::null_mut()), WidgetKind::RichText, control_id);
        };
        let handle = register_widget(hwnd, WidgetKind::RichText, control_id);
        // Without it the control does not report the edits of the user.
        SendMessageW(hwnd, EM_SETEVENTMASK, None, Some(LPARAM(ENM_CHANGE)));
        action::set(handle, on_change);
        handle
    }
}

/// Set the text, without calling `onChange`.
pub fn set_string(handle: i64, text_ptr: *const u8) {
    set_text(handle, &unsafe { str_from_header(text_ptr) });
}

fn set_text(handle: i64, text: &str) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        let wide = to_wide(text);
        action::quietly(|| unsafe {
            SetWindowTextW(hwnd, windows::core::PCWSTR(wide.as_ptr())).ok();
        });
    }
}

pub fn get_string(handle: i64) -> f64 {
    js::optional_string(super::get_hwnd(handle).map(window_text).as_deref())
}

/// `set_html` v1 — strips tags and inserts as plain text. RichEdit's
/// native serialised format is RTF; HTML round-trip would need an
/// RTF↔HTML converter (tracked as a #478 follow-up).
pub fn set_html(handle: i64, html_ptr: *const u8) -> i64 {
    let html = unsafe { str_from_header(html_ptr) };
    if html.is_empty() {
        return 0;
    }
    let plain = strip_html_tags(&html);
    set_text(handle, &plain);
    if plain.is_empty() {
        0
    } else {
        1
    }
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

pub fn get_html(handle: i64) -> f64 {
    let html = super::get_hwnd(handle).map(|hwnd| {
        let escaped = window_text(hwnd)
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        format!("<p>{escaped}</p>")
    });
    js::optional_string(html.as_deref())
}

fn toggle_effect(handle: i64, mask: u32, effect: u32) {
    let Some(hwnd) = super::get_hwnd(handle) else {
        return;
    };
    unsafe {
        // First read current format on selection so we can probe whether
        // the effect is already on, then flip it.
        let mut probe = CharFormat2W::default();
        probe.cb_size = std::mem::size_of::<CharFormat2W>() as u32;
        probe.dw_mask = mask;
        // EM_GETCHARFORMAT = 0x043A
        SendMessageW(
            hwnd,
            0x043A,
            Some(WPARAM(SCF_SELECTION as usize)),
            Some(LPARAM(&mut probe as *mut _ as isize)),
        );
        let already_on = probe.dw_effects & effect != 0;
        let mut cf = CharFormat2W::default();
        cf.cb_size = std::mem::size_of::<CharFormat2W>() as u32;
        cf.dw_mask = mask;
        cf.dw_effects = if already_on { 0 } else { effect };
        SendMessageW(
            hwnd,
            EM_SETCHARFORMAT,
            Some(WPARAM(SCF_SELECTION as usize)),
            Some(LPARAM(&cf as *const _ as isize)),
        );
    }
}

pub fn toggle_bold(handle: i64) {
    action::quietly(|| toggle_effect(handle, CFM_BOLD, CFE_BOLD));
}

pub fn toggle_italic(handle: i64) {
    action::quietly(|| toggle_effect(handle, CFM_ITALIC, CFE_ITALIC));
}

pub fn toggle_underline(handle: i64) {
    action::quietly(|| toggle_effect(handle, CFM_UNDERLINE, CFE_UNDERLINE));
}

/// Handle EN_CHANGE: call `onChange` with the text.
pub fn handle_change(handle: i64) {
    if let Some(hwnd) = super::get_hwnd(handle) {
        action::call(handle, || js::string(&window_text(hwnd)));
    }
}
