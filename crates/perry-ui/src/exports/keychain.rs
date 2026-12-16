//! The store for secrets.

#[macro_export]
macro_rules! export_keychain {
    ($($keychain:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_keychain_save(key_ptr: i64, value_ptr: i64) {
            $($keychain)::+::save(key_ptr as *const u8, value_ptr as *const u8);
        }

        /// `undefined` when there is no value for the key.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_keychain_get(key_ptr: i64) -> f64 {
            $($keychain)::+::get(key_ptr as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_keychain_delete(key_ptr: i64) {
            $($keychain)::+::delete(key_ptr as *const u8);
        }
    };
}
