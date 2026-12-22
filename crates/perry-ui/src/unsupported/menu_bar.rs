//! No menu bar, and no menu item that needs one.

#[macro_export]
macro_rules! export_unsupported_menu_bar {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_add_item_with_shortcut(
            _menu_handle: i64,
            _title_ptr: i64,
            _shortcut_ptr: i64,
            _callback: f64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_add_separator(_menu_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_add_submenu(
            _menu_handle: i64,
            _title_ptr: i64,
            _submenu_handle: i64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_clear(_menu_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menubar_create() -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menubar_add_menu(
            _bar_handle: i64,
            _title_ptr: i64,
            _menu_handle: i64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menubar_attach(_bar_handle: i64) {}
    };
}
