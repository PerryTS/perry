//! No web view.

#[macro_export]
macro_rules! export_unsupported_webview {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_create(
            _url_ptr: i64,
            _width: f64,
            _height: f64,
            _ephemeral: f64,
        ) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_load_url(_handle: i64, _url_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_reload(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_go_back(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_go_forward(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_can_go_back(_handle: i64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_evaluate_js(_handle: i64, _js_ptr: i64, _callback: f64) {
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_clear_cookies(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_user_agent(_handle: i64, _ua_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_allowed_domains(_handle: i64, _arr_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_ephemeral(_handle: i64, _ephemeral: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_on_should_navigate(_handle: i64, _closure: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_on_loaded(_handle: i64, _closure: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_on_error(_handle: i64, _closure: f64) {}
    };
}
