//! Hands the runtime the UI functions it calls back into.

use crate::uikit as widgets;

/// Called before the run loop starts.
pub fn register() {
    #[cfg(feature = "geisterhand")]
    register_geisterhand();
    crate::state::install_runtime_hooks(widgets::toast::show_toast_handler);
}

#[cfg(feature = "geisterhand")]
fn register_geisterhand() {
    unsafe extern "C" {
        fn perry_geisterhand_register_state_set(f: extern "C" fn(i64, f64));
        fn perry_geisterhand_register_screenshot_capture(f: extern "C" fn(*mut usize) -> *mut u8);
        fn perry_geisterhand_register_textfield_set_string(f: extern "C" fn(i64, i64));
        fn perry_geisterhand_register_scroll_set(f: extern "C" fn(i64, f64, f64));
        fn perry_geisterhand_register_read_value(f: extern "C" fn(i64, *mut usize) -> *mut u8);
        fn perry_geisterhand_register_query_tree(f: extern "C" fn(*mut usize) -> *mut u8);
        fn perry_geisterhand_register_apply_style(f: extern "C" fn(i64, u32, f64, f64, f64, f64));
    }
    unsafe {
        perry_geisterhand_register_state_set(crate::state::perry_ui_state_set);
        perry_geisterhand_register_screenshot_capture(
            widgets::screenshot::perry_ui_screenshot_capture,
        );
        perry_geisterhand_register_textfield_set_string(
            crate::exports::perry_ui_textfield_set_string,
        );
        perry_geisterhand_register_scroll_set(widgets::scrollview::perry_ui_scroll_set_offset);
        perry_geisterhand_register_read_value(widgets::perry_ui_read_widget_value);
        perry_geisterhand_register_query_tree(widgets::perry_ui_query_widget_tree);
        perry_geisterhand_register_apply_style(widgets::geisterhand_style::apply_style);
    }
}
