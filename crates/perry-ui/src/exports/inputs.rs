//! Fields, switches and choices the user edits.

#[macro_export]
macro_rules! export_inputs {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_create(placeholder_ptr: i64, on_change: f64) -> i64 {
            $($widgets)::+::textfield::create(placeholder_ptr as *const u8, on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_focus(handle: i64) {
            $($widgets)::+::textfield::focus(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_set_string(handle: i64, text_ptr: i64) {
            $($widgets)::+::textfield::set_string_value(handle, text_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_set_borderless(handle: i64, borderless: f64) {
            $($widgets)::+::textfield::set_borderless(handle, borderless);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_set_background_color(
            handle: i64,
            r: f64,
            g: f64,
            b: f64,
            a: f64,
        ) {
            $($widgets)::+::textfield::set_background_color(handle, r, g, b, a);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_set_font_size(handle: i64, size: f64) {
            $($widgets)::+::textfield::set_font_size(handle, size);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $($widgets)::+::textfield::set_text_color(handle, r, g, b, a);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_securefield_create(placeholder_ptr: i64, on_change: f64) -> i64 {
            $($widgets)::+::securefield::create(placeholder_ptr as *const u8, on_change)
        }

        /// The slider starts at `min`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_slider_create(min: f64, max: f64, on_change: f64) -> i64 {
            $($widgets)::+::slider::create(min, max, min, on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toggle_create(label_ptr: i64, on_change: f64) -> i64 {
            $($widgets)::+::toggle::create(label_ptr as *const u8, on_change)
        }

        /// The parameters are the ones the compiler passes: with another one before `on_change`,
        /// Windows would read the callback from the wrong register.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_picker_create(on_change: f64) -> i64 {
            $($widgets)::+::picker::create(std::ptr::null(), on_change, 0)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_picker_add_item(handle: i64, title_ptr: i64) {
            $($widgets)::+::picker::add_item(handle, title_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_picker_set_selected(handle: i64, index: i64) {
            $($widgets)::+::picker::set_selected(handle, index);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_picker_get_selected(handle: i64) -> i64 {
            $($widgets)::+::picker::get_selected(handle)
        }

        /// It spins until a value is set.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_progressview_create() -> i64 {
            $($widgets)::+::progressview::create()
        }

        /// `value` goes from 0 to 1.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_progressview_set_value(handle: i64, value: f64) {
            $($widgets)::+::progressview::set_value(handle, value);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_section_create(title_ptr: i64) -> i64 {
            $($widgets)::+::form::section_create(title_ptr as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_form_create() -> i64 {
            $($widgets)::+::form::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_get_string(handle: i64) -> i64 {
            $($widgets)::+::textfield::get_string(handle) as i64
        }

        /// Windows only tells it to Geisterhand.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_set_on_submit(handle: i64, on_submit: f64) {
            $($widgets)::+::textfield::set_on_submit(handle, on_submit);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_toggle_set_state(handle: i64, on: i64) {
            $($widgets)::+::toggle::set_state(handle, on);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textarea_create(placeholder_ptr: i64, on_change: f64) -> i64 {
            $($widgets)::+::textarea::create(placeholder_ptr as *const u8, on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textarea_set_string(handle: i64, text_ptr: i64) {
            $($widgets)::+::textarea::set_string(handle, text_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textarea_get_string(handle: i64) -> i64 {
            $($widgets)::+::textarea::get_string(handle) as i64
        }
    };
}
