use crate::widgets::map_view;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_create(width: f64, height: f64) -> i64 {
    map_view::create(width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_set_region(
    handle: i64,
    lat: f64,
    lon: f64,
    lat_span: f64,
    lon_span: f64,
) {
    map_view::set_region(handle, lat, lon, lat_span, lon_span)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_add_pin(handle: i64, lat: f64, lon: f64, title_ptr: i64) {
    map_view::add_pin(handle, lat, lon, title_ptr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_clear_pins(handle: i64) {
    map_view::clear_pins(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_set_map_type(handle: i64, style: i64) {
    map_view::set_map_type(handle, style)
}
