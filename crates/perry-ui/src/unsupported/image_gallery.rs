//! No image gallery.

#[macro_export]
macro_rules! export_unsupported_image_gallery {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_gallery_add_image(
            _handle: i64,
            _url_ptr: i64,
            _alt_ptr: i64,
        ) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_gallery_create(_on_index_change: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_image_gallery_set_index(_handle: i64, _index: i64) {}
    };
}
