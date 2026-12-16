//! The rich text editor, the PDF view and the command palette.

use crate::widgets;

// Issue #478 — Rich text editor — real GTK4 impl via GtkTextView + tags.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_create(w: f64, h: f64, cb: f64) -> i64 {
    widgets::rich_text::create(w, h, cb)
}
// Issue #516 — PdfView stubs. Linux — Poppler (libpoppler-glib) is a
// future iteration.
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

// Issue #477 — Command palette — real GTK4 impl via floating GtkWindow.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_register(id: i64, l: i64, s: i64, cb: f64) {
    widgets::command_palette::register(id as *const u8, l as *const u8, s as *const u8, cb)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_unregister(id: i64) {
    widgets::command_palette::unregister(id as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_clear() {
    widgets::command_palette::clear()
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_show() {
    widgets::command_palette::show()
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_hide() {
    widgets::command_palette::hide()
}
