//! Menus and context menus.

#[macro_export]
macro_rules! export_menu {
    ($($menu:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_create() -> i64 {
            $($menu)::+::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_add_item(menu_handle: i64, title_ptr: i64, callback: f64) {
            $($menu)::+::add_item(menu_handle, title_ptr as *const u8, callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_context_menu(widget_handle: i64, menu_handle: i64) {
            $($menu)::+::set_context_menu(widget_handle, menu_handle);
        }
    };
}
