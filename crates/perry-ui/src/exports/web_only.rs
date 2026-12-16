//! Widgets that only the web has in full.

/// A Disclosure is a Section that is always expanded. The router follows the browser's
/// location and history, so navigation does nothing, a change is never reported and the
/// path is empty.
#[macro_export]
macro_rules! export_web_only {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_disclosure_create(title_ptr: i64) -> i64 {
            unsafe extern "C" {
                fn perry_ui_section_create(title_ptr: i64) -> i64;
            }
            unsafe { perry_ui_section_create(title_ptr) }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_router_navigate(_path_ptr: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_router_on_change(_callback: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_router_current_path() -> i64 {
            $crate::empty_string()
        }
    };
}
