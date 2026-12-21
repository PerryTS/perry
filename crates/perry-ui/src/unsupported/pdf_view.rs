//! No PDF viewer.

#[macro_export]
macro_rules! export_unsupported_pdf_view {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_create(_w: f64, _h: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_load_file(_h: i64, _p: i64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_get_page_count(_h: i64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_go_to_page(_h: i64, _i: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_get_current_page(_h: i64) -> i64 {
            -1
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_pdf_view_set_scale(_h: i64, _s: f64) {}
    };
}
