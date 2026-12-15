//! The web host: DOM elements behind write-only `env` imports.
use super::{Axis, Event, Host, Kind};
use std::sync::atomic::{AtomicI32, Ordering};

#[cfg(test)]
use super::tests::sink::{
    perry_dom_animate, perry_dom_announce, perry_dom_clear, perry_dom_create,
    perry_dom_get_property, perry_dom_insert, perry_dom_listen, perry_dom_move, perry_dom_pop_page,
    perry_dom_push_page, perry_dom_remove, perry_dom_restack, perry_dom_scroll_into_view,
    perry_dom_set_attribute, perry_dom_set_property, perry_dom_set_style, perry_dom_set_text,
    perry_dom_toast, perry_ui_hstack_create, perry_ui_vstack_create, perry_ui_widget_add_child,
};

// Each `(ptr, len)` is a UTF-8 slice.
#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn perry_dom_create(node: i32, tag: *const u8, tag_len: usize);
    fn perry_dom_set_text(node: i32, text: *const u8, text_len: usize);
    fn perry_dom_listen(node: i32, kind: i32, listener: i32);
    fn perry_dom_set_attribute(
        node: i32,
        name: *const u8,
        name_len: usize,
        value: *const u8,
        value_len: usize,
    );
    fn perry_dom_set_style(
        node: i32,
        name: *const u8,
        name_len: usize,
        value: *const u8,
        value_len: usize,
    );
    fn perry_dom_set_property(node: i32, name: *const u8, name_len: usize, value: f64);
    fn perry_dom_get_property(node: i32, name: *const u8, name_len: usize) -> f64;
    fn perry_dom_insert(parent: i32, child: i32, index: f64);
    fn perry_dom_remove(parent: i32, child: i32);
    fn perry_dom_move(parent: i32, from: f64, to: f64);
    fn perry_dom_clear(parent: i32);
    fn perry_dom_restack(stack: i32);
    fn perry_dom_push_page(node: i32, page: i32);
    fn perry_dom_pop_page(node: i32);
    fn perry_dom_animate(
        node: i32,
        name: *const u8,
        name_len: usize,
        from: *const u8,
        from_len: usize,
        to: *const u8,
        to_len: usize,
        seconds: f64,
    );
    fn perry_dom_scroll_into_view(node: i32);
    fn perry_dom_toast(text: *const u8, text_len: usize);
    fn perry_dom_announce(text: *const u8, text_len: usize);
    // The host's stacks and `widgetAddChild`, which compiled programs import too.
    fn perry_ui_vstack_create(spacing: f64) -> i64;
    fn perry_ui_hstack_create(spacing: f64) -> i64;
    fn perry_ui_widget_add_child(parent: i64, child: i64);
}

// The host keeps these nodes in the `ui_dom.js` handle table beside its own.
// Rust takes even IDs and `web-dom.js` makes the host take odd ones, so the two
// never meet. They must stay below `HANDLE_BAND_MAX`: a widget is a pointer-tagged value, and
// printing one above the band reads it as a heap address.
pub(super) const FIRST_NODE: i32 = 1 << 16;
static NEXT_NODE: AtomicI32 = AtomicI32::new(FIRST_NODE);

pub(super) fn rgba([r, g, b, a]: [f64; 4]) -> String {
    let byte = |channel: f64| (channel * 255.0) as u8;
    format!("rgba({},{},{},{a})", byte(r), byte(g), byte(b))
}

pub(super) struct Dom;

/// A new detached element with inline styles.
pub(super) fn element(tag: &str, styles: &[(&str, &str)]) -> i64 {
    let node = NEXT_NODE.fetch_add(2, Ordering::Relaxed);
    unsafe { perry_dom_create(node, tag.as_ptr(), tag.len()) };
    let node = i64::from(node);
    for (name, value) in styles {
        Dom::set_style(node, name, value);
    }
    node
}

impl Host for Dom {
    fn create(kind: Kind) -> i64 {
        let (tag, styles): (&str, &[(&str, &str)]) = match kind {
            Kind::Button => ("button", &[]),
            Kind::SecureField | Kind::DateField => ("input", &[]),
            Kind::TextArea => ("textarea", &[]),
            Kind::Picker => ("select", &[]),
            Kind::PickerItem => ("option", &[]),
            Kind::Progress => ("progress", &[]),
            Kind::Section => (
                "fieldset",
                &[
                    ("display", "flex"),
                    ("flex-direction", "column"),
                    ("gap", "8px"),
                ],
            ),
            Kind::SectionTitle => ("legend", &[]),
            // The host puts every child appended to a ZStack in one grid cell.
            Kind::ZStack => (
                "div",
                &[
                    ("display", "grid"),
                    ("position", "relative"),
                    ("flex", "1 1 0%"),
                ],
            ),
            Kind::ScrollView => (
                "div",
                &[
                    ("overflow", "auto"),
                    ("flex", "1 1 0%"),
                    ("min-height", "0"),
                ],
            ),
            Kind::Symbol => (
                "span",
                &[
                    ("display", "inline-block"),
                    ("flex-shrink", "0"),
                    ("width", "1em"),
                    ("height", "1em"),
                    ("background-color", "currentColor"),
                ],
            ),
            Kind::Text => ("span", &[]),
            Kind::Column => (
                "div",
                &[
                    ("display", "flex"),
                    ("flex-direction", "column"),
                    ("flex", "1 1 0%"),
                ],
            ),
            Kind::Image => ("img", &[("object-fit", "cover")]),
        };
        let node = element(tag, styles);
        match kind {
            Kind::SecureField => Self::set_attribute(node, "type", b"password"),
            Kind::DateField => Self::set_attribute(node, "type", b"date"),
            Kind::ZStack => Self::set_attribute(node, "data-perry-zstack", b""),
            Kind::Symbol => Self::set_attribute(node, "aria-hidden", b"true"),
            _ => {}
        }
        node
    }

