//! Text mutation / layout insets / ScrollView / Clipboard / Keyboard
//! shortcuts / text & button styling / focus & scroll-to. Originally
//! `lib.rs` lines 402-682 ("Phase A.1" – "Phase A.4" sections).

use crate::{app, catch_panic_void, clipboard, widgets};

unsafe extern "C" {
    fn __android_log_print(prio: i32, tag: *const u8, fmt: *const u8, ...) -> i32;
}

// =============================================================================
// Phase A.1: Text Mutation & Layout Control
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_string(handle: i64, text_ptr: i64) {
    widgets::text::set_string(handle, text_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vstack_create_with_insets(
    spacing: f64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> i64 {
    widgets::vstack::create_with_insets(spacing, top, left, bottom, right)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_hstack_create_with_insets(
    spacing: f64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> i64 {
    widgets::hstack::create_with_insets(spacing, top, left, bottom, right)
}

// =============================================================================
// Phase A.2: ScrollView, Clipboard & Keyboard Shortcuts
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_create() -> i64 {
    unsafe {
        __android_log_print(
            3,
            b"PerryJNI\0".as_ptr(),
            b"perry_ui_scrollview_create: called\0".as_ptr(),
        );
    }
    let h = widgets::scrollview::create();
    unsafe {
        __android_log_print(
            3,
            b"PerryJNI\0".as_ptr(),
            b"perry_ui_scrollview_create: returned handle=%lld\0".as_ptr(),
            h,
        );
    }
    h
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_child(scroll_handle: i64, child_handle: i64) {
    widgets::scrollview::set_child(scroll_handle, child_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_clipboard_read() -> f64 {
    clipboard::read()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_clipboard_write(text_ptr: i64) {
    clipboard::write(text_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_add_keyboard_shortcut(key_ptr: i64, modifiers: f64, callback: f64) {
    app::add_keyboard_shortcut(key_ptr as *const u8, modifiers, callback);
}

/// System Back handler (`onBackPressed`); see `crate::back`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_back(callback: f64) {
    crate::back::set_on_back(callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_register_global_hotkey(_key: i64, _mods: f64, _cb: f64) {}

// Continuous keyboard events (issue #1864). PerryActivity.dispatchKeyEvent
// bridges via `nativeDispatchKey` (see crate::keyboard); these setters just
// store handlers in the shared dispatcher.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_down(handle: i64, cb: f64) {
    crate::keyboard::set_on_key_down(handle, cb);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_up(handle: i64, cb: f64) {
    crate::keyboard::set_on_key_up(handle, cb);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_down(cb: f64) {
    crate::keyboard::set_on_key_down(0, cb);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_up(cb: f64) {
    crate::keyboard::set_on_key_up(0, cb);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_focus_widget(handle: i64) {
    crate::keyboard::focus_widget(handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_blur_widget(handle: i64) {
    crate::keyboard::blur_widget(handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_is_key_down(code: f64) -> i32 {
    let raw = code as i32;
    if !(0..=u16::MAX as i32).contains(&raw) {
        return 0;
    }
    if crate::keyboard::is_key_down(raw as u16) {
        1
    } else {
        0
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_current_modifiers() -> i32 {
    crate::keyboard::current_modifiers() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_app_icon(_path: i64) -> i64 {
    0
}

// =============================================================================
// Phase A.3: Text Styling & Button Styling
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    widgets::text::set_color(handle, r, g, b, a);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_size(handle: i64, size: f64) {
    widgets::text::set_font_size(handle, size);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_weight(handle: i64, size: f64, weight: f64) {
    widgets::text::set_font_weight(handle, size, weight);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_selectable(handle: i64, selectable: f64) {
    widgets::text::set_selectable(handle, selectable != 0.0);
}

/// Text decoration (issue #185 Phase B). 0=none, 1=underline, 2=strikethrough.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_decoration(handle: i64, decoration: i64) {
    widgets::text::set_decoration(handle, decoration);
}

/// Issue #707 — cap visible lines on a Text widget (TextView.setMaxLines).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_number_of_lines(handle: i64, lines: i64) {
    catch_panic_void("perry_ui_text_set_number_of_lines", || {
        widgets::text::set_number_of_lines(handle, lines)
    })
}
/// Issue #707 — truncation mode (TextView.setEllipsize).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_truncation_mode(handle: i64, mode: i64) {
    catch_panic_void("perry_ui_text_set_truncation_mode", || {
        widgets::text::set_truncation_mode(handle, mode)
    })
}

/// Issue #3621 — horizontal text alignment (TextView.setGravity).
/// `alignment`: 0=left, 1=right, 2=center, 3=justified, 4=natural.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_text_alignment(handle: i64, alignment: i64) {
    catch_panic_void("perry_ui_text_set_text_alignment", || {
        widgets::text::set_text_alignment(handle, alignment)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_bordered(handle: i64, bordered: f64) {
    widgets::button::set_bordered(handle, bordered != 0.0);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_title(handle: i64, title_ptr: i64) {
    widgets::button::set_title(handle, title_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_font_family(_handle: i64, _family_ptr: i64) {}

// =============================================================================
// Phase A.4: Focus & Scroll-To
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_focus(handle: i64) {
    widgets::textfield::focus(handle);
}

// The input type selects a browser keyboard (web only); a native field keeps its own.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_input_type(_handle: i64, _input_type: i64) {}

// Selection control is currently macOS-specific; retain the shared UI ABI.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_selection_range(_handle: i64, _start: f64, _end: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_start(_handle: i64) -> f64 {
    0.0
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_end(_handle: i64) -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll_handle: i64, child_handle: i64) {
    widgets::scrollview::scroll_to(scroll_handle, child_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_get_offset(scroll_handle: i64) -> f64 {
    widgets::scrollview::get_offset(scroll_handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll_handle: i64, offset: f64) {
    widgets::scrollview::set_offset(scroll_handle, offset);
}

// macOS Text spacing setters are harmless on this platform.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_letter_spacing(_handle: i64, _points: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_line_height(_handle: i64, _multiple: f64) {}
