//! Text and its styles.

use super::*;

/// Set the font family on a Text widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_family(handle: i64, family_ptr: i64) {
    let family = unsafe { perry_ffi::copy_string_from_raw(family_ptr as *const u8) };
    crate::uikit::text::set_font_family(handle, &family);
}

/// A caption that also names `field` for a screen reader.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, field: i64) -> i64 {
    perry_ui_widget_set_accessibility_label(field, text_ptr);
    perry_ui_text_create(text_ptr)
}

perry_ui::export_text!(crate::uikit);
perry_ui::export_attributed_text!(crate::uikit);
