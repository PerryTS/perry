use gtk4::prelude::*;
use gtk4::ScrolledWindow;
use perry_ui::scroll_view;

/// Create a GtkScrolledWindow with vertical scrollbar. Returns widget handle.
pub fn create() -> i64 {
    crate::app::ensure_gtk_init();
    let scrolled = ScrolledWindow::new();
    scrolled.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    scrolled.set_vexpand(true);
    scrolled.set_hexpand(true);
    scrolled.set_propagate_natural_height(true);
    super::register_widget(scrolled.upcast())
}

/// Set the content child of a scroll view.
pub fn set_child(scroll_handle: i64, child_handle: i64) {
    if let (Some(scroll_widget), Some(child)) = (
        super::get_widget(scroll_handle),
        super::get_widget(child_handle),
    ) {
        if let Some(scrolled) = scroll_widget.downcast_ref::<ScrolledWindow>() {
            // Ensure child fills the viewport width (matches macOS ScrollView behavior)
            child.set_hexpand(true);
            child.set_halign(gtk4::Align::Fill);
            scrolled.set_child(Some(&child));
        }
    }
}

/// Get the vertical scroll offset.
pub fn get_offset(scroll_handle: i64) -> f64 {
    if let Some(scroll_widget) = super::get_widget(scroll_handle) {
        if let Some(scrolled) = scroll_widget.downcast_ref::<ScrolledWindow>() {
            return scrolled.vadjustment().value();
        }
    }
    0.0
}

/// Set the vertical scroll offset.
pub fn set_offset(scroll_handle: i64, offset: f64) {
    if let Some(scroll_widget) = super::get_widget(scroll_handle) {
        if let Some(scrolled) = scroll_widget.downcast_ref::<ScrolledWindow>() {
            scrolled.vadjustment().set_value(offset);
        }
    }
}

/// Issue #553 — fire `callback` once when the user scrolls within
/// `threshold_px` of the bottom of the inner content. Re-arms after the
/// user scrolls back up past the threshold. Backed by GtkAdjustment's
/// `value-changed` signal.
pub fn set_scroll_end_callback(scroll_handle: i64, callback: f64, threshold_px: f64) {
    let Some(scroll_widget) = super::get_widget(scroll_handle) else {
        return;
    };
    let Some(scrolled) = scroll_widget.downcast_ref::<ScrolledWindow>() else {
        return;
    };
    if !scroll_view::on_end(scroll_handle, callback, threshold_px) {
        return;
    }
    scrolled.vadjustment().connect_value_changed(move |adj| {
        let below = adj.upper() - adj.value() - adj.page_size();
        if let Some(callback) = scroll_view::scrolled(scroll_handle, below) {
            callback.run();
        }
    });
}
