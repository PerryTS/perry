//! No toolbar.

#[macro_export]
macro_rules! export_unsupported_toolbar {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_create() -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_add_item(
            _toolbar: i64,
            _identifier: i64,
            _label: i64,
            _callback: f64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toolbar_attach(_toolbar: i64, _window: i64) {}
    };
}