    fn set_text(node: i64, text: &[u8]) {
        unsafe { perry_dom_set_text(node as i32, text.as_ptr(), text.len()) }
    }

    fn set_placeholder(node: i64, text: &[u8]) {
        Self::set_attribute(node, "placeholder", text);
    }

    fn add_listener(node: i64, event: Event, listener: i32) {
        // The kind tells the host which payload to read.
        let kind = match event {
            Event::Click => 0,
            Event::Text => 1,
            Event::Selection => 2,
        };
        unsafe { perry_dom_listen(node as i32, kind, listener) }
    }

    fn append(parent: i64, child: i64) {
        unsafe { perry_ui_widget_add_child(parent, child) }
    }

    fn set_size(node: i64, axis: Axis, points: f64) {
        let properties = match axis {
            Axis::Width => {
                // A fixed width replaces a `widgetSetMaxWidth` cap and its centering.
                Self::set_style(node, "margin-left", "");
                Self::set_style(node, "margin-right", "");
                ["width", "min-width", "max-width"]
            }
            Axis::Height => ["height", "min-height", "max-height"],
        };
        let length = format!("{points}px");
        for property in properties {
            Self::set_style(node, property, &length);
        }
    }

    fn set_gradient(node: i64, from: [f64; 4], to: [f64; 4], horizontal: bool) {
        let side = if horizontal { "right" } else { "bottom" };
        let gradient = format!("linear-gradient(to {side},{},{})", rgba(from), rgba(to));
        // Not the `background` shorthand, which would drop the background colour.
        Self::set_style(node, "background-image", &gradient);
    }

    fn set_bordered(node: i64, bordered: bool) {
        Self::set_style(node, "border", if bordered { "" } else { "none" });
    }

    fn set_decoration(node: i64, decoration: i64) {
        let line = match decoration {
            1 => "underline",
            2 => "line-through",
            _ => "none",
        };
        Self::set_style(node, "text-decoration", line);
    }

    fn set_symbol(node: i64, asset: &[u8]) {
        let asset = String::from_utf8_lossy(asset);
        let url = format!("url(\"symbols/{asset}.svg\")");
        for (property, value) in [
            ("image", url.as_str()),
            ("size", "contain"),
            ("repeat", "no-repeat"),
            ("position", "center"),
        ] {
            Self::set_style(node, &format!("-webkit-mask-{property}"), value);
            Self::set_style(node, &format!("mask-{property}"), value);
        }
    }

    fn create_stack(row: bool, spacing: f64) -> i64 {
        unsafe {
            if row {
                perry_ui_hstack_create(spacing)
            } else {
                perry_ui_vstack_create(spacing)
            }
        }
    }

    /// An empty value removes the inline property.
    fn set_style(node: i64, name: &str, value: &str) {
        unsafe {
            perry_dom_set_style(
                node as i32,
                name.as_ptr(),
                name.len(),
                value.as_ptr(),
                value.len(),
            )
        }
    }

    fn set_attribute(node: i64, name: &str, value: &[u8]) {
        unsafe {
            perry_dom_set_attribute(
                node as i32,
                name.as_ptr(),
                name.len(),
                value.as_ptr(),
                value.len(),
            )
        }
    }

    fn set_property(node: i64, name: &str, value: f64) {
        unsafe { perry_dom_set_property(node as i32, name.as_ptr(), name.len(), value) }
    }

    fn property(node: i64, name: &str) -> f64 {
        unsafe { perry_dom_get_property(node as i32, name.as_ptr(), name.len()) }
    }

    fn insert(parent: i64, child: i64, index: f64) {
        unsafe { perry_dom_insert(parent as i32, child as i32, index) }
    }

    fn remove(parent: i64, child: i64) {
        unsafe { perry_dom_remove(parent as i32, child as i32) }
    }

    fn move_child(parent: i64, from: f64, to: f64) {
        unsafe { perry_dom_move(parent as i32, from, to) }
    }

    fn clear(parent: i64) {
        unsafe { perry_dom_clear(parent as i32) }
    }

    fn restack(stack: i64) {
        unsafe { perry_dom_restack(stack as i32) }
    }

    fn push_page(node: i64, page: i64) {
        unsafe { perry_dom_push_page(node as i32, page as i32) }
    }

    fn pop_page(node: i64) {
        unsafe { perry_dom_pop_page(node as i32) }
    }

    fn animate(node: i64, name: &str, from: &str, to: &str, seconds: f64) {
        unsafe {
            perry_dom_animate(
                node as i32,
                name.as_ptr(),
                name.len(),
                from.as_ptr(),
                from.len(),
                to.as_ptr(),
                to.len(),
                seconds,
            )
        }
    }

    fn scroll_into_view(node: i64) {
        unsafe { perry_dom_scroll_into_view(node as i32) }
    }

    fn toast(message: &[u8]) {
        unsafe { perry_dom_toast(message.as_ptr(), message.len()) }
    }

    fn announce(message: &[u8]) {
        unsafe { perry_dom_announce(message.as_ptr(), message.len()) }
    }
}
