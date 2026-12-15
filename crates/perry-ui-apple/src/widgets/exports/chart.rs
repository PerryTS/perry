use crate::widgets::chart;

/// Create a Chart widget. `kind` is 0=line, 1=bar, 2=pie.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_create(kind: i64, width: f64, height: f64) -> i64 {
    chart::create(kind, width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_add_data_point(handle: i64, label_ptr: i64, value: f64) {
    chart::add_data_point(handle, label_ptr as *const u8, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_clear_data(handle: i64) {
    chart::clear_data(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_set_title(handle: i64, title_ptr: i64) {
    chart::set_title(handle, title_ptr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_reload(handle: i64) {
    chart::reload(handle)
}
