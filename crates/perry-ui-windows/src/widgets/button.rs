//! Button widget — Win32 BUTTON control (BS_PUSHBUTTON)

use std::cell::RefCell;
use std::collections::HashMap;

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::*;
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Gdi::{
    DrawTextW, FillRect, InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_CALCRECT,
    DT_SINGLELINE, DT_VCENTER, HDC, HGDIOBJ, TRANSPARENT,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::*;

use super::{alloc_control_id, register_widget, WidgetKind};

unsafe extern "C" {
    fn js_closure_call0(closure: *const u8, this: perry_ffi::JsThis) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
}

use perry_ffi::copy_string_from_raw as str_from_header;

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[derive(Clone)]
struct ButtonContent {
    title: String,
    image: Option<String>,
    position: i64,
}

impl ButtonContent {
    fn new(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            image: None,
            // NSImageLeading, matching the macOS default after set_image.
            position: 7,
        }
    }
}

thread_local! {
    // Map from widget handle -> callback pointer
    static BUTTON_CALLBACKS: RefCell<HashMap<i64, *const u8>> = RefCell::new(HashMap::new());
    // Separate title/icon state lets image-position changes preserve both.
    static BUTTON_CONTENT: RefCell<HashMap<i64, ButtonContent>> = RefCell::new(HashMap::new());
    // Map from widget handle -> text COLORREF
    static BUTTON_TEXT_COLORS: RefCell<HashMap<i64, u32>> = RefCell::new(HashMap::new());
    // Map from widget handle -> horizontal DrawText alignment (DT_LEFT 0,
    // DT_CENTER 1, DT_RIGHT 2); absent = centred.
    static BUTTON_ALIGN: RefCell<HashMap<i64, u32>> = RefCell::new(HashMap::new());
    // Map from button HWND -> widget handle (for WM_DRAWITEM lookup)
    #[cfg(target_os = "windows")]
    static BTN_HWND_TO_HANDLE: RefCell<HashMap<isize, i64>> = RefCell::new(HashMap::new());
}

pub(crate) fn scan_windows_button_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    BUTTON_CALLBACKS.with(|callbacks| {
        for callback in callbacks.borrow_mut().values_mut() {
            visitor.visit_raw_const_ptr_slot(callback);
        }
    });
}

/// Create a Button. Returns widget handle.
pub fn create(label_ptr: *const u8, on_press: f64) -> i64 {
    let label = unsafe { str_from_header(label_ptr) };
    let callback_ptr = unsafe { js_nanbox_get_pointer(on_press) } as *const u8;
    let control_id = alloc_control_id();

    #[cfg(target_os = "windows")]
    {
        let wide = to_wide(&label);
        let class_name = to_wide("BUTTON");
        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap();
            // Use owner-draw for all buttons so we control rendering (no 3D borders)
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::PCWSTR(class_name.as_ptr()),
                windows::core::PCWSTR(wide.as_ptr()),
                WINDOW_STYLE(BS_OWNERDRAW as u32 | WS_CHILD.0 | WS_VISIBLE.0 | WS_TABSTOP.0),
                0,
                0,
                100,
                34,
                Some(super::get_parking_hwnd()),
                Some(HMENU(control_id as *mut _)),
                Some(HINSTANCE::from(hinstance)),
                None,
            )
            .unwrap();

            let handle = register_widget(hwnd, WidgetKind::Button, control_id);
            // Same face as Text (Segoe UI). Without it the owner-drawn label
            // uses the dialog font, which looks foreign next to Text and lacks
            // glyphs such as "‹".
            let font = super::text::create_font_with_family_pub(14, 400, "Segoe UI");
            if !font.is_invalid() {
                SendMessageW(
                    hwnd,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(0)),
                );
            }
            BTN_HWND_TO_HANDLE.with(|m| m.borrow_mut().insert(hwnd.0 as isize, handle));
            BUTTON_CALLBACKS.with(|cb| {
                cb.borrow_mut().insert(handle, callback_ptr);
            });
            BUTTON_CONTENT.with(|content| {
                content
                    .borrow_mut()
                    .insert(handle, ButtonContent::new(&label));
            });
            #[cfg(feature = "geisterhand")]
            {
                unsafe extern "C" {
                    fn perry_geisterhand_register(h: i64, wt: u8, ck: u8, cb: f64, lbl: *const u8);
                }
                unsafe {
                    perry_geisterhand_register(handle, 0, 0, on_press, label_ptr);
                }
            }
            handle
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = label;
        let handle = register_widget(0, WidgetKind::Button, control_id);
        BUTTON_CALLBACKS.with(|cb| {
            cb.borrow_mut().insert(handle, callback_ptr);
        });
        BUTTON_CONTENT.with(|content| {
            content
                .borrow_mut()
                .insert(handle, ButtonContent::new(label));
        });
        #[cfg(feature = "geisterhand")]
        {
            unsafe extern "C" {
                fn perry_geisterhand_register(h: i64, wt: u8, ck: u8, cb: f64, lbl: *const u8);
            }
            unsafe {
                perry_geisterhand_register(handle, 0, 0, on_press, label_ptr);
            }
        }
        handle
    }
}

