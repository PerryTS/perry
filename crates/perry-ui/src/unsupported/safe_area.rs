//! Reports that nothing covers the edges of the screen.

#[macro_export]
macro_rules! export_unsupported_safe_area {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_get_safe_area_insets() -> f64 {
            unsafe extern "C" {
                fn perry_safe_area_insets_make(top: f64, right: f64, bottom: f64, left: f64)
                    -> f64;
            }
            unsafe { perry_safe_area_insets_make(0.0, 0.0, 0.0, 0.0) }
        }
    };
}
