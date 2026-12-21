//! Window functions; an app has a single window here.

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_icon(_path_ptr: i64) {}

perry_ui::export_unsupported_back_button!();
