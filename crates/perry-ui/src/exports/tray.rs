//! The icon in the system tray.

#[macro_export]
macro_rules! export_tray {
    ($($module:ident)::+) => {
        /// 0 on a system without a tray.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_create(icon_path_ptr: i64) -> i64 {
            $($module)::+::create(icon_path_ptr as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_set_icon(tray_handle: i64, icon_path_ptr: i64) {
            $($module)::+::set_icon(tray_handle, icon_path_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_set_tooltip(tray_handle: i64, tooltip_ptr: i64) {
            $($module)::+::set_tooltip(tray_handle, tooltip_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_attach_menu(tray_handle: i64, menu_handle: i64) {
            $($module)::+::attach_menu(tray_handle, menu_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_on_click(tray_handle: i64, callback: f64) {
            $($module)::+::on_click(tray_handle, callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tray_destroy(tray_handle: i64) {
            $($module)::+::destroy(tray_handle);
        }
    };
}
