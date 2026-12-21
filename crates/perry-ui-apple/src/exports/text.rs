//! Text and its styles.

use super::*;

/// A caption that also names `field` for a screen reader.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, field: i64) -> i64 {
    perry_ui_widget_set_accessibility_label(field, text_ptr);
    perry_ui_text_create(text_ptr)
}

perry_ui::export_text!(crate::uikit);
perry_ui::export_attributed_text!(crate::uikit);
