//! Text and button labels.

#[macro_export]
macro_rules! export_text {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_string(handle: i64, text_ptr: i64) {
            $($widgets)::+::text::set_string(handle, text_ptr as *const u8);
        }

        /// Each channel goes from 0 to 1.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $($widgets)::+::text::set_color(handle, r, g, b, a);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_font_size(handle: i64, size: f64) {
            $($widgets)::+::text::set_font_size(handle, size);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_font_weight(handle: i64, size: f64, weight: f64) {
            $($widgets)::+::text::set_font_weight(handle, size, weight);
        }

        /// 0 is none, 1 underline and 2 strikethrough.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_decoration(handle: i64, decoration: i64) {
            $($widgets)::+::text::set_decoration(handle, decoration);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_selectable(handle: i64, selectable: f64) {
            $($widgets)::+::text::set_selectable(handle, selectable != 0.0);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_button_set_bordered(handle: i64, bordered: f64) {
            $($widgets)::+::button::set_bordered(handle, bordered != 0.0);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_button_set_title(handle: i64, title_ptr: i64) {
            $($widgets)::+::button::set_title(handle, title_ptr as *const u8);
        }

        /// 0 shows no image, 1 only the image, 2 puts it on the left and 7 on the leading side.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_button_set_image_position(handle: i64, position: i64) {
            $($widgets)::+::button::set_image_position(handle, position);
        }
    };
}
