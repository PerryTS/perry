//! QR codes.

#[macro_export]
macro_rules! export_qrcode {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_qrcode_create(data_ptr: i64, size: f64) -> i64 {
            $($module)::+::create(data_ptr as *const u8, size)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_qrcode_set_data(handle: i64, data_ptr: i64) {
            $($module)::+::set_data(handle, data_ptr as *const u8);
        }
    };
}
