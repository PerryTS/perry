//! Maps.

#[macro_export]
macro_rules! export_map_view {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_map_view_create(w: f64, h: f64) -> i64 {
            $($widgets)::+::map_view::create(w, h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_map_view_set_region(
            h: i64,
            lat: f64,
            lon: f64,
            lat_span: f64,
            lon_span: f64,
        ) {
            $($widgets)::+::map_view::set_region(h, lat, lon, lat_span, lon_span);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_map_view_add_pin(h: i64, lat: f64, lon: f64, title_ptr: i64) {
            $($widgets)::+::map_view::add_pin(h, lat, lon, title_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_map_view_clear_pins(h: i64) {
            $($widgets)::+::map_view::clear_pins(h);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_map_view_set_map_type(h: i64, style: i64) {
            $($widgets)::+::map_view::set_map_type(h, style);
        }
    };
}