/// Handle button click (BN_CLICKED).
pub fn handle_click(handle: i64) {
    // Extract the callback pointer first, then drop the borrow before calling it.
    // The closure may create new buttons (borrowing BUTTON_CALLBACKS mutably).
    let ptr = BUTTON_CALLBACKS.with(|cb| {
        let callbacks = cb.borrow();
        callbacks.get(&handle).copied()
    });
    if let Some(ptr) = ptr {
        unsafe { js_closure_call0(ptr, perry_ffi::JsThis::UNDEFINED) };
    }
}

/// Set whether a Button has a visible border.
/// When bordered=false, switches to owner-draw mode so we fully control
/// rendering (BS_FLAT still shows borders on Windows).
pub fn set_bordered(handle: i64, bordered: bool) {
    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            unsafe {
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                let new_style = if bordered {
                    (style & !0x0F) | BS_PUSHBUTTON as u32
                } else {
                    // Switch to owner-draw so we fully control rendering (no border)
                    (style & !0x0F) | BS_OWNERDRAW as u32
                };
                SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);
                if !bordered {
                    BTN_HWND_TO_HANDLE.with(|m| m.borrow_mut().insert(hwnd.0 as isize, handle));
                }
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, bordered);
    }
}

fn join_button_parts(first: &str, second: &str, separator: &str) -> String {
    match (first.is_empty(), second.is_empty()) {
        (true, true) => String::new(),
        (true, false) => second.to_owned(),
        (false, true) => first.to_owned(),
        (false, false) => format!("{first}{separator}{second}"),
    }
}

fn composed_button_text(content: &ButtonContent) -> String {
    let image = content.image.as_deref().unwrap_or("");
    match content.position {
        0 => content.title.clone(),                             // NSNoImage
        1 => image.to_owned(),                                  // NSImageOnly
        2 | 7 => join_button_parts(image, &content.title, " "), // left / leading
        3 | 8 => join_button_parts(&content.title, image, " "), // right / trailing
        4 => join_button_parts(&content.title, image, "\n"),    // below
        5 => join_button_parts(image, &content.title, "\n"),    // above
        6 => join_button_parts(image, &content.title, ""),      // overlaps fallback
        _ => join_button_parts(image, &content.title, " "),
    }
}

#[cfg(target_os = "windows")]
fn update_button_content(handle: i64) {
    let Some((text, position)) = BUTTON_CONTENT.with(|content| {
        content
            .borrow()
            .get(&handle)
            .map(|content| (composed_button_text(content), content.position))
    }) else {
        return;
    };
    let Some(hwnd) = super::get_hwnd(handle) else {
        return;
    };
    let wide = to_wide(&text);
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let style = if matches!(position, 4 | 5) {
            style | BS_MULTILINE as u32
        } else {
            style & !(BS_MULTILINE as u32)
        };
        SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        let _ = SetWindowTextW(hwnd, windows::core::PCWSTR(wide.as_ptr()));
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

/// Set the title text of a Button.
pub fn set_title(handle: i64, title_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };
    BUTTON_CONTENT.with(|content| {
        let mut content = content.borrow_mut();
        content
            .entry(handle)
            .or_insert_with(|| ButtonContent::new(""))
            .title = title.to_owned();
    });

    #[cfg(target_os = "windows")]
    {
        update_button_content(handle);
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, title);
    }
}

