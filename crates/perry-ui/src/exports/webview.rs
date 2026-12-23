//! The web view.

#[macro_export]
macro_rules! export_webview {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_create(url_ptr: i64, width: f64, height: f64, ephemeral: f64) -> i64 {
            $($module)::+::create(url_ptr as *const u8, width, height, ephemeral)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_load_url(handle: i64, url_ptr: i64) {
            $($module)::+::load_url(handle, url_ptr as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_reload(handle: i64) {
            $($module)::+::reload(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_go_back(handle: i64) {
            $($module)::+::go_back(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_go_forward(handle: i64) {
            $($module)::+::go_forward(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_can_go_back(handle: i64) -> i64 {
            $($module)::+::can_go_back(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_evaluate_js(handle: i64, js_ptr: i64, callback: f64) {
            $($module)::+::evaluate_js(handle, js_ptr as *const u8, callback)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_clear_cookies(handle: i64) {
            $($module)::+::clear_cookies(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_user_agent(handle: i64, ua_ptr: i64) {
            $($module)::+::set_user_agent(handle, ua_ptr as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_allowed_domains(handle: i64, arr_handle: i64) {
            $crate::webview::set_allowed_domains(handle, arr_handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_ephemeral(handle: i64, ephemeral: i64) {
            $($module)::+::set_ephemeral(handle, ephemeral)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_on_should_navigate(handle: i64, closure: f64) {
            $crate::webview::set_on_should_navigate(handle, closure)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_on_loaded(handle: i64, closure: f64) {
            $crate::webview::set_on_loaded(handle, closure)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_webview_set_on_error(handle: i64, closure: f64) {
            $crate::webview::set_on_error(handle, closure)
        }
    };
}
