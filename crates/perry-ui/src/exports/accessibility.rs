//! What a screen reader is told.

#[macro_export]
macro_rules! export_accessibility {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_hint(handle: i64, text_ptr: i64) {
            let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr as *const u8) };
            $($module)::+::set_hint(handle, &text);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_identifier(handle: i64, id_ptr: i64) {
            let id = unsafe { perry_ffi::copy_string_from_raw(id_ptr as *const u8) };
            $($module)::+::set_identifier(handle, &id);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_role(handle: i64, role_ptr: i64) {
            let role = unsafe { perry_ffi::copy_string_from_raw(role_ptr as *const u8) };
            $($module)::+::set_role(handle, &role);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_value(handle: i64, text_ptr: i64) {
            let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr as *const u8) };
            $($module)::+::set_value(handle, &text);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_accessibility_hidden(handle: i64, hidden: i64) {
            $($module)::+::set_hidden(handle, hidden != 0);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_accessibility_announce(text_ptr: i64) {
            let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr as *const u8) };
            $($module)::+::announce(&text);
        }
    };
}
