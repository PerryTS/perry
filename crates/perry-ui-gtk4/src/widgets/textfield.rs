use super::input::{quietly, OnChange};
use gtk4::prelude::*;
use gtk4::{Editable, Entry, EventControllerFocus};
use perry_ui::callback::Callback;
use perry_ui::geisterhand::{self, Event, Widget};
use perry_ui::js;
use std::cell::RefCell;

thread_local! {
    /// Track every Entry handle we've created so blur_all() can iterate.
    static REGISTERED_ENTRIES: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Create an editable GtkEntry with a placeholder string and onChange callback.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let placeholder = unsafe { str_from_header(placeholder_ptr) };
    let entry = Entry::new();
    entry.set_placeholder_text(Some(&placeholder));

    let on_change_held = OnChange::new(on_change);
    entry.connect_changed(move |entry| on_change_held.call(|| js::string(&entry.text())));

    let handle = super::register_widget(entry.upcast());
    geisterhand::register(
        handle,
        Widget::TextField,
        Event::Change,
        on_change,
        placeholder_ptr,
    );
    REGISTERED_ENTRIES.with(|v| v.borrow_mut().push(handle));
    handle
}

/// Focus an editable text field.
pub fn focus(handle: i64) {
    if let Some(widget) = super::get_widget(handle) {
        if let Some(entry) = widget.downcast_ref::<Entry>() {
            entry.grab_focus();
        }
    }
}

/// Get the current text of a text field or a secure field, returning a NaN-boxed string.
pub fn get_string(handle: i64) -> i64 {
    if let Some(widget) = super::get_widget(handle) {
        if let Some(entry) = widget.dynamic_cast_ref::<Editable>() {
            return js::raw_string(&entry.text());
        }
    }
    js::raw_string("")
}

/// Set whether the text field is borderless (stub).
pub fn set_borderless(handle: i64, borderless: f64) {
    let _ = (handle, borderless);
}

/// Set the background color of the text field (stub).
pub fn set_background_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    let _ = (handle, r, g, b, a);
}

/// Set the font size of the text field (stub).
pub fn set_font_size(handle: i64, size: f64) {
    let _ = (handle, size);
}

/// Set the text color of the text field (stub).
pub fn set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    let _ = (handle, r, g, b, a);
}

/// Set the text of a text field or a secure field from a StringHeader pointer.
pub fn set_string_value(handle: i64, text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) };
    if let Some(widget) = super::get_widget(handle) {
        if let Some(entry) = widget.dynamic_cast_ref::<Editable>() {
            quietly(|| entry.set_text(&text));
        }
    }
}

/// Wire `on_submit(value)` to the GtkEntry "activate" signal (Enter key).
/// The callback receives the current text as a NaN-boxed string, matching the
/// macOS `setOnSubmit` shape.
pub fn set_on_submit(handle: i64, on_submit: f64) {
    if let Some(widget) = super::get_widget(handle) {
        if let Some(entry) = widget.downcast_ref::<Entry>() {
            let on_submit = Callback::new(on_submit);
            entry.connect_activate(move |entry| on_submit.call(|| js::string(&entry.text())));
        }
    }
}

/// Wire `on_focus()` to GtkEntry's focus-enter event via EventControllerFocus.
/// Fires when the field receives keyboard focus; matches macOS semantics.
pub fn set_on_focus(handle: i64, on_focus: f64) {
    if let Some(widget) = super::get_widget(handle) {
        if let Some(entry) = widget.downcast_ref::<Entry>() {
            let controller = EventControllerFocus::new();
            let on_focus = Callback::new(on_focus);
            controller.connect_enter(move |_| on_focus.run());
            entry.add_controller(controller);
        }
    }
}

/// Drop focus from every registered text field. Mirrors macOS `blurAll()` —
/// useful for "tap outside to dismiss keyboard" patterns. We hand focus to each
/// entry's parent root so nothing in the field tree retains it.
pub fn blur_all() {
    let handles: Vec<i64> = REGISTERED_ENTRIES.with(|v| v.borrow().clone());
    for handle in handles {
        if let Some(widget) = super::get_widget(handle) {
            if let Some(entry) = widget.downcast_ref::<Entry>() {
                if let Some(root) = entry.root() {
                    root.set_focus(None::<&gtk4::Widget>);
                }
            }
        }
    }
}
