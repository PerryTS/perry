//! The command palette.

#[macro_export]
macro_rules! export_command_palette {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_register(id: i64, l: i64, s: i64, cb: f64) {
            let [id, label, subtitle] =
                [id, l, s].map(|text| unsafe { perry_ffi::copy_string_from_raw(text as *const u8) });
            $crate::command_palette::register(id, label, subtitle, cb);
            $($module)::+::refresh();
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_unregister(id: i64) {
            let id = unsafe { perry_ffi::copy_string_from_raw(id as *const u8) };
            $crate::command_palette::unregister(&id);
            $($module)::+::refresh();
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_clear() {
            $crate::command_palette::clear();
            $($module)::+::refresh();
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
