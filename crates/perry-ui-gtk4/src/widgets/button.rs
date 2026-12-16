use gtk4::prelude::*;
use gtk4::Button;
use perry_ui::callback::Callback;
use perry_ui::geisterhand::{self, Event, Widget};

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a GtkButton with a label and closure callback.
pub fn create(label_ptr: *const u8, on_press: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let label = unsafe { str_from_header(label_ptr) };
    let button = Button::with_label(&label);

    let pressed = Callback::new(on_press);
    button.connect_clicked(move |_| pressed.run());

    let handle = super::register_widget(button.upcast());
    geisterhand::register(handle, Widget::Button, Event::Click, on_press, label_ptr);
    handle
}

/// Set whether a button has a visible border/frame.
pub fn set_bordered(handle: i64, bordered: bool) {
    if let Some(widget) = super::get_widget(handle) {
        if let Some(button) = widget.downcast_ref::<Button>() {
            if bordered {
                button.remove_css_class("flat");
            } else {
                button.add_css_class("flat");
            }
        }
    }
}

/// Set the title text of a button.
pub fn set_title(handle: i64, title_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };
    if let Some(widget) = super::get_widget(handle) {
        if let Some(button) = widget.downcast_ref::<Button>() {
            button.set_label(&title);
        }
    }
}

/// Set the tint color of a button's image/icon via CSS (mirrors set_corner_radius pattern).
pub fn set_content_tint_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(widget) = super::get_widget(handle) {
        let rgba = format!(
            "rgba({},{},{},{})",
            (r * 255.0) as u8,
            (g * 255.0) as u8,
            (b * 255.0) as u8,
            a
        );
        let class_name = format!("perry-ctc-{}", handle);
        widget.add_css_class(&class_name);
        let css = format!("button.{} image {{ color: {}; }}", class_name, rgba);
        let provider = gtk4::CssProvider::new();
        provider.load_from_data(&css);
        gtk4::style_context_add_provider_for_display(
            &widget.display(),
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
}

/// Set an icon image on the button. `name_ptr` is a StringHeader pointer naming
/// either an SF-Symbol-style name (which we map to the closest icon-naming-spec
/// fallback) or a freedesktop icon name (e.g. "document-open-symbolic"). GTK4
/// renders the icon to the button's child position; a label with `set_title`
/// remains alongside via the default GtkButton icon-and-label layout.
pub fn set_image(handle: i64, name_ptr: *const u8, _point_size: f64) {
    let name = unsafe { str_from_header(name_ptr) };
    if name.is_empty() {
        return;
    }
    if let Some(widget) = super::get_widget(handle) {
        if let Some(button) = widget.downcast_ref::<Button>() {
            button.set_icon_name(&name);
        }
    }
}

/// Reorder image relative to label. GTK4 no-op — GtkButton's child layout when
/// both icon-name and label are set is fixed (icon then label, horizontal); the
/// macOS positions (leading/trailing/above/below) don't map without a custom
/// child Box, which we punt on for now.
pub fn set_image_position(_handle: i64, _position: i64) {}

/// Set the text color of a button's label via CSS.
pub fn set_text_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(widget) = super::get_widget(handle) {
        let rgba = format!(
            "rgba({},{},{},{})",
            (r * 255.0) as u8,
            (g * 255.0) as u8,
            (b * 255.0) as u8,
            a
        );
        // Use display-level CSS with unique class to override flat button text color
        let class_name = format!("perry-tc-{}", handle);
        widget.add_css_class(&class_name);
        let css = format!(
            "button.{} label {{ color: {}; }}\n\
             button.{} {{ color: {}; }}",
            class_name, rgba, class_name, rgba
        );
        let provider = gtk4::CssProvider::new();
        provider.load_from_data(&css);
        gtk4::style_context_add_provider_for_display(
            &widget.display(),
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
}