fn symbol_fallback(name: &str) -> &str {
    // Use non-emoji Unicode glyphs that respect SetTextColor on Windows.
    // Emoji glyphs (U+1Fxxx) use color fonts and IGNORE SetTextColor.
    match name {
        // Activity bar & common UI icons — use Segoe UI Symbol / basic Unicode
        "doc.on.doc" | "doc.on.doc.fill" => "\u{25A1}\u{25A0}", // □■ (files)
        "magnifyingglass" => "\u{2315}",                        // ⌕ (search)
        "arrow.triangle.branch" => "\u{2387}",                  // ⎇ (git branch)
        "arrow.triangle.2.circlepath" => "\u{21BB}",            // ↻ (sync)
        "sparkles" => "\u{2606}",                               // ☆ (AI)
        "terminal" => ">_",                                     // terminal prompt
        "ladybug" | "ladybug.fill" => "\u{25C8}",               // ◈ (debug)
        "puzzlepiece.extension" | "puzzlepiece.extension.fill" => "\u{29C9}", // ⧉ (extensions)
        "gearshape" | "gearshape.fill" | "gear" => "\u{2699}",  // ⚙
        "gearshape.2" => "\u{2699}",                            // ⚙
        "folder" | "folder.fill" => "\u{25B7}",                 // ▷ (folder)
        "doc.text" | "doc.text.fill" | "doc.plaintext" => "\u{25A1}", // □ (doc)
        "doc" => "\u{25A1}",                                    // □
        "doc.badge.plus" => "+\u{25A1}",                        // new file
        "folder.badge.plus" => "+\u{25B7}",                     // new folder
        "xmark" => "\u{2715}",                                  // ✕
        "circle.fill" => "\u{25CF}",                            // ●
        "chevron.right" => "\u{203A}",                          // ›
        "chevron.down" => "\u{2304}",                           // ⌄
        "chevron.left.forwardslash.chevron.right" => "</>",     // code
        "sidebar.left" | "sidebar.leading" => "\u{2261}",       // ≡
        "plus" => "+",
        "ellipsis" => "\u{22EF}", // ⋯
        // File type icons
        "swift" => "TS",            // TypeScript (maps from swift)
        "curlybraces" => "{}",      // JSON
        "paintbrush" => "\u{2338}", // ⌸ (CSS)
        // Debug icons
        "play.fill" => "\u{25B6}",                          // ▶
        "pause.fill" => "\u{2016}",                         // ‖ (pause)
        "stop.fill" => "\u{25A0}",                          // ■
        "arrow.right" => "\u{2192}",                        // → (step over)
        "arrow.down.right" => "\u{2198}",                   // ↘ (step into)
        "arrow.up.left" => "\u{2196}",                      // ↖ (step out)
        "arrow.up.left.and.arrow.down.right" => "\u{2922}", // ⤢ (maximize)
        "arrow.down.right.and.arrow.up.left" => "\u{2925}", // ⤥ (collapse)
        _ => name,
    }
}

/// Set button image by SF Symbol name. On Windows, maps known names to Unicode/text fallbacks.
pub fn set_image(handle: i64, name_ptr: *const u8) {
    let name = unsafe { str_from_header(name_ptr) };
    let fallback = symbol_fallback(&name);
    BUTTON_CONTENT.with(|content| {
        content
            .borrow_mut()
            .entry(handle)
            .or_insert_with(|| ButtonContent::new(""))
            .image = Some(fallback.to_owned());
    });

    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            // Set font to "Segoe UI Symbol" so Unicode glyphs render at the correct
            // size. The default "Segoe UI" doesn't contain these symbols and Win32
            // falls back to a tiny glyph from another font.
            let font =
                crate::widgets::text::create_font_with_family_pub(20, 400, "Segoe UI Symbol");
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
            }
            update_button_content(handle);
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (handle, fallback);
    }
}

