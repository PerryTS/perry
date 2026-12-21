//! The functions that the runtime's pump calls for each request. They call the exports of the
//! backend, so a request does what the program would.

use super::Reader;
use std::sync::OnceLock;

type Bytes = extern "C" fn(*mut usize) -> *mut u8;

unsafe extern "C" {
    pub(super) safe fn perry_geisterhand_pump();
    pub(super) fn perry_geisterhand_register(
        handle: i64,
        widget: u8,
        event: u8,
        callback: f64,
        label: *const u8,
    );
    pub(super) fn perry_geisterhand_register_with_shortcut(
        handle: i64,
        widget: u8,
        event: u8,
        callback: f64,
        label: *const u8,
        shortcut: *const u8,
        shortcut_len: usize,
    );
    safe fn perry_geisterhand_register_state_set(f: extern "C" fn(i64, f64));
    safe fn perry_geisterhand_register_screenshot_capture(f: Bytes);
    safe fn perry_geisterhand_register_textfield_set_string(f: extern "C" fn(i64, i64));
    safe fn perry_geisterhand_register_scroll_set(f: extern "C" fn(i64, f64, f64));
    safe fn perry_geisterhand_register_read_value(f: extern "C" fn(i64, *mut usize) -> *mut u8);
    safe fn perry_geisterhand_register_query_tree(f: Bytes);
    safe fn perry_geisterhand_register_apply_style(f: extern "C" fn(i64, u32, f64, f64, f64, f64));

    safe fn perry_ui_screenshot_capture(len: *mut usize) -> *mut u8;
    safe fn perry_ui_state_set(state: i64, value: f64);
    safe fn perry_ui_textfield_set_string(handle: i64, text: i64);
    safe fn perry_ui_widget_set_background_color(handle: i64, r: f64, g: f64, b: f64, a: f64);
    safe fn perry_ui_text_set_color(handle: i64, r: f64, g: f64, b: f64, a: f64);
    safe fn perry_ui_widget_set_border_color(handle: i64, r: f64, g: f64, b: f64, a: f64);
    safe fn perry_ui_widget_set_border_width(handle: i64, width: f64);
    safe fn perry_ui_widget_set_corner_radius(handle: i64, radius: f64);
    safe fn perry_ui_widget_set_opacity(handle: i64, alpha: f64);
    safe fn perry_ui_widget_set_edge_insets(
        handle: i64,
        top: f64,
        left: f64,
        bottom: f64,
        right: f64,
    );
    safe fn perry_ui_set_widget_hidden(handle: i64, hidden: i64);
    safe fn perry_ui_widget_set_enabled(handle: i64, enabled: i64);
}

static READER: OnceLock<Reader> = OnceLock::new();

pub(super) fn install(reader: Option<Reader>) {
    perry_geisterhand_register_state_set(perry_ui_state_set);
    perry_geisterhand_register_screenshot_capture(perry_ui_screenshot_capture);
    perry_geisterhand_register_textfield_set_string(perry_ui_textfield_set_string);
    perry_geisterhand_register_apply_style(apply_style);
    if let Some(reader) = reader {
        let _ = READER.set(reader);
        perry_geisterhand_register_scroll_set(scroll_to);
        perry_geisterhand_register_read_value(read_value);
        perry_geisterhand_register_query_tree(frames);
    }
}

extern "C" fn scroll_to(handle: i64, x: f64, y: f64) {
    if let Some(reader) = READER.get() {
        (reader.scroll_to)(handle, x, y);
    }
}

extern "C" fn read_value(handle: i64, len: *mut usize) -> *mut u8 {
    answer(len, READER.get().and_then(|reader| (reader.value)(handle)))
}

extern "C" fn frames(len: *mut usize) -> *mut u8 {
    answer(
        len,
        READER.get().map(|reader| super::json(&(reader.frames)())),
    )
}

fn answer(len: *mut usize, text: Option<String>) -> *mut u8 {
    let len = unsafe { &mut *len };
    *len = 0;
    text.map_or(std::ptr::null_mut(), |text| super::malloc_text(&text, len))
}

/// `property` is a `STYLE_*` of the runtime's `geisterhand_registry`.
extern "C" fn apply_style(handle: i64, property: u32, a: f64, b: f64, c: f64, d: f64) {
    let flag = i64::from(a != 0.0);
    match property {
        1 => perry_ui_widget_set_background_color(handle, a, b, c, d),
        2 => perry_ui_text_set_color(handle, a, b, c, d),
        3 => perry_ui_widget_set_border_color(handle, a, b, c, d),
        4 => perry_ui_widget_set_border_width(handle, a),
        5 => perry_ui_widget_set_corner_radius(handle, a),
        6 => perry_ui_widget_set_opacity(handle, a),
        7 => perry_ui_widget_set_edge_insets(handle, a, a, a, a),
        8 => perry_ui_set_widget_hidden(handle, flag),
        9 => perry_ui_widget_set_enabled(handle, flag),
        _ => {}
    }
}
