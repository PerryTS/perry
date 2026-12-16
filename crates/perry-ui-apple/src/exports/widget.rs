//! Setters every widget accepts.

use super::*;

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

/// Set a tooltip on a widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_tooltip(handle: i64, text_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    widgets::set_tooltip(handle, &unsafe { str_from_header(text_ptr as *const u8) });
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

/// Set the name a screen reader announces.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(handle: i64, text_ptr: i64) {
    widgets::set_accessibility_label(handle, text_ptr as *const u8);
}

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

perry_ui::export_styling!(crate::uikit);
perry_ui::export_pointer!(crate::input::pointer);
perry_ui::export_accessibility!(crate::uikit::accessibility);
