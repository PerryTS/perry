//! Scroll views and the bottom navigation bar.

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

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_bottom_nav_create(on_select: f64) -> i64 {
            $($widgets)::+::bottom_nav::create(on_select)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_bottom_nav_add_item(handle: i64, icon_ptr: i64, label_ptr: i64) {
            $($widgets)::+::bottom_nav::add_item(handle, icon_ptr as *const u8, label_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_bottom_nav_set_badge(handle: i64, index: i64, badge_ptr: i64) {
            $($widgets)::+::bottom_nav::set_badge(handle, index, badge_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_bottom_nav_set_selected(handle: i64, index: i64) {
            $($widgets)::+::bottom_nav::set_selected(handle, index);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_bottom_nav_set_tint_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $($widgets)::+::bottom_nav::set_tint_color(handle, r, g, b, a);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_bottom_nav_set_unselected_tint_color(
            handle: i64,
            r: f64,
            g: f64,
            b: f64,
            a: f64,
        ) {
            $($widgets)::+::bottom_nav::set_unselected_tint_color(handle, r, g, b, a);
        }
    };
}
