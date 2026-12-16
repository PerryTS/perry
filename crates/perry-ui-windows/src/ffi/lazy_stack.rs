//! What a lazy stack does with a gesture, which Windows has none for.

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_refresh_control(_handle: i64, _callback: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_end_refreshing(_handle: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_scroll_end_callback(
    _handle: i64,
    _callback: f64,
    _threshold_items: i64,
) {
}
