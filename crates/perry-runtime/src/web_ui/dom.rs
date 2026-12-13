//! The web host: DOM elements behind write-only `env` imports.
use super::{Axis, Event, Host, Kind};
use std::sync::atomic::{AtomicI32, Ordering};

#[cfg(test)]
use super::tests::sink::{
    perry_dom_create, perry_dom_listen, perry_dom_set_attribute, perry_dom_set_style,
    perry_dom_set_text, perry_ui_widget_add_child,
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
    // The host's `widgetAddChild`, which compiled programs import too.
    fn perry_ui_widget_add_child(parent: i64, child: i64);
}

// The host keeps these nodes in the `ui_dom.js` handle table, which counts from 1,
// so IDs from here up stay disjoint while the page holds fewer widgets than this.
pub(super) const FIRST_NODE: i32 = 1 << 30;
static NEXT_NODE: AtomicI32 = AtomicI32::new(FIRST_NODE);

fn attribute(node: i64, name: &str, value: &[u8]) {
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

/// An empty value removes the inline property.
fn style(node: i64, name: &str, value: &str) {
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

fn rgba([r, g, b, a]: [f64; 4]) -> String {
    let byte = |channel: f64| (channel * 255.0) as u8;
    format!("rgba({},{},{},{a})", byte(r), byte(g), byte(b))
}

pub(super) struct Dom;

impl Host for Dom {
    fn create(kind: Kind) -> i64 {
        let (tag, styles): (&str, &[(&str, &str)]) = match kind {
            Kind::Button => ("button", &[]),
            Kind::SecureField => ("input", &[]),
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
        };
        let node = NEXT_NODE.fetch_add(1, Ordering::Relaxed);
        unsafe { perry_dom_create(node, tag.as_ptr(), tag.len()) };
        let node = i64::from(node);
        for (name, value) in styles {
            style(node, name, value);
        }
        match kind {
            Kind::SecureField => attribute(node, "type", b"password"),
            Kind::ZStack => attribute(node, "data-perry-zstack", b""),
            Kind::Symbol => attribute(node, "aria-hidden", b"true"),
            _ => {}
        }
        node
    }

    fn set_text(node: i64, text: &[u8]) {
        unsafe { perry_dom_set_text(node as i32, text.as_ptr(), text.len()) }
    }

    fn set_placeholder(node: i64, text: &[u8]) {
        attribute(node, "placeholder", text);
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
                style(node, "margin-left", "");
                style(node, "margin-right", "");
                ["width", "min-width", "max-width"]
            }
            Axis::Height => ["height", "min-height", "max-height"],
        };
        let length = format!("{points}px");
        for property in properties {
            style(node, property, &length);
        }
    }

    fn set_gradient(node: i64, from: [f64; 4], to: [f64; 4], horizontal: bool) {
        let side = if horizontal { "right" } else { "bottom" };
        let gradient = format!("linear-gradient(to {side},{},{})", rgba(from), rgba(to));
        // Not the `background` shorthand, which would drop the background colour.
        style(node, "background-image", &gradient);
    }

    fn set_bordered(node: i64, bordered: bool) {
        style(node, "border", if bordered { "" } else { "none" });
    }

    fn set_decoration(node: i64, decoration: i64) {
        let line = match decoration {
            1 => "underline",
            2 => "line-through",
            _ => "none",
        };
        style(node, "text-decoration", line);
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
            style(node, &format!("-webkit-mask-{property}"), value);
            style(node, &format!("mask-{property}"), value);
        }
    }
}
