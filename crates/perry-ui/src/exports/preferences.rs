//! The store for preferences.

#[macro_export]
macro_rules! export_preferences {
    ($($preferences:ident)::+) => {
        /// `undefined` when there is no value for the key.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_preferences_get(key_ptr: i64) -> f64 {
            let key = unsafe { perry_ffi::copy_string_from_raw(key_ptr as *const u8) };
            let value: Option<$crate::storage::Preference> = $($preferences)::+::get(&key);
            value.map_or_else(|| $crate::js::optional_string(None), |value| value.to_js())
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_preferences_set(key_ptr: i64, value: f64) {
            let key = unsafe { perry_ffi::copy_string_from_raw(key_ptr as *const u8) };
            $($preferences)::+::set(&key, $crate::storage::Preference::from_js(value));
        }
    };
}
