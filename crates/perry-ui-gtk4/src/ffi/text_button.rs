// FFI: Text styling, Button operations, TextField focus/set ops.
use crate::widgets;

// =============================================================================
// Text Styling
// =============================================================================

/// Set the text content of a Text widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_string(handle: i64, text_ptr: i64) {
    widgets::text::set_string(handle, text_ptr as *const u8);
}

/// Set the text color.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::text::set_color(handle, r, g, b, a);
}

/// Set the font size.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_size(handle: i64, size: f64) {
    widgets::text::set_font_size(handle, size);
}

/// Set the font weight.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_weight(handle: i64, size: f64, weight: f64) {
    widgets::text::set_font_weight(handle, size, weight);
}

/// Enable word wrapping on a Text widget with a max width.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_wraps(handle: i64, max_width: f64) {
    widgets::text::set_wraps(handle, max_width);
}

/// Set text decoration on a Text widget (issue #185 Phase B).
/// `decoration`: 0=none, 1=underline, 2=strikethrough.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_decoration(handle: i64, decoration: i64) {
    widgets::text::set_decoration(handle, decoration);
}

/// Set whether text is selectable.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_selectable(handle: i64, selectable: f64) {
    widgets::text::set_selectable(handle, selectable != 0.0);
}

/// Issue #707 — cap visible lines on a Text widget (GtkLabel.set_lines).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_number_of_lines(handle: i64, lines: i64) {
    widgets::text::set_number_of_lines(handle, lines);
}
/// Issue #707 — truncation mode (GtkLabel.set_ellipsize).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_truncation_mode(handle: i64, mode: i64) {
    widgets::text::set_truncation_mode(handle, mode);
}

/// Set the font family.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_family(handle: i64, family_ptr: i64) {
    widgets::text::set_font_family(handle, family_ptr as *const u8);
}

/// Issue #3621 — horizontal text alignment (GtkLabel xalign/justify).
/// `alignment`: 0=left, 1=right, 2=center, 3=justified, 4=natural.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_text_alignment(handle: i64, alignment: i64) {
    widgets::text::set_text_alignment(handle, alignment);
}

// =============================================================================
// Button Ops
// =============================================================================

/// Set whether a button has a border.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_bordered(handle: i64, bordered: f64) {
    widgets::button::set_bordered(handle, bordered != 0.0);
}

/// Set the title of a button.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_title(handle: i64, title_ptr: i64) {
    widgets::button::set_title(handle, title_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_font_family(_handle: i64, _family_ptr: i64) {}

/// Set the text color of a button's label.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::button::set_text_color(handle, r, g, b, a);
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

/// Set the position of the image relative to the label on a button.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_image_position(handle: i64, position: i64) {
    widgets::button::set_image_position(handle, position);
}

// =============================================================================
// TextField Ops
// =============================================================================

/// Focus a TextField.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_focus(handle: i64) {
    widgets::textfield::focus(handle);
}

// The input type selects a browser keyboard (web only); a native field keeps its own.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_input_type(_handle: i64, _input_type: i64) {}

// Selection control is currently macOS-specific; retain the shared UI ABI.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_selection_range(_handle: i64, _start: f64, _end: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_start(_handle: i64) -> f64 {
    0.0
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_end(_handle: i64) -> f64 {
    0.0
}

/// Set the text value of a TextField.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_string(handle: i64, text_ptr: i64) {
    widgets::textfield::set_string_value(handle, text_ptr as *const u8);
}

// macOS Text spacing setters are harmless on this platform.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_letter_spacing(_handle: i64, _points: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_line_height(_handle: i64, _multiple: f64) {}
