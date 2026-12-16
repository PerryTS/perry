//! The command palette.

#[macro_export]
macro_rules! export_command_palette {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_register(id: i64, l: i64, s: i64, cb: f64) {
            $($module)::+::register(id as *const u8, l as *const u8, s as *const u8, cb)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_unregister(id: i64) {
            $($module)::+::unregister(id as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_clear() {
            $($module)::+::clear()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_show() {
            $($module)::+::show()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_hide() {
            $($module)::+::hide()
        }
    };
}
