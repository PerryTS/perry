//! Widget constructors.

use super::shared::perry_ui_text_create;
use crate::widgets;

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
