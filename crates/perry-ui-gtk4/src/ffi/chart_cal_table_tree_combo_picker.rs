// FFI: Chart (#474), Calendar (#481), Table sort/select stubs (#473),
// TreeView (#480), Combobox (#475), Picker.
use crate::widgets;

// Issue #474 — Chart widget — real GTK4 impl via Cairo on GtkDrawingArea.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_create(kind: i64, w: f64, h: f64) -> i64 {
    widgets::chart::create(kind, w, h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_add_data_point(h: i64, l: i64, v: f64) {
    widgets::chart::add_data_point(h, l as *const u8, v)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_clear_data(h: i64) {
    widgets::chart::clear_data(h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_set_title(h: i64, t: i64) {
    widgets::chart::set_title(h, t as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_reload(h: i64) {
    widgets::chart::reload(h)
}

// Issue #481 — Calendar widget — real impl on GTK4 via GtkCalendar.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_create(year: i64, month: i64, on_change: f64) -> i64 {
    widgets::calendar::create(year, month, on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_set_date(h: i64, y: i64, m: i64, d: i64) {
    widgets::calendar::set_date(h, y, m, d)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_get_selected_date(h: i64) -> f64 {
    widgets::calendar::get_selected_date(h)
}

// Issue #4772 — DatePicker — GTK4 reuses GtkCalendar (no native compact
// date field exists on GTK).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_create(year: i64, month: i64, on_change: f64) -> i64 {
    widgets::date_picker::create(year, month, on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_set_date(h: i64, y: i64, m: i64, d: i64) {
    widgets::date_picker::set_date(h, y, m, d)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_get_selected_date(h: i64) -> f64 {
    widgets::date_picker::get_selected_date(h)
}

// Issue #473 — table sort/filter/multi-select stubs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_on_sort_change(_h: i64, _cb: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_allows_multiple_selection(_h: i64, _allow: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_rows_count(_h: i64) -> i64 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_row_at(_h: i64, _n: i64) -> i64 {
    -1
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_filter_text(_h: i64, _t: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_filter_text(_h: i64) -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

/// TreeView (#480) — real GTK4 impl via GtkTreeView + GtkTreeStore.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_node_create(id_ptr: i64, label_ptr: i64) -> i64 {
    widgets::tree_view::node_create(id_ptr as *const u8, label_ptr as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_node_add_child(parent: i64, child: i64) {
    widgets::tree_view::node_add_child(parent, child)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_create(root: i64, on_select: f64) -> i64 {
    widgets::tree_view::create(root, on_select)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_expand_all(handle: i64) {
    widgets::tree_view::expand_all(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_collapse_all(handle: i64) {
    widgets::tree_view::collapse_all(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_get_selected_id(handle: i64) -> f64 {
    widgets::tree_view::get_selected_id(handle)
}

/// Combobox (#475) — real GTK4 impl via `GtkEntry` + `EntryCompletion`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_create(initial_ptr: i64, on_change: f64) -> i64 {
    widgets::combobox::create(initial_ptr as *const u8, on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_add_item(handle: i64, value_ptr: i64) {
    widgets::combobox::add_item(handle, value_ptr as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_set_value(handle: i64, value_ptr: i64) {
    widgets::combobox::set_value(handle, value_ptr as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_get_value(handle: i64) -> f64 {
    widgets::combobox::get_value(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_picker_create(on_change: f64) -> i64 {
    // Single `Closure` arg to match the dispatch-table ABI; a 3-arg
    // signature mis-binds `on_change` on the Windows x64 ABI (issue #5491).
    widgets::picker::create(std::ptr::null(), on_change, 0)
}

/// Add an item to a Picker.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_picker_add_item(handle: i64, title_ptr: i64) {
    widgets::picker::add_item(handle, title_ptr as *const u8);
}

/// Set the selected item of a Picker.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_picker_set_selected(handle: i64, index: i64) {
    widgets::picker::set_selected(handle, index);
}

/// Get the selected item of a Picker.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_picker_get_selected(handle: i64) -> i64 {
    widgets::picker::get_selected(handle)
}

// GtkDropDown's popover is scrollable for long models, making it the native
// desktop fallback for WheelPicker.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_create(on_change: f64) -> i64 {
    widgets::picker::create(std::ptr::null(), on_change, 0)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_add_item(handle: i64, title_ptr: i64) {
    widgets::picker::add_item(handle, title_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_set_selected(handle: i64, index: i64) {
    widgets::picker::set_selected(handle, index);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_get_selected(handle: i64) -> i64 {
    widgets::picker::get_selected(handle)
}

/// RadioGroup shares Picker's API and index callback; the radio buttons exist on the
/// web target only, so this backend shows a picker.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_create(on_change: f64) -> i64 {
    perry_ui_picker_create(on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_add_item(handle: i64, title_ptr: i64) {
    perry_ui_picker_add_item(handle, title_ptr);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_set_selected(handle: i64, index: i64) {
    perry_ui_picker_set_selected(handle, index);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_get_selected(handle: i64) -> i64 {
    perry_ui_picker_get_selected(handle)
}
