//! Scroll views.

#[macro_export]
macro_rules! export_scrolling {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_scrollview_create() -> i64 {
            $($widgets)::+::scrollview::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_scrollview_set_child(scroll_handle: i64, child_handle: i64) {
            $($widgets)::+::scrollview::set_child(scroll_handle, child_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_scrollview_get_offset(scroll_handle: i64) -> f64 {
            $($widgets)::+::scrollview::get_offset(scroll_handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_scrollview_set_scroll_end_callback(
            handle: i64,
            callback: f64,
            threshold_px: f64,
        ) {
            $($widgets)::+::scrollview::set_scroll_end_callback(handle, callback, threshold_px);
        }
    };
}
