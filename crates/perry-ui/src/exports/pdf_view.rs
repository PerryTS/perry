//! The PDF viewer.

#[macro_export]
macro_rules! export_pdf_view {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_create(w: f64, h: f64) -> i64 {
            $($module)::+::create(w, h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_load_file(h: i64, p: i64) -> i64 {
            $($module)::+::load_file(h, p as *const u8) as i64
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_get_page_count(h: i64) -> i64 {
            $($module)::+::get_page_count(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_go_to_page(h: i64, i: i64) {
            $($module)::+::go_to_page(h, i)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_get_current_page(h: i64) -> i64 {
            $($module)::+::get_current_page(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_set_scale(h: i64, s: f64) {
            $($module)::+::set_scale(h, s)
        }
    };
}
