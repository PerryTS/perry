//! What only AppKit offers.

#[macro_export]
macro_rules! export_unsupported_macos_only {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_letter_spacing(_handle: i64, _points: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_line_height(_handle: i64, _multiple: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_button_set_font_family(_handle: i64, _family_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_get_selection_start(_handle: i64) -> f64 {
            0.0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_get_selection_end(_handle: i64) -> f64 {
            0.0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_set_selection_range(
            _handle: i64,
            _start: f64,
            _end: f64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_max_width(_handle: i64, _max_width: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_menu_add_standard_action(
            _menu_handle: i64,
            _title_ptr: i64,
            _selector_ptr: i64,
            _shortcut_ptr: i64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_app_set_quit_on_last_window_close(
            _app_handle: i64,
            _value: f64,
        ) {
        }
    };
}
