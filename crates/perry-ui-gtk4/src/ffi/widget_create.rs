// FFI: widget construction (Text, Button, stacks, TextField, Toggle, Slider, etc.).
use crate::widgets;

// =============================================================================
// Widget Creation
// =============================================================================

/// Embed an external GtkWidget (from a native FFI library) as a Perry widget.
/// The ptr is a raw GtkWidget pointer (as returned by hone_editor_nsview).
/// Returns a Perry widget handle usable with widgetAddChild, VStack, etc.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_embed_nsview(ptr: i64) -> i64 {
    eprintln!("[perry-ui] perry_ui_embed_nsview({:#x})", ptr);
    if ptr == 0 {
        eprintln!("[perry-ui] perry_ui_embed_nsview: null ptr, returning 0");
        return 0;
    }
    let widget: gtk4::Widget =
        unsafe { gtk4::glib::translate::from_glib_none(ptr as *mut gtk4::ffi::GtkWidget) };
    let handle = widgets::register_widget(widget);
    eprintln!("[perry-ui] perry_ui_embed_nsview -> handle {}", handle);
    handle
}

/// Create a Text label.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_create(text_ptr: i64) -> i64 {
    widgets::text::create(text_ptr as *const u8)
}

/// A caption that also names `field` for a screen reader.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, field: i64) -> i64 {
    let handle = perry_ui_text_create(text_ptr);
    widgets::set_labelled_by(field, handle);
    handle
}

/// Set the name a screen reader announces.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(handle: i64, text_ptr: i64) {
    widgets::set_accessibility_label(handle, text_ptr as *const u8);
}

/// Create a Button.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_create(label_ptr: i64, on_press: f64) -> i64 {
    widgets::button::create(label_ptr as *const u8, on_press)
}

/// A Link is its text; a click opens its URL.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, href_ptr: i64) -> i64 {
    use gtk4::prelude::*;
    let href = unsafe { perry_ffi::copy_string_from_raw(href_ptr as *const u8) };
    let handle = perry_ui_text_create(text_ptr);
    if let Some(widget) = widgets::get_widget(handle) {
        let gesture = gtk4::GestureClick::new();
        gesture.set_button(1);
        gesture.connect_pressed(move |_, n_press, _, _| {
            if n_press == 1 {
                perry_ui::link::open_link(&href, super::system_weather::perry_system_open_url);
            }
        });
        widget.add_controller(gesture);
    }
    handle
}
/// The router follows the browser's location and history, which exist on the web target
/// only: here navigation does nothing, no change is ever reported, and the path is "".
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_router_navigate(_path_ptr: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_router_on_change(_callback: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_router_current_path() -> i64 {
    perry_ffi::alloc_string("").as_raw() as i64
}

/// Create a VStack container.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vstack_create(spacing: f64) -> i64 {
    widgets::vstack::create(spacing)
}

/// Create an HStack container.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_hstack_create(spacing: f64) -> i64 {
    widgets::hstack::create(spacing)
}

/// Create a Spacer.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_spacer_create() -> i64 {
    widgets::spacer::create()
}

/// Create a Divider.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_divider_create() -> i64 {
    widgets::divider::create()
}

/// Create a TextField.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_create(placeholder_ptr: i64, on_change: f64) -> i64 {
    widgets::textfield::create(placeholder_ptr as *const u8, on_change)
}

/// Create a TextArea (multi-line text input).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textarea_create(placeholder_ptr: i64, on_change: f64) -> i64 {
    widgets::textarea::create(placeholder_ptr as *const u8, on_change)
}

/// Set the text content of a TextArea.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textarea_set_string(handle: i64, text_ptr: i64) {
    widgets::textarea::set_string(handle, text_ptr as *const u8);
}

/// Get the text content of a TextArea as a StringHeader pointer.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textarea_get_string(handle: i64) -> i64 {
    widgets::textarea::get_string(handle) as i64
}

/// Create a SecureField (password entry).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_securefield_create(placeholder_ptr: i64, on_change: f64) -> i64 {
    widgets::securefield::create(placeholder_ptr as *const u8, on_change)
}

/// Create a Toggle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_create(label_ptr: i64, on_change: f64) -> i64 {
    widgets::toggle::create(label_ptr as *const u8, on_change)
}

/// Create a Slider.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_slider_create(min: f64, max: f64, on_change: f64) -> i64 {
    // Codegen emits 3-arg `Slider(min, max, onChange)` per the TS surface.
    // Default initial value to `min` so users get a valid widget without
    // a 4th NaN-from-uninitialized-register arg corrupting GtkAdjustment.
    widgets::slider::create(min, max, min, on_change)
}

/// Create a ScrollView.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_create() -> i64 {
    widgets::scrollview::create()
}

/// Create a Canvas.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_create(width: f64, height: f64) -> i64 {
    widgets::canvas::create(width, height)
}

/// Create a Form container.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_form_create() -> i64 {
    widgets::form::create()
}

/// Create a Section with title.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_section_create(title_ptr: i64) -> i64 {
    widgets::form::section_create(title_ptr as *const u8)
}

/// The collapsible `<details>` exists on the web target only; here a Disclosure is a
/// Section, always expanded.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_disclosure_create(title_ptr: i64) -> i64 {
    perry_ui_section_create(title_ptr)
}

/// Create a ZStack (overlay container).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_zstack_create() -> i64 {
    widgets::zstack::create()
}

/// Create a SplitView (horizontal split-pane). Mirrors macOS
/// `perry_ui_splitview_create` (`NSSplitView`). On GTK4 backed by
/// `gtk::Paned` — supports exactly 2 children (vs N on macOS).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_splitview_create(left_width: f64) -> i64 {
    widgets::splitview::create(left_width)
}

/// Add a child to a SplitView. First call → start child, second →
/// end child, third+ → no-op + warning (GTK4 `Paned` cap).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_splitview_add_child(parent: i64, child: i64, index: f64) {
    widgets::splitview::add_child(parent, child, index as i64);
}

/// Create a LazyVStack.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_create(count: f64, render_closure: f64) -> i64 {
    widgets::lazyvstack::create(count, render_closure)
}

/// Update a LazyVStack with a new item count.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_update(handle: i64, count: i64) {
    widgets::lazyvstack::update(handle, count);
}

/// Set the uniform row height. GTK4 eager-renders rows so this is advisory —
/// it's stored but has no effect until GTK4 gets a virtualized backend.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_row_height(_handle: i64, _height: f64) {}

// Table (stub — not yet implemented on GTK4)
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_create(_row_count: f64, _col_count: f64, _render: f64) -> i64 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_column_header(_handle: i64, _col: i64, _title_ptr: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_column_width(_handle: i64, _col: i64, _width: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_update_row_count(_handle: i64, _count: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_on_row_select(_handle: i64, _callback: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_row(_handle: i64) -> i64 {
    -1
}

/// Create a ProgressView.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_progressview_create() -> i64 {
    widgets::progressview::create()
}

/// Set progress value (0.0-1.0, negative = indeterminate).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_progressview_set_value(handle: i64, value: f64) {
    widgets::progressview::set_value(handle, value);
}

// The macOS-only accessibility properties (role, value, hint, hidden, identifier,
// announcements) link as no-ops here so a program using them still builds.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_role(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_value(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_hint(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_hidden(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_identifier(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_accessibility_announce(_text: i64) {}
