//! Widgets that only the web has in full.

/// A Disclosure is a Section that is always expanded. The router follows the browser's
/// location and history, so navigation does nothing, a change is never reported and the
/// path is empty.
#[macro_export]
macro_rules! export_web_only {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_disclosure_create(title_ptr: i64) -> i64 {
            unsafe extern "C" {
                fn perry_ui_section_create(title_ptr: i64) -> i64;
            }
            unsafe { perry_ui_section_create(title_ptr) }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_router_navigate(_path_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_router_on_change(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_router_current_path() -> i64 {
            $crate::empty_string()
        }

        /// The type selects a browser keyboard; a native field keeps its own.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_textfield_set_input_type(_handle: i64, _type_ptr: i64) {}

        /// A page uploads a file from its contents; a native program reads the path from
        /// `openFileDialog`. Opens no dialog and reports a cancelled one: `callback("", "")`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_open_file_dialog_data(_accept_ptr: i64, callback: f64) {
            // The inline empty string: nothing allocates between here and the call.
            let empty = f64::from_bits(0x7FF9_0000_0000_0000);
            unsafe {
                perry_ffi::call_value(callback, perry_ffi::JsThis::UNDEFINED, &[empty, empty])
            };
        }
    };
}
