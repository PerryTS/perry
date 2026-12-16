use crate::ffi::js_string_from_bytes;
use crate::*;

/// Create an app. title_ptr=raw string, width/height as f64.
/// Returns app handle (i64).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, width: f64, height: f64) -> i64 {
    app::app_create(title_ptr as *const u8, width, height)
}

/// Set the root widget of an app.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_body(app_handle: i64, root_handle: i64) {
    app::app_set_body(app_handle, root_handle);
}

/// Opt in to quitting when the final application window closes.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_quit_on_last_window_close(app_handle: i64, value: f64) {
    app::app_set_quit_on_last_window_close(app_handle, value);
}

/// Run the app event loop (blocks until window closes).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_run(app_handle: i64) {
    app::app_run(app_handle);
}

/// Set the application dock icon from a file path.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_icon(path_ptr: i64) {
    app::app_set_icon(path_ptr as *const u8);
}

/// Poll for pending file-open requests (from macOS Open With or argv).
/// Returns a StringHeader pointer (empty string if none pending).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_poll_open_file() -> i64 {
    let path = app::poll_open_file();
    if path.is_empty() {
        // Return empty string
        unsafe { js_string_from_bytes(std::ptr::null(), 0) as i64 }
    } else {
        unsafe { js_string_from_bytes(path.as_ptr(), path.len() as u32) as i64 }
    }
}

/// Register an external NSView (from a native library) as a Perry widget.
/// Returns widget handle usable with widgetAddChild, widgetSetWidth, etc.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_embed_nsview(nsview_ptr: i64) -> i64 {
    widgets::register_external_nsview(nsview_ptr)
}

/// A caption that also names `field` for a screen reader.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, field: i64) -> i64 {
    perry_ui_widget_set_accessibility_label(field, text_ptr);
    perry_ui_text_create(text_ptr)
}

/// Set the name a screen reader announces.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(handle: i64, text_ptr: i64) {
    widgets::set_accessibility_label(handle, text_ptr as *const u8);
}

/// A Link is its text; a click opens its URL.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, href_ptr: i64) -> i64 {
    let href = unsafe { perry_ffi::copy_string_from_raw(href_ptr as *const u8) };
    let handle = perry_ui_text_create(text_ptr);
    let open = perry_ui::link::open_link_callback(href, perry_system_open_url);
    widgets::set_on_click(handle, open);
    handle
}
/// Add a child as a floating overlay (not arranged in stack layout).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_overlay(parent_handle: i64, child_handle: i64) {
    widgets::add_overlay(parent_handle, child_handle);
}

/// Set the frame (position + size) of an overlay child.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_overlay_frame(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    widgets::set_overlay_frame(handle, x, y, w, h);
}

/// Create an AdBanner (#867). `unit_id_ptr` / `size_ptr` are string
/// headers (ad unit id + size key). On macOS this is a layout-only
/// placeholder — Google Mobile Ads ships no macOS SDK — sized to match
/// the real banner slot on iOS/Android. Returns widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_adbanner_create(unit_id_ptr: i64, size_ptr: i64) -> i64 {
    widgets::adbanner::create(unit_id_ptr as *const u8, size_ptr as *const u8)
}

/// Set an existing Toggle's on/off state (issue #5076). `on` is 0 for
/// off, non-zero for on.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_set_state(handle: i64, on: i64) {
    widgets::toggle::set_state(handle, on);
}

/// Set detachesHiddenViews on an NSStackView.
/// When flag=0, hidden views still participate in layout.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_stack_set_detaches_hidden(handle: i64, flag: i64) {
    widgets::set_detaches_hidden_views(handle, flag != 0);
}

/// Set distribution on an NSStackView.
/// 0 = Fill (default), 1 = FillEqually, 2 = FillProportionally,
/// 3 = EqualSpacing, 4 = EqualCentering, -1 = GravityAreas.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_stack_set_distribution(handle: i64, distribution: f64) {
    widgets::set_distribution(handle, distribution as i64);
}

/// Set alignment on an NSStackView.
/// For vertical stacks: Leading=5, CenterX=9, Width=7.
/// For horizontal stacks: CenterY=12, Top=3, Bottom=4.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_stack_set_alignment(handle: i64, alignment: f64) {
    widgets::set_alignment(handle, alignment as i64);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_letter_spacing(handle: i64, points: f64) {
    widgets::text::set_letter_spacing(handle, points);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_line_height(handle: i64, multiple: f64) {
    widgets::text::set_line_height(handle, multiple);
}

/// Set a Button's font family, retaining its current point size and weight.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_font_family(handle: i64, family_ptr: i64) {
    widgets::button::set_font_family(handle, family_ptr as *const u8);
}

/// Fill the available width up to a cap, centering the widget within it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_max_width(handle: i64, max_width: f64) {
    widgets::set_max_width(handle, max_width);
}

/// Set an SF Symbol image on a Button.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_image(handle: i64, name_ptr: i64, point_size: f64) {
    widgets::button::set_image(handle, name_ptr as *const u8, point_size);
}

/// Set the content tint color of a Button (for SF Symbol icon coloring).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_content_tint_color(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    widgets::button::set_content_tint_color(handle, r, g, b, a);
}
