//! Text made of styled pieces.

#[macro_export]
macro_rules! export_attributed_text {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_attributed_text_create() -> i64 {
            $($widgets)::+::attributed_text::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_attributed_text_append(
            handle: i64,
            text_ptr: i64,
            bold: i64,
            italic: i64,
            underline: i64,
            font_size: f64,
            r: f64,
            g: f64,
            b: f64,
            a: f64,
        ) {
            $($widgets)::+::attributed_text::append(
                handle,
                text_ptr as *const u8,
                $crate::style::TextRun {
                    bold: bold != 0,
                    italic: italic != 0,
                    underline: underline != 0,
                    font_size,
                    color: [r, g, b, a],
                },
            );
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_attributed_text_clear(handle: i64) {
            $($widgets)::+::attributed_text::clear(handle);
        }
    };
}
