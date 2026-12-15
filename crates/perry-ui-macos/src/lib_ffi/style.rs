use crate::*;

/// Add a child widget to a parent widget at a specific position.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_child_at(parent_handle: i64, child_handle: i64, index: f64) {
    widgets::add_child_at(parent_handle, child_handle, index as i64);
}

// =============================================================================
// Weather App Extensions
// =============================================================================

/// Set a recurring timer on the UI event loop.
/// Calls js_stdlib_process_pending() before each callback invocation.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_timer(_app_handle: i64, interval_ms: f64, callback: f64) {
    app::set_timer(interval_ms, callback);
}

/// Set a linear gradient background on any widget.
/// direction: 0=vertical (top→bottom), 1=horizontal (left→right)
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_background_gradient(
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
    widgets::set_background_gradient(handle, r1, g1, b1, a1, r2, g2, b2, a2, direction);
}

/// Set a solid background color on any widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_background_color(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    widgets::set_background_color(handle, r, g, b, a);
}

/// Set corner radius on any widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_corner_radius(handle: i64, radius: f64) {
    widgets::set_corner_radius(handle, radius);
}

/// Set border color on any widget via its CALayer.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_border_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::set_border_color(handle, r, g, b, a);
}

/// Set border width on any widget via its CALayer.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_border_width(handle: i64, width: f64) {
    widgets::set_border_width(handle, width);
}

/// Set drop shadow on any widget via its CALayer (issue #185 Phase B).
/// (r,g,b,a) is shadow color; alpha lands in `shadowOpacity`. `blur` is
/// `shadowRadius`; `(offset_x, offset_y)` is `shadowOffset` (positive y =
/// downward, matching HTML `box-shadow`).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_shadow(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
    blur: f64,
    offset_x: f64,
    offset_y: f64,
) {
    widgets::set_shadow(handle, r, g, b, a, blur, offset_x, offset_y);
}

/// Set edge insets (padding) on an NSStackView widget. No-op for other widget types.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_edge_insets(
    handle: i64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) {
    widgets::set_edge_insets(handle, top, left, bottom, right);
}

/// Set view opacity in [0.0, 1.0].
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_opacity(handle: i64, alpha: f64) {
    widgets::set_opacity(handle, alpha);
}

/// Set light/dark RGBA variants, resolved using the widget's macOS appearance.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_dynamic_background_color(
    handle: i64,
    lr: f64,
    lg: f64,
    lb: f64,
    la: f64,
    dr: f64,
    dg: f64,
    db: f64,
    da: f64,
) {
    widgets::dynamic_color::set_background(handle, [lr, lg, lb, la], [dr, dg, db, da]);
}

/// Set light/dark RGBA variants, resolved using the widget's macOS appearance.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_dynamic_border_color(
    handle: i64,
    lr: f64,
    lg: f64,
    lb: f64,
    la: f64,
    dr: f64,
    dg: f64,
    db: f64,
    da: f64,
) {
    widgets::dynamic_color::set_border(handle, [lr, lg, lb, la], [dr, dg, db, da]);
}

/// Set light/dark RGBA variants, resolved using the widget's macOS appearance.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_dynamic_color(
    handle: i64,
    lr: f64,
    lg: f64,
    lb: f64,
    la: f64,
    dr: f64,
    dg: f64,
    db: f64,
    da: f64,
) {
    widgets::dynamic_color::set_text(handle, [lr, lg, lb, la], [dr, dg, db, da]);
}

/// Set light/dark RGBA variants, resolved using the widget's macOS appearance.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_dynamic_content_tint_color(
    handle: i64,
    lr: f64,
    lg: f64,
    lb: f64,
    la: f64,
    dr: f64,
    dg: f64,
    db: f64,
    da: f64,
) {
    widgets::dynamic_color::set_button_tint(handle, [lr, lg, lb, la], [dr, dg, db, da]);
}
