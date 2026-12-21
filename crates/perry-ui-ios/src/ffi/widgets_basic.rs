//! App lifecycle and the widgets only iOS answers.

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(_handle: i64, _next_handle: i64) {
    // iOS handles tab navigation automatically
}

perry_ui::export_app!(crate::app);
perry_ui::export_link!(crate::widgets);
