use crate::widgets::pdf_view;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_create(width: f64, height: f64) -> i64 {
    pdf_view::create(width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_load_file(handle: i64, path_ptr: i64) -> i64 {
    pdf_view::load_file(handle, path_ptr as *const u8) as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_get_page_count(handle: i64) -> i64 {
    pdf_view::get_page_count(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_go_to_page(handle: i64, page_index: i64) {
    pdf_view::go_to_page(handle, page_index)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_get_current_page(handle: i64) -> i64 {
    pdf_view::get_current_page(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_set_scale(handle: i64, scale: f64) {
    pdf_view::set_scale(handle, scale)
}
