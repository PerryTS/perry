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

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_create(text_ptr: i64) -> i64 {
            $($widgets)::+::text::create(text_ptr as *const u8)
        }

        /// `lines` 0 shows every line.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_number_of_lines(handle: i64, lines: i64) {
            $($widgets)::+::text::set_number_of_lines(handle, lines);
        }

        /// 0 is left, 1 right, 2 center, 3 justified and 4 natural.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_text_alignment(handle: i64, alignment: i64) {
            $($widgets)::+::text::set_text_alignment(handle, alignment);
        }

        /// 0 wraps by words; 1 cuts the start, 2 the middle and 3 the end.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_truncation_mode(handle: i64, mode: i64) {
            $($widgets)::+::text::set_truncation_mode(handle, mode);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_button_create(label_ptr: i64, on_press: f64) -> i64 {
            $($widgets)::+::button::create(label_ptr as *const u8, on_press)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_button_set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $($widgets)::+::button::set_text_color(handle, r, g, b, a);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_font_family(handle: i64, family_ptr: i64) {
            let family = unsafe { perry_ffi::copy_string_from_raw(family_ptr as *const u8) };
            $($widgets)::+::text::set_font_family(handle, &family);
        }

        /// The name is an SF Symbol. Only Apple systems scale it to `point_size`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_button_set_image(handle: i64, name_ptr: i64, point_size: f64) {
            $($widgets)::+::button::set_image(handle, name_ptr as *const u8, point_size);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_button_set_content_tint_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $($widgets)::+::button::set_content_tint_color(handle, r, g, b, a);
        }
    };
}
