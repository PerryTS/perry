//! The rich text editor, the pickers that show a list, and the APIs Android lacks.

use crate::widgets;

// Issue #478 — Rich text editor (EditText + SpannableStringBuilder).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_create(w: f64, h: f64, cb: f64) -> i64 {
    widgets::rich_text::create(w, h, cb)
}
// Issue #516 — PdfView stubs. Android — PdfRenderer is a future
// iteration.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_create(_w: f64, _h: f64) -> i64 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_load_file(_h: i64, _p: i64) -> i64 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_get_page_count(_h: i64) -> i64 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_go_to_page(_h: i64, _i: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_get_current_page(_h: i64) -> i64 {
    -1
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_set_scale(_h: i64, _s: f64) {}

// Issue #477 — Command palette stubs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_register(_id: i64, _l: i64, _s: i64, _cb: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_unregister(_id: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_clear() {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_show() {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_hide() {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_create(on_change: f64) -> i64 {
    widgets::wheel_picker::create(on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_add_item(handle: i64, title_ptr: i64) {
    widgets::wheel_picker::add_item(handle, title_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_set_selected(handle: i64, index: i64) {
    widgets::wheel_picker::set_selected(handle, index);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_get_selected(handle: i64) -> i64 {
    widgets::wheel_picker::get_selected(handle)
}
