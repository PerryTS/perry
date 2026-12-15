//! Setters every widget accepts.

use super::*;

/// Set border color on a widget via its CALayer.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_border_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::set_border_color(handle, r, g, b, a);
}

/// Set drop shadow on any widget via its CALayer (issue #185 Phase B).
/// Signature mirrors macOS: `(r,g,b,a)` shadow color (alpha → shadowOpacity
/// so a non-1 alpha doesn't double-multiply via the CGColor's alpha),
/// `blur` → shadowRadius, `(offset_x, offset_y)` → shadowOffset CGSize.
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
    if let Some(view) = widgets::get_widget(handle) {
        unsafe {
            let layer: *mut objc2::runtime::AnyObject = objc2::msg_send![&*view, layer];
            if !layer.is_null() {
                let cg_color = widgets::create_cg_color(r, g, b, 1.0);
                let _: () = objc2::msg_send![layer, setShadowColor: cg_color];
                unsafe extern "C" {
                    fn CGColorRelease(color: *mut std::ffi::c_void);
                }
                CGColorRelease(cg_color);
                let _: () = objc2::msg_send![layer, setShadowOpacity: a as f32];
                let _: () = objc2::msg_send![layer, setShadowRadius: blur];
                let offset = objc2_core_foundation::CGSize::new(offset_x, offset_y);
                let _: () = objc2::msg_send![layer, setShadowOffset: offset];
                // CALayer shadows are clipped by masksToBounds; ensure
                // off so corner-radius widgets still show shadow outside
                // the rounded edge.
                let _: () = objc2::msg_send![layer, setMasksToBounds: false];
            }
        }
    }
}

/// Set border width on a widget via its CALayer.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_border_width(handle: i64, width: f64) {
    widgets::set_border_width(handle, width);
}

/// Set edge insets (padding) on widgets with native content-inset support.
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

/// Set view opacity (alpha) in [0.0, 1.0].
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_opacity(handle: i64, alpha: f64) {
    widgets::set_opacity(handle, alpha);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_overlay(_parent_handle: i64, _child_handle: i64) {
    // Stub — iOS would use addSubview directly
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_overlay_frame(
    _handle: i64,
    _x: f64,
    _y: f64,
    _w: f64,
    _h: f64,
) {
    // Stub
}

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

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_corner_radius(handle: i64, radius: f64) {
    widgets::set_corner_radius(handle, radius);
}

/// Set the enabled state of a widget. enabled: 0=disabled, 1=enabled.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_enabled(handle: i64, enabled: i64) {
    widgets::set_enabled(handle, enabled != 0);
}

/// Set a tooltip on a widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_tooltip(handle: i64, text_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    widgets::set_tooltip(handle, &unsafe { str_from_header(text_ptr as *const u8) });
}

/// Set the control size of a widget. 0=regular, 1=small, 2=mini, 3=large.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_control_size(handle: i64, size: i64) {
    widgets::set_control_size(handle, size);
}

/// Set an on-hover callback for a widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_hover(handle: i64, callback: f64) {
    widgets::set_on_hover(handle, callback);
}

/// Set a single-tap handler for any widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_click(handle: i64, callback: f64) {
    widgets::set_on_click(handle, callback);
}

/// Set a double-click/tap handler for a widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_double_click(handle: i64, callback: f64) {
    widgets::set_on_double_click(handle, callback);
}

/// Continuous pointer events (issue #1868). Callback receives a
/// PointerEvent { x, y, button, pointerType: "touch" } object.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_down(handle: i64, callback: f64) {
    pointer::set_on_mouse_down(handle, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_up(handle: i64, callback: f64) {
    pointer::set_on_mouse_up(handle, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_move(handle: i64, callback: f64) {
    pointer::set_on_mouse_move(handle, callback);
}

/// Animate the opacity of a widget. `duration_secs` is in seconds.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_animate_opacity(handle: i64, target: f64, duration_secs: f64) {
    widgets::animate_opacity(handle, target, duration_secs);
}

/// Animate the position of a widget by delta. `duration_secs` is in seconds.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_animate_position(
    handle: i64,
    dx: f64,
    dy: f64,
    duration_secs: f64,
) {
    widgets::animate_position(handle, dx, dy, duration_secs);
}

/// Set the name a screen reader announces.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(handle: i64, text_ptr: i64) {
    widgets::set_accessibility_label(handle, text_ptr as *const u8);
}

/// Set the role a screen reader reports; a name outside the documented set is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_role(handle: i64, role_ptr: i64) {
    let role = unsafe { perry_ffi::copy_string_from_raw(role_ptr as *const u8) };
    widgets::accessibility::set_role(handle, &role);
}

/// Set the value a screen reader reads for a control.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_value(handle: i64, text_ptr: i64) {
    let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr as *const u8) };
    widgets::accessibility::set_value(handle, &text);
}

/// Set the hint a screen reader reads after the name.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_hint(handle: i64, text_ptr: i64) {
    let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr as *const u8) };
    widgets::accessibility::set_hint(handle, &text);
}

/// Set the identifier UI automation finds a widget by.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_identifier(handle: i64, id_ptr: i64) {
    let id = unsafe { perry_ffi::copy_string_from_raw(id_ptr as *const u8) };
    widgets::accessibility::set_identifier(handle, &id);
}

/// Hide (1) or show (0) a widget for screen readers only.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_hidden(handle: i64, hidden: i64) {
    widgets::accessibility::set_hidden(handle, hidden != 0);
}

/// Have the screen reader speak `text`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_accessibility_announce(text_ptr: i64) {
    let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr as *const u8) };
    widgets::accessibility::announce(&text);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_child(parent_handle: i64, child_handle: i64) {
    widgets::add_child(parent_handle, child_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_set_widget_hidden(handle: i64, hidden: i64) {
    widgets::set_hidden(handle, hidden != 0);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_clear_children(handle: i64) {
    widgets::clear_children(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_width(handle: i64, width: f64) {
    widgets::set_width(handle, width);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_height(handle: i64, height: f64) {
    widgets::set_height(handle, height);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_hugging(handle: i64, priority: f64) {
    widgets::set_hugging_priority(handle, priority);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_remove_child(parent_handle: i64, child_handle: i64) {
    widgets::remove_child(parent_handle, child_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_reorder_child(
    parent_handle: i64,
    from_index: f64,
    to_index: f64,
) {
    widgets::reorder_child(parent_handle, from_index as i64, to_index as i64);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_match_parent_width(handle: i64) {
    widgets::match_parent_width(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_match_parent_height(handle: i64) {
    widgets::match_parent_height(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_child_at(parent_handle: i64, child_handle: i64, index: f64) {
    widgets::add_child_at(parent_handle, child_handle, index as i64);
}

/// Responsive max-width is not implemented on this backend yet.
/// Export the shared ABI so portable perry/ui code continues to compile.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_max_width(_handle: i64, _max_width: f64) {}

/// Rich tooltip (issue #479). iOS — long-press to show, since hover
/// doesn't exist. `hover_delay_ms` is reinterpreted as the
/// UILongPressGestureRecognizer minimumPressDuration.
#[cfg(not(target_os = "tvos"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_rich_tooltip(
    handle: i64,
    content_handle: i64,
    hover_delay_ms: f64,
) {
    let ms = if hover_delay_ms.is_finite() && hover_delay_ms > 0.0 {
        hover_delay_ms as u32
    } else {
        0
    };
    widgets::rich_tooltip::set_rich_tooltip(handle, content_handle, ms);
}
