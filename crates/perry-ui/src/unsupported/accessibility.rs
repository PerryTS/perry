//! No screen reader support beyond the label.

#[macro_export]
macro_rules! export_unsupported_accessibility {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_hint(_handle: i64, _arg: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_identifier(_handle: i64, _arg: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_role(_handle: i64, _arg: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_value(_handle: i64, _arg: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_hidden(_handle: i64, _arg: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_accessibility_announce(_text: i64) {}
    };
}
