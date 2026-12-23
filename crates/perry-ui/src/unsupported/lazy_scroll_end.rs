//! No report that a lazy stack reached its end.

#[macro_export]
macro_rules! export_unsupported_lazy_scroll_end {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_lazyvstack_set_scroll_end_callback(
            _handle: i64,
            _callback: f64,
            _threshold_items: i64,
        ) {
        }
    };
}
