//! Canvas drawing primitives, rich-text editor, PDF stubs, MapView,
//! command palette stubs, Chart, Calendar, TreeView, Combobox and Picker.
//! Originally `lib.rs` lines 793-1094.

use crate::widgets;

// =============================================================================
// Canvas
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_clear(handle: i64) {
    widgets::canvas::clear(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_begin_path(handle: i64) {
    widgets::canvas::begin_path(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_move_to(handle: i64, x: f64, y: f64) {
    widgets::canvas::move_to(handle, x, y);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_line_to(handle: i64, x: f64, y: f64) {
    widgets::canvas::line_to(handle, x, y);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_stroke(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
    line_width: f64,
) {
    widgets::canvas::stroke(handle, r, g, b, a, line_width);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_fill_gradient(
    handle: i64,
    r1: f64,
    g1: f64,
    b1: f64,
    a1: f64,
    r2: f64,
    g2: f64,
    b2: f64,
    a2: f64,
    direction: f64,
) {
    widgets::canvas::fill_gradient(handle, r1, g1, b1, a1, r2, g2, b2, a2, direction);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_set_fill_color(h: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::canvas::set_fill_color(h, r, g, b, a);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_set_stroke_color(h: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::canvas::set_stroke_color(h, r, g, b, a);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_set_line_width(h: i64, w: f64) {
    // HTML canvas keeps the previous width when the new one is not finite and positive.
    if w.is_finite() && w > 0.0 {
        widgets::canvas::set_line_width(h, w);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_fill_rect(h: i64, x: f64, y: f64, w: f64, ht: f64) {
    // HTML canvas ignores a fillRect with any non-finite argument.
    if [x, y, w, ht].iter().all(|v| v.is_finite()) {
        widgets::canvas::fill_rect(h, x, y, w, ht);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_stroke_rect(h: i64, x: f64, y: f64, w: f64, ht: f64) {
    // HTML canvas ignores a strokeRect with any non-finite argument.
    if [x, y, w, ht].iter().all(|v| v.is_finite()) {
        widgets::canvas::stroke_rect(h, x, y, w, ht);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_clear_rect(h: i64, x: f64, y: f64, w: f64, ht: f64) {
    // HTML canvas ignores a clearRect with any non-finite argument.
    if !(x.is_finite() && y.is_finite() && w.is_finite() && ht.is_finite()) {
        return;
    }
    widgets::canvas::clear_rect(h, x, y, w, ht);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_arc(h: i64, x: f64, y: f64, r: f64, sa: f64, ea: f64) {
    widgets::canvas::arc(h, x, y, r, sa, ea);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_close_path(h: i64) {
    widgets::canvas::close_path(h);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_fill(h: i64) {
    widgets::canvas::fill(h);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_stroke_path(h: i64) {
    widgets::canvas::stroke_path(h);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_fill_text(h: i64, ptr: i64, x: f64, y: f64) {
    widgets::canvas::fill_text(h, ptr as *const u8, x, y);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_set_font(h: i64, ptr: i64) {
    widgets::canvas::set_font(h, ptr as *const u8);
}

// =============================================================================
// Picker
// =============================================================================

// Issue #478 — Rich text editor (EditText + SpannableStringBuilder).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_create(w: f64, h: f64, cb: f64) -> i64 {
    widgets::rich_text::create(w, h, cb)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_set_string(h: i64, t: i64) {
    widgets::rich_text::set_string(h, t as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_get_string(h: i64) -> f64 {
    widgets::rich_text::get_string(h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_set_html(h: i64, html: i64) -> i64 {
    widgets::rich_text::set_html(h, html as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_get_html(h: i64) -> f64 {
    widgets::rich_text::get_html(h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_toggle_bold(h: i64) {
    widgets::rich_text::toggle_bold(h);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_toggle_italic(h: i64) {
    widgets::rich_text::toggle_italic(h);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_toggle_underline(h: i64) {
    widgets::rich_text::toggle_underline(h);
}

// Issue #516 — PdfView stubs. Android — PdfRenderer is a future
// iteration.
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

// Issue #517 — MapView via Google Maps SDK MapView (PerryBridge.kt).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_create(w: f64, h: f64) -> i64 {
    widgets::map_view::create(w, h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_set_region(
    h: i64,
    lat: f64,
    lon: f64,
    lat_span: f64,
    lon_span: f64,
) {
    widgets::map_view::set_region(h, lat, lon, lat_span, lon_span);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_add_pin(h: i64, lat: f64, lon: f64, title_ptr: i64) {
    widgets::map_view::add_pin(h, lat, lon, title_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_clear_pins(h: i64) {
    widgets::map_view::clear_pins(h);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_map_view_set_map_type(h: i64, style: i64) {
    widgets::map_view::set_map_type(h, style);
}

// Issue #477 — Command palette stubs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_register(_id: i64, _l: i64, _s: i64, _cb: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_unregister(_id: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_clear() {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_show() {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_hide() {}

// Issue #474 — Chart widget (PerryChartView, custom View.onDraw).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_create(kind: i64, w: f64, h: f64) -> i64 {
    widgets::chart::create(kind, w, h)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_add_data_point(h: i64, l: i64, v: f64) {
    widgets::chart::add_data_point(h, l as *const u8, v);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_clear_data(h: i64) {
    widgets::chart::clear_data(h);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_set_title(h: i64, t: i64) {
    widgets::chart::set_title(h, t as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_reload(h: i64) {
    widgets::chart::reload(h);
}

// Issue #481 — Calendar widget (android.widget.CalendarView).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_create(year: i64, month: i64, on_change: f64) -> i64 {
    widgets::calendar::create(year, month, on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_set_date(h: i64, y: i64, m: i64, d: i64) {
    widgets::calendar::set_date(h, y, m, d);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_get_selected_date(h: i64) -> f64 {
    widgets::calendar::get_selected_date(h)
}

// Issue #4772 — DatePicker widget (android.widget.DatePicker).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_create(year: i64, month: i64, on_change: f64) -> i64 {
    widgets::date_picker::create(year, month, on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_set_date(h: i64, y: i64, m: i64, d: i64) {
    widgets::date_picker::set_date(h, y, m, d);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_get_selected_date(h: i64) -> f64 {
    widgets::date_picker::get_selected_date(h)
}

/// TreeView (#480). Backed by `android.widget.ListView` with a flat
/// indented row layout — Android's `ExpandableListView` only supports two
/// levels, so deeper trees collapse into a depth-aware flat adapter.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_node_create(id_ptr: i64, label_ptr: i64) -> i64 {
    widgets::tree_view::node_create(id_ptr as *const u8, label_ptr as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_node_add_child(parent: i64, child: i64) {
    widgets::tree_view::node_add_child(parent, child);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_create(root: i64, on_select: f64) -> i64 {
    widgets::tree_view::create(root, on_select)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_expand_all(handle: i64) {
    widgets::tree_view::expand_all(handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_collapse_all(handle: i64) {
    widgets::tree_view::collapse_all(handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_get_selected_id(handle: i64) -> f64 {
    widgets::tree_view::get_selected_id(handle)
}

/// Combobox (#475). Backed by `android.widget.AutoCompleteTextView`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_create(initial_ptr: i64, on_change: f64) -> i64 {
    widgets::combobox::create(initial_ptr as *const u8, on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_add_item(handle: i64, value_ptr: i64) {
    widgets::combobox::add_item(handle, value_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_set_value(handle: i64, value_ptr: i64) {
    widgets::combobox::set_value(handle, value_ptr as *const u8);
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

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_picker_add_item(handle: i64, title_ptr: i64) {
    widgets::picker::add_item(handle, title_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_picker_set_selected(handle: i64, index: i64) {
    widgets::picker::set_selected(handle, index);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_picker_get_selected(handle: i64) -> i64 {
    widgets::picker::get_selected(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_create(on_change: f64) -> i64 {
    widgets::wheel_picker::create(on_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_add_item(handle: i64, title_ptr: i64) {
    widgets::wheel_picker::add_item(handle, title_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_set_selected(handle: i64, index: i64) {
    widgets::wheel_picker::set_selected(handle, index);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_get_selected(handle: i64) -> i64 {
    widgets::wheel_picker::get_selected(handle)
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
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_draw_image(
    h: i64,
    image: i64,
    sx: f64,
    sy: f64,
    sw: f64,
    sh: f64,
    dx: f64,
    dy: f64,
    dw: f64,
    dh: f64,
) {
    widgets::canvas::draw_image(h, image, sx, sy, sw, sh, dx, dy, dw, dh);
}
