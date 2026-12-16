//! No tray.

#[macro_export]
macro_rules! export_unsupported_tray {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_create(_icon_path_ptr: i64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_set_icon(_tray_handle: i64, _icon_path_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_set_tooltip(_tray_handle: i64, _tooltip_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_attach_menu(_tray_handle: i64, _menu_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_on_click(_tray_handle: i64, _callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_destroy(_tray_handle: i64) {}
    };
}
