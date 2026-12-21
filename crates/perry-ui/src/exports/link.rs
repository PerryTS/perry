//! Links.

#[macro_export]
macro_rules! export_link {
    ($($widgets:ident)::+) => {
        /// A link is its text; a click opens its URL.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_link_create(text_ptr: i64, href_ptr: i64) -> i64 {
            unsafe extern "C" {
                safe fn perry_system_open_url(url_ptr: i64);
            }
            let href = unsafe { perry_ffi::copy_string_from_raw(href_ptr as *const u8) };
            let handle = $($widgets)::+::text::create(text_ptr as *const u8);
            let open = $crate::link::open_link_callback(href, perry_system_open_url);
            $($widgets)::+::set_on_click(handle, open);
            handle
        }
    };
}
