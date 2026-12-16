//! No system Back button, which only Android has.

#[macro_export]
macro_rules! export_unsupported_back_button {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_on_back(_callback: f64) {}
    };
}