/// Set the image position of a button.
///
/// Values mirror NSImagePosition:
/// 0=none, 1=image-only, 2=left, 3=right, 4=below, 5=above,
/// 6=overlaps, 7=leading, 8=trailing.
pub fn set_image_position(handle: i64, position: i64) {
    BUTTON_CONTENT.with(|content| {
        content
            .borrow_mut()
            .entry(handle)
            .or_insert_with(|| ButtonContent::new(""))
            .position = position;
    });

    #[cfg(target_os = "windows")]
    {
        update_button_content(handle);
    }
}

/// Set the text color of a button. Switches to owner-draw mode.
pub fn set_text_color(handle: i64, r: f64, g: f64, b: f64, _a: f64) {
    let r_byte = (r * 255.0).round().min(255.0).max(0.0) as u32;
    let g_byte = (g * 255.0).round().min(255.0).max(0.0) as u32;
    let b_byte = (b * 255.0).round().min(255.0).max(0.0) as u32;
    let color = r_byte | (g_byte << 8) | (b_byte << 16);

    BUTTON_TEXT_COLORS.with(|c| c.borrow_mut().insert(handle, color));

    #[cfg(target_os = "windows")]
    {
        if let Some(hwnd) = super::get_hwnd(handle) {
            BTN_HWND_TO_HANDLE.with(|m| m.borrow_mut().insert(hwnd.0 as isize, handle));
            unsafe {
                // Switch to owner-draw so we control text rendering
                let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                let new_style = (style & !0x0F) | BS_OWNERDRAW as u32;
                SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
        }
    }
}

/// `textSetTextAlignment` on a Button (0 left, 1 right, 2 centre, as for
/// Text). Buttons are owner-drawn, so this is a drawing flag, not a style bit
/// (the STATIC alignment bits Text uses would change the BUTTON's type).
/// Returns false when `handle` is not a button.
pub fn set_alignment(handle: i64, alignment: i64) -> bool {
    let is_button = BUTTON_CONTENT.with(|c| c.borrow().contains_key(&handle))
        || BUTTON_CALLBACKS.with(|c| c.borrow().contains_key(&handle));
    if !is_button {
        return false;
    }
    let flag = match alignment {
        1 => 2, // DT_RIGHT
        2 => 1, // DT_CENTER
        _ => 0, // DT_LEFT
    };
    BUTTON_ALIGN.with(|a| a.borrow_mut().insert(handle, flag));
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = super::get_hwnd(handle) {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, true);
        }
    }
    true
}

