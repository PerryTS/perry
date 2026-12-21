//! No QR codes.

#[macro_export]
macro_rules! export_unsupported_qrcode {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_qrcode_create(_data_ptr: i64, _size: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_qrcode_set_data(_handle: i64, _data_ptr: i64) {}
    };
}
