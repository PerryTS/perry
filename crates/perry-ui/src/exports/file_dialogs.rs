//! The dialogs that choose a file. Their callback gets its path, or an
//! empty string when the user chose none.

#[macro_export]
macro_rules! export_file_dialogs {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_open_file_dialog(callback: f64) {
            $($module)::+::open_file(callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_open_folder_dialog(callback: f64) {
            $($module)::+::open_folder(callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_save_file_dialog(callback: f64, default_name_ptr: i64, extension_ptr: i64) {
            let name = unsafe { perry_ffi::copy_string_from_raw(default_name_ptr as *const u8) };
            let extension = unsafe { perry_ffi::copy_string_from_raw(extension_ptr as *const u8) };
            let name = $crate::dialog::suggested_name(name, &extension);
            $($module)::+::save_file(callback, &name);
        }
    };
}
