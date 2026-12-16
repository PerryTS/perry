//! No pull to refresh in a lazy stack.

#[macro_export]
macro_rules! export_unsupported_lazy_refresh {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_lazyvstack_set_refresh_control(_handle: i64, _callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_lazyvstack_end_refreshing(_handle: i64) {}
    };
}
