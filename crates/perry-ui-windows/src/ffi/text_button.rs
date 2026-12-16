// FFI: Text + Button widget property setters.
use crate::widgets;

/// Issue #707 — cap visible lines on a Win32 STATIC control via the
/// SS_*ELLIPSIS style bits.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_number_of_lines(handle: i64, lines: i64) {
    widgets::text::set_number_of_lines(handle, lines);
}
/// Issue #707 — STATIC truncation mode.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_truncation_mode(handle: i64, mode: i64) {
    widgets::text::set_truncation_mode(handle, mode);
}

/// Issue #3621 — horizontal text alignment (STATIC SS_LEFT/CENTER/RIGHT).
/// `alignment`: 0=left, 1=right, 2=center, 3=justified, 4=natural.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_text_alignment(handle: i64, alignment: i64) {
    widgets::text::set_text_alignment(handle, alignment);
}

/// Set the font family.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_family(handle: i64, family_ptr: i64) {
    widgets::text::set_font_family(handle, family_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_font_family(_handle: i64, _family_ptr: i64) {}

/// Set button image (SF Symbol name). On Windows, maps known SF Symbol names to Unicode/text fallbacks.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_image(handle: i64, name_ptr: i64, _point_size: f64) {
    widgets::button::set_image(handle, name_ptr as *const u8);
}

/// Set button content tint color. On Windows, delegates to text color since icons are text.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_content_tint_color(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    widgets::button::set_text_color(handle, r, g, b, a);
}

// macOS Text spacing setters are harmless on this platform.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_letter_spacing(_handle: i64, _points: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_line_height(_handle: i64, _multiple: f64) {}
