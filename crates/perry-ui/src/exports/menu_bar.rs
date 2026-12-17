//! The menu bar and the menu items only a desktop system shows.

#[macro_export]
macro_rules! export_menu_bar {
    ($($menu:ident)::+) => {
        /// The parameters are in the order the compiler passes them: with `callback` before
        /// `shortcut_ptr`, Windows would read both from the wrong registers.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_add_item_with_shortcut(
            menu_handle: i64,
            title_ptr: i64,
            shortcut_ptr: i64,
            callback: f64,
        ) {
            $($menu)::+::add_item_with_shortcut(
                menu_handle,
                title_ptr as *const u8,
                callback,
                shortcut_ptr as *const u8,
            );
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_add_separator(menu_handle: i64) {
            $($menu)::+::add_separator(menu_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_add_submenu(menu_handle: i64, title_ptr: i64, submenu_handle: i64) {
            $($menu)::+::add_submenu(menu_handle, title_ptr as *const u8, submenu_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_clear(menu_handle: i64) {
            $($menu)::+::clear(menu_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menubar_create() -> i64 {
            $($menu)::+::menubar_create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menubar_add_menu(bar_handle: i64, title_ptr: i64, menu_handle: i64) {
            $($menu)::+::menubar_add_menu(bar_handle, title_ptr as *const u8, menu_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menubar_attach(bar_handle: i64) {
            $($menu)::+::menubar_attach(bar_handle);
        }
    };
}
