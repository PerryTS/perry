use gtk4::prelude::*;
use gtk4::Button;
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    /// Map from button ID to closure pointer (f64 NaN-boxed)
    static BUTTON_CALLBACKS: RefCell<HashMap<usize, f64>> = RefCell::new(HashMap::new());
    static NEXT_BUTTON_ID: RefCell<usize> = RefCell::new(1);
}

pub(crate) fn scan_gtk4_button_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    BUTTON_CALLBACKS.with(|callbacks| {
        for callback in callbacks.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(callback);
        }
    });
}

unsafe extern "C" {
    fn js_closure_call0(closure: *const u8, this: perry_ffi::JsThis) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a GtkButton with a label and closure callback.
pub fn create(label_ptr: *const u8, on_press: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let label = unsafe { str_from_header(label_ptr) };
    let button = Button::with_label(&label);

    let callback_id = NEXT_BUTTON_ID.with(|id| {
        let mut id = id.borrow_mut();
        let current = *id;
        *id += 1;
        current
    });

    BUTTON_CALLBACKS.with(|cbs| {
        cbs.borrow_mut().insert(callback_id, on_press);
    });

    button.connect_clicked(move |_btn| {
        let closure_f64 = BUTTON_CALLBACKS.with(|cbs| cbs.borrow().get(&callback_id).copied());
        if let Some(closure_f64) = closure_f64 {
            let closure_ptr = unsafe { js_nanbox_get_pointer(closure_f64) };
            unsafe {
                js_closure_call0(closure_ptr as *const u8, perry_ffi::JsThis::UNDEFINED);
            }
        }
    });

    let handle = super::register_widget(button.upcast());
    #[cfg(feature = "geisterhand")]
    {
        unsafe extern "C" {
            fn perry_geisterhand_register(h: i64, wt: u8, ck: u8, cb: f64, lbl: *const u8);
        }
        unsafe {
            perry_geisterhand_register(handle, 0, 0, on_press, label_ptr);
        }
    }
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
