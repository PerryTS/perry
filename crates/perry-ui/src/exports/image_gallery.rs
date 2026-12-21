//! The image gallery.

#[macro_export]
macro_rules! export_image_gallery {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_gallery_create(on_index_change: f64) -> i64 {
            $($widgets)::+::image_gallery::create(on_index_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_gallery_add_image(handle: i64, url_ptr: i64, alt_ptr: i64) {
            $($widgets)::+::image_gallery::add_image(handle, url_ptr as *const u8, alt_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_gallery_set_index(handle: i64, index: i64) {
            $($widgets)::+::image_gallery::set_index(handle, index);
        }
    };
}
