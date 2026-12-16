//! The clipboard.

#[macro_export]
macro_rules! export_clipboard {
    ($($clipboard:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_clipboard_read() -> f64 {
            $($clipboard)::+::read()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_clipboard_write(text_ptr: i64) {
            $($clipboard)::+::write(text_ptr as *const u8);
        }
    };
}
