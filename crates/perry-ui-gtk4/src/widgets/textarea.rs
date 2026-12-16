use super::input::{quietly, OnChange};
use gtk4::prelude::*;
use gtk4::{ScrolledWindow, TextBuffer, TextView};
/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::js;

fn text(buffer: &TextBuffer) -> String {
    let (start, end) = buffer.bounds();
    buffer.text(&start, &end, false).into()
}

/// Create a multi-line GtkTextView inside a GtkScrolledWindow with an onChange callback.
/// Returns a widget handle for the outer ScrolledWindow.
pub fn create(placeholder_ptr: *const u8, on_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let _placeholder = unsafe { str_from_header(placeholder_ptr) };

    let text_view = TextView::new();
    text_view.set_editable(true);
    text_view.set_wrap_mode(gtk4::WrapMode::Word);
    text_view.set_vexpand(true);
    text_view.set_hexpand(true);

    // Wrap in a ScrolledWindow for scrolling
    let scrolled = ScrolledWindow::new();
    scrolled.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scrolled.set_vexpand(true);
    scrolled.set_hexpand(true);
    scrolled.set_propagate_natural_height(true);
    scrolled.set_child(Some(&text_view));

    let on_change = OnChange::new(on_change);
    text_view
        .buffer()
        .connect_changed(move |buffer| on_change.call(|| js::string(&text(buffer))));

    // Register the ScrolledWindow as the widget (like macOS wraps NSTextView in NSScrollView)
    super::register_widget(scrolled.upcast())
}

/// Set the text content of a TextArea.
pub fn set_string(handle: i64, text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) };
    if let Some(widget) = super::get_widget(handle) {
        if let Some(scrolled) = widget.downcast_ref::<ScrolledWindow>() {
            if let Some(child) = scrolled.child() {
                if let Some(text_view) = child.downcast_ref::<TextView>() {
                    quietly(|| text_view.buffer().set_text(&text));
                }
            }
        }
    }
}

/// Get the text content of a TextArea as a StringHeader pointer.
pub fn get_string(handle: i64) -> *const u8 {
    if let Some(widget) = super::get_widget(handle) {
        if let Some(scrolled) = widget.downcast_ref::<ScrolledWindow>() {
            if let Some(child) = scrolled.child() {
                if let Some(text_view) = child.downcast_ref::<TextView>() {
                    return js::raw_string(&text(&text_view.buffer())) as *const u8;
                }
            }
        }
    }
    js::raw_string("") as *const u8
}
