//! No tab bar.

#[macro_export]
macro_rules! export_unsupported_tab_bar {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tabbar_create(_on_change: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tabbar_add_tab(_handle: i64, _label_ptr: i64, _content: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tabbar_set_selected(_handle: i64, _index: i64) {}
    };
}
