//! Text and button styling.

use crate::widgets;

/// Set the font family.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_family(handle: i64, family_ptr: i64) {
    widgets::text::set_font_family(handle, family_ptr as *const u8);
}

/// Set the tint color of a button's image/icon.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_content_tint_color(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    widgets::button::set_content_tint_color(handle, r, g, b, a);
}
