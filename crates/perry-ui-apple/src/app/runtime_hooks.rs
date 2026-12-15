//! Hands the runtime the UI functions it calls back into.

use crate::uikit as widgets;

unsafe extern "C" {
    fn js_register_show_toast_handler(f: extern "C" fn(msg_ptr: *const u8, msg_len: usize));
    fn js_register_set_text_handler(
        f: extern "C" fn(id_ptr: *const u8, id_len: usize, val_ptr: *const u8, val_len: usize),
    );
    fn js_register_text_id_handler(
        f: extern "C" fn(widget_handle: i64, id_ptr: *const u8, id_len: usize),
    );
    /// Issue #535 Layer 2 — `js_state_set` calls this for every NavStack
    /// route bound to the changed state's synth id. Defined in
    /// `perry-runtime/src/ui_text_registry.rs`'s `NAVSTACK_REGISTRY` block.
    fn js_register_widget_hidden_handler(f: extern "C" fn(widget_handle: i64, hidden: i32));
    fn js_register_foreach_render_handler(
        f: extern "C" fn(container_handle: i64, render_closure: f64, count: f64),
    );
    fn js_register_foreach_keyed_handler(
        f: extern "C" fn(container_handle: i64, key_closure: f64, render_closure: f64, items: f64),
    );
}

extern "C" fn foreach_render_handler(container_handle: i64, render_closure: f64, count: f64) {
    crate::state::ready();
    perry_ui::reactive::foreach_render_handler(container_handle, render_closure, count);
}

extern "C" fn foreach_keyed_handler(
    container_handle: i64,
    key_closure: f64,
    render_closure: f64,
    items: f64,
) {
    crate::state::ready();
    perry_ui::reactive::foreach_keyed_handler(container_handle, key_closure, render_closure, items);
}

extern "C" fn navstack_set_widget_hidden(widget_handle: i64, hidden: i32) {
    widgets::set_hidden(widget_handle, hidden != 0);
}

/// Called before the run loop starts.
pub fn register() {
    #[cfg(feature = "geisterhand")]
    register_geisterhand();
    unsafe {
        js_register_show_toast_handler(widgets::toast::show_toast_handler);
        js_register_set_text_handler(widgets::text_registry::set_text_handler);
        js_register_text_id_handler(widgets::text_registry::register_text_id_handler);
        js_register_widget_hidden_handler(navstack_set_widget_hidden);
        js_register_foreach_render_handler(foreach_render_handler);
        js_register_foreach_keyed_handler(foreach_keyed_handler);
    }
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
        perry_geisterhand_register_state_set(crate::exports::perry_ui_state_set);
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
