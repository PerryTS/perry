//! Text at its alphabetic baseline.

use super::draw::colorref;
use crate::wide::to_wide;
use perry_ui::canvas::font::CanvasFont;
use perry_ui::canvas::path::Point;
use perry_ui::canvas::{centered_start, Color};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;

/// Draws `text` with its baseline at `origin`, its start or, when it is centered, its middle.
pub(super) unsafe fn draw(
    hdc: HDC,
    text: &str,
    font: &CanvasFont,
    fill: Color,
    (mut x, y): Point,
    centered: bool,
) {
    let native = native_font(hdc, font);
    let old = SelectObject(hdc, native.into());
    SetTextColor(hdc, colorref(fill));
    SetBkMode(hdc, TRANSPARENT);
    SetTextAlign(hdc, TA_BASELINE | TA_LEFT);
    let wide: Vec<u16> = text.encode_utf16().collect();
    if centered {
        let mut size = SIZE::default();
        let _ = GetTextExtentPoint32W(hdc, &wide, &mut size);
        x = centered_start(x, size.cx as f64);
    }
    let _ = TextOutW(hdc, x as i32, y as i32, &wide);
    SelectObject(hdc, old);
    let _ = DeleteObject(native.into());
}

/// The first family GDI has, generics mapped to Windows faces, else Segoe UI.
unsafe fn native_font(hdc: HDC, font: &CanvasFont) -> HFONT {
    let weight = (if font.bold { FW_BOLD } else { FW_NORMAL }).0 as i32;
    let create = |face: &str| {
        let wide = to_wide(face);
        CreateFontW(
            -(font.size.round() as i32), // negative: character height, the CSS font size
            0,
            0,
            0,
            weight,
            font.italic as u32,
            0,
            0,
            FONT_CHARSET(0),
            FONT_OUTPUT_PRECISION(0),
            FONT_CLIP_PRECISION(0),
            FONT_QUALITY(0),
            0,
            windows::core::PCWSTR(wide.as_ptr()),
        )
    };
    for family in &font.families {
        let (face, generic) = match family.to_ascii_lowercase().as_str() {
            "sans-serif" | "system-ui" => ("Segoe UI", true),
            "serif" => ("Times New Roman", true),
            "monospace" => ("Consolas", true),
            _ => (family.as_str(), false),
        };
        let hfont = create(face);
        if generic {
            return hfont;
        }
        // GDI substitutes a missing face; the selected face names the one it used.
        let old = SelectObject(hdc, hfont.into());
        let mut name = [0u16; 32];
        GetTextFaceW(hdc, Some(&mut name));
        SelectObject(hdc, old);
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        if String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case(face) {
            return hfont;
        }
        let _ = DeleteObject(hfont.into());
    }
    create("Segoe UI")
}
