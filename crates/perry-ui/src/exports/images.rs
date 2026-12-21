//! Images.

#[macro_export]
macro_rules! export_images {
    ($($widgets:ident)::+) => {
        /// The name is an SF Symbol; each system maps it to its own icons.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_create_symbol(name_ptr: i64) -> i64 {
            $($widgets)::+::image::create_symbol(name_ptr as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_create_file(path_ptr: i64) -> i64 {
            $($widgets)::+::image::create_file(path_ptr as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_set_size(handle: i64, width: f64, height: f64) {
            $($widgets)::+::image::set_size(handle, width, height);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_set_tint(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $($widgets)::+::image::set_tint(handle, r, g, b, a);
        }
    };
}
