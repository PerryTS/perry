//! No command palette.

#[macro_export]
macro_rules! export_unsupported_command_palette {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_register(_id: i64, _l: i64, _s: i64, _cb: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_unregister(_id: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_clear() {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_show() {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_command_palette_hide() {}
    };
}
