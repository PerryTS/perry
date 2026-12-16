//! Alerts.

#[macro_export]
macro_rules! export_alert {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_alert_simple(title_ptr: i64, message_ptr: i64) {
            perry_ui_alert(title_ptr, message_ptr, 0.0, 0.0);
        }

        /// `buttons` is an array of labels, and `callback` gets the index of the chosen one.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_alert(title_ptr: i64, message_ptr: i64, buttons: f64, callback: f64) {
            let title = unsafe { perry_ffi::copy_string_from_raw(title_ptr as *const u8) };
            let message = unsafe { perry_ffi::copy_string_from_raw(message_ptr as *const u8) };
            let buttons = $crate::dialog::button_labels(buttons);
            $($module)::+::alert(&title, &message, &buttons, callback);
        }
    };
}
