//! The rich text editor and the PDF view.

use crate::widgets;

// Issue #478 — Rich text editor — real Windows impl via RichEdit (MSFTEDIT_CLASS).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_create(w: f64, h: f64, cb: f64) -> i64 {
    widgets::rich_text::create(w, h, cb)
}
// PdfView (#516 / #6613) — native page decoding via Windows.Data.Pdf,
// painted into a subclassed Win32 control with GDI+.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_create(w: f64, h: f64) -> i64 {
    widgets::pdf_view::create(w, h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_load_file(h: i64, p: i64) -> i64 {
    widgets::pdf_view::load_file(h, p as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_get_page_count(h: i64) -> i64 {
    widgets::pdf_view::get_page_count(h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_go_to_page(h: i64, i: i64) {
    widgets::pdf_view::go_to_page(h, i)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_get_current_page(h: i64) -> i64 {
    widgets::pdf_view::get_current_page(h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_set_scale(h: i64, s: f64) {
    widgets::pdf_view::set_scale(h, s)
}