#[cfg(target_os = "windows")]
thread_local! {
    /// Horizontal alignment for the button being drawn (see `handle_draw_item`).
    static DRAW_ALIGN: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

#[cfg(target_os = "windows")]
unsafe fn draw_centered_text(hdc: HDC, rect: RECT, text: &str) {
    if text.is_empty() {
        return;
    }
    let align = windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(DRAW_ALIGN.with(|a| a.get()));
    let mut wide = to_wide(text);
    let text_len = wide.len().saturating_sub(1);
    if text.contains('\n') {
        let mut measured = RECT {
            left: 0,
            top: 0,
            right: rect.right - rect.left,
            bottom: rect.bottom - rect.top,
        };
        DrawTextW(
            hdc,
            &mut wide[..text_len],
            &mut measured,
            align | DT_CALCRECT,
        );
        let block_height = measured.bottom - measured.top;
        let mut text_rect = rect;
        text_rect.top += ((rect.bottom - rect.top - block_height) / 2).max(0);
        DrawTextW(hdc, &mut wide[..text_len], &mut text_rect, align);
    } else {
        let mut text_rect = rect;
        DrawTextW(
            hdc,
            &mut wide[..text_len],
            &mut text_rect,
            align | DT_VCENTER | DT_SINGLELINE,
        );
    }
}

/// Handle WM_DRAWITEM for owner-draw buttons. Returns true if handled.
#[cfg(target_os = "windows")]
pub fn handle_draw_item(lparam: LPARAM) -> bool {
    let dis = unsafe { &*(lparam.0 as *const windows::Win32::UI::Controls::DRAWITEMSTRUCT) };
    let btn_hwnd_val = dis.hwndItem.0 as isize;

    let handle = BTN_HWND_TO_HANDLE.with(|m| m.borrow().get(&btn_hwnd_val).copied());
    let handle = match handle {
        Some(h) => h,
        None => return false,
    };

    let text_color = BUTTON_TEXT_COLORS.with(|c| c.borrow().get(&handle).copied());
    let text_color = text_color
        .map(COLORREF)
        .unwrap_or_else(crate::theme::text_color);

    unsafe {
        let hdc = dis.hDC;
        let rect = dis.rcItem;

        // Fill background with own color or transparent parent color
        let bg_color = super::get_hwnd_bg_color(dis.hwndItem)
            .or_else(|| super::find_ancestor_hwnd_bg_color(dis.hwndItem));
        let has_own_bg = super::get_hwnd_bg_color(dis.hwndItem).is_some();

        if let Some(color) = bg_color {
            let brush = windows::Win32::Graphics::Gdi::CreateSolidBrush(COLORREF(color));
            if has_own_bg {
                // Button has its own bg color — draw rounded rect
                let rgn = windows::Win32::Graphics::Gdi::CreateRoundRectRgn(
                    rect.left,
                    rect.top,
                    rect.right + 1,
                    rect.bottom + 1,
                    8,
                    8,
                );
                windows::Win32::Graphics::Gdi::FillRgn(hdc, rgn, brush);
                let _ = windows::Win32::Graphics::Gdi::DeleteObject(rgn.into());
            } else {
                FillRect(hdc, &rect, brush);
            }
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(brush.into());
        } else if crate::theme::is_dark_mode() {
            FillRect(hdc, &rect, crate::theme::control_brush());
        }

        // Draw text and text-backed image using the requested image position.
        SetTextColor(hdc, text_color);
        SetBkMode(hdc, TRANSPARENT);

        let hfont = windows::Win32::Graphics::Gdi::HFONT(
            SendMessageW(dis.hwndItem, WM_GETFONT, Some(WPARAM(0)), Some(LPARAM(0))).0 as *mut _,
        );
        let old_font = if !hfont.is_invalid() {
            SelectObject(hdc, hfont.into())
        } else {
            HGDIOBJ::default()
        };

        DRAW_ALIGN
            .with(|a| a.set(BUTTON_ALIGN.with(|m| m.borrow().get(&handle).copied().unwrap_or(1))));
        let content = BUTTON_CONTENT.with(|content| content.borrow().get(&handle).cloned());
        if let Some(content) = content {
            if content.position == 6 {
                if let Some(image) = content.image.as_deref() {
                    draw_centered_text(hdc, rect, image);
                }
                draw_centered_text(hdc, rect, &content.title);
            } else {
                draw_centered_text(hdc, rect, &composed_button_text(&content));
            }
        } else {
            let text_len = GetWindowTextLengthW(dis.hwndItem);
            if text_len > 0 {
                let mut buf = vec![0u16; (text_len + 1) as usize];
                GetWindowTextW(dis.hwndItem, &mut buf);
                let text = String::from_utf16_lossy(&buf[..text_len as usize]);
                draw_centered_text(hdc, rect, &text);
            }
        }

        if !old_font.is_invalid() {
            SelectObject(hdc, old_font);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(position: i64) -> ButtonContent {
        ButtonContent {
            title: "Run".to_owned(),
            image: Some("▶".to_owned()),
            position,
        }
    }

    #[test]
    fn image_position_composes_text_backed_button_content() {
        assert_eq!(composed_button_text(&content(0)), "Run");
        assert_eq!(composed_button_text(&content(1)), "▶");
        assert_eq!(composed_button_text(&content(2)), "▶ Run");
        assert_eq!(composed_button_text(&content(3)), "Run ▶");
        assert_eq!(composed_button_text(&content(4)), "Run\n▶");
        assert_eq!(composed_button_text(&content(5)), "▶\nRun");
        assert_eq!(composed_button_text(&content(7)), "▶ Run");
        assert_eq!(composed_button_text(&content(8)), "Run ▶");
    }

    #[test]
    fn image_position_does_not_add_spacing_for_missing_parts() {
        let image_only = ButtonContent {
            title: String::new(),
            image: Some("▶".to_owned()),
            position: 7,
        };
        let title_only = ButtonContent {
            title: "Run".to_owned(),
            image: None,
            position: 7,
        };
        assert_eq!(composed_button_text(&image_only), "▶");
        assert_eq!(composed_button_text(&title_only), "Run");
    }
}
