//! The store for secrets.

#[macro_export]
macro_rules! export_keychain {
    ($($keychain:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_keychain_save(key_ptr: i64, value_ptr: i64) {
            let key = unsafe { perry_ffi::copy_string_from_raw(key_ptr as *const u8) };
            let value = unsafe { perry_ffi::copy_string_from_raw(value_ptr as *const u8) };
            $($keychain)::+::save(&key, &value);
        }

        /// `undefined` when there is no value for the key.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_keychain_get(key_ptr: i64) -> f64 {
            let key = unsafe { perry_ffi::copy_string_from_raw(key_ptr as *const u8) };
            let value: Option<String> = $($keychain)::+::get(&key);
            $crate::js::optional_string(value.as_deref())
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_keychain_delete(key_ptr: i64) {
            let key = unsafe { perry_ffi::copy_string_from_raw(key_ptr as *const u8) };
            $($keychain)::+::delete(&key);
        }
    };
}
