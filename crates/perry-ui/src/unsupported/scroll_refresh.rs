//! No pull to refresh in a scroll view.

#[macro_export]
macro_rules! export_unsupported_scroll_refresh {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_scrollview_set_refresh_control(_handle: i64, _callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_scrollview_end_refreshing(_handle: i64) {}
    };
}
