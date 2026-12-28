//! Widget semantics over a small host interface. `dom` is the web host.
use crate::ui_text_registry::{
    decode_jsvalue_string, js_foreach_register, js_navstack_register_route,
    js_register_foreach_render_handler, js_register_set_text_handler,
    js_register_widget_hidden_handler,
};
use crate::{StringHeader, array, builtins, closure, gc, value, web_state};
use perry_dispatch::ui_model::control_size::ControlSize;
use std::collections::BTreeMap;

pub(crate) mod app;
mod camera;
mod canvas;
pub(crate) mod chrome;
mod dom;
pub(crate) mod events;
mod forms;
#[cfg(all(target_os = "wasi", target_env = "p1"))]
pub mod keyed;
mod lazy;
pub mod owners;
mod table;
#[cfg(test)]
mod tests;
mod webview;

type Web = dom::Dom;

#[derive(Clone, Copy)]
enum Kind {
    Button,
    SecureField,
    TextArea,
    Picker,
    PickerItem,
    Progress,
    Section,
    SectionTitle,
    ZStack,
    ScrollView,
    Symbol,
    Text,
    Column,
    Image,
    DateField,
}

#[derive(Clone, Copy)]
enum Event {
    Click,
    /// The payload is the control's whole text.
    Text,
    /// The payload is the selected index.
    Selection,
}

#[derive(Clone, Copy)]
enum Axis {
    Width,
    Height,
}

/// What a widget asks of its platform. No call reenters the guest, and text is
/// UTF-8 that the host copies before returning.
trait Host {
    /// A new detached node. A node handle is never zero.
    fn create(kind: Kind) -> i64;
    fn set_text(node: i64, text: &[u8]);
    fn set_placeholder(node: i64, text: &[u8]);
    /// Listener 0 is a rejected callback, which the host reports as a failure.
    fn add_listener(node: i64, event: Event, listener: i32);
    fn append(parent: i64, child: i64);
    /// Fixes the node's size on one axis.
    fn set_size(node: i64, axis: Axis, points: f64);
    /// Colours are RGBA in `0..=1`.
    /// `direction` is the CSS gradient line: `to bottom`, `to right` or `<n>deg`.
    fn set_gradient(node: i64, from: [f64; 4], to: [f64; 4], direction: &str);
    fn set_bordered(node: i64, bordered: bool);
    /// 1 underlines, 2 strikes through, anything else clears.
    fn set_decoration(node: i64, decoration: i64);
    /// `asset` is a symbol name, percent-encoded as one path segment.
    fn set_symbol(node: i64, asset: &[u8]);
    /// A row or column stack as `VStack` and `HStack` build it.
    fn create_stack(row: bool, spacing: f64) -> i64;
    /// An empty `value` removes the inline property.
    fn set_style(node: i64, name: &str, value: &str);
    /// On a composite control the attribute goes on the control inside.
    fn set_attribute(node: i64, name: &str, value: &[u8]);
    fn set_property(node: i64, name: &str, value: f64);
    fn property(node: i64, name: &str) -> f64;
    /// Children are counted without a section's or disclosure's title.
    fn insert(parent: i64, child: i64, index: f64);
    fn remove(parent: i64, child: i64);
    fn move_child(parent: i64, from: f64, to: f64);
    fn clear(parent: i64);
    /// Sizes every child again after its stack's distribution changed.
    fn restack(stack: i64);
    /// Replaces the children with `page`, keeping them for `pop_page`.
    fn push_page(node: i64, page: i64);
    fn pop_page(node: i64);
    /// Transitions a style from its current value, or `from` when unset.
    fn animate(node: i64, name: &str, from: &str, to: &str, seconds: f64);
    fn toast(message: &[u8]);
    /// Screen readers speak `message`; nothing shows on the page.
    fn announce(message: &[u8]);
}

/// Lends the bytes of a guest string to `write`, unless the pointer is null.
fn with_text(text: &gc::RuntimeHandle<'_>, write: impl FnOnce(&[u8])) {
    if text.with_const_ptr(|p: *const StringHeader| p.is_null()) {
        return;
    }
    // SAFETY: every `write` here is a host call, which cannot reenter the guest.
    unsafe { text.with_string_bytes(write) };
}

/// A table, list, camera or WebView reports what happened inside it as text.
pub(crate) fn on_widget_event(widget: i64, event: &str) {
    if !table::on_event(widget, event)
        && !lazy::on_event(widget, event)
        && !webview::on_event(widget, event)
    {
        camera::on_event(widget, event);
    }
}

/// A guest string's bytes, copied before anything can collect it.
fn copy(text: i64) -> Vec<u8> {
    if text == 0 {
        return Vec::new();
    }
    // SAFETY: the UI ABI passes a live `StringHeader` for the call.
    unsafe { crate::string::OwnedStringBytes::copy_from_header(text as *const StringHeader) }
        .as_bytes()
        .to_vec()
}

/// A widget that reports to a guest callback.
fn control(
    kind: Kind,
    event: Event,
    state: web_state::Control,
    text: i64,
    write: fn(i64, &[u8]),
    callback: f64,
) -> i64 {
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(text as *const StringHeader);
    let listener = web_state::retain(callback, state);
    if listener == 0 {
        // Not a stray call: the host throws on listener 0, before it looks up node 0.
        Web::add_listener(0, event, 0);
        return 0;
    }
    let node = Web::create(kind);
    with_text(&text, |bytes| write(node, bytes));
    Web::add_listener(node, event, listener);
    web_state::attach(listener, node);
    node
}

fn text_input(kind: Kind, placeholder: i64, callback: f64) -> i64 {
    control(
        kind,
        Event::Text,
        web_state::Control::Text { widget: 0 },
        placeholder,
        Web::set_placeholder,
        callback,
    )
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_button_create(label: i64, callback: f64) -> i64 {
    control(
        Kind::Button,
        Event::Click,
        web_state::Control::Button,
        label,
        Web::set_text,
        callback,
    )
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_securefield_create(placeholder: i64, callback: f64) -> i64 {
    text_input(Kind::SecureField, placeholder, callback)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textarea_create(placeholder: i64, callback: f64) -> i64 {
    text_input(Kind::TextArea, placeholder, callback)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_picker_create(callback: f64) -> i64 {
    // An index is checked like a slider value: a number inside a range.
    let index = web_state::Control::Slider {
        min: 0.0,
        max: f64::from(i32::MAX),
    };
    control(
        Kind::Picker,
        Event::Selection,
        index,
        0,
        Web::set_text,
        callback,
    )
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_picker_add_item(picker: i64, title: i64) {
    let scope = gc::RuntimeHandleScope::new();
    let title = scope.root_string_ptr(title as *const StringHeader);
    let item = Web::create(Kind::PickerItem);
    with_text(&title, |bytes| Web::set_text(item, bytes));
    Web::append(picker, item);
}

/// Indeterminate: it takes no value.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_progressview_create() -> i64 {
    Web::create(Kind::Progress)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_section_create(title: i64) -> i64 {
    let scope = gc::RuntimeHandleScope::new();
    let title = scope.root_string_ptr(title as *const StringHeader);
    let section = Web::create(Kind::Section);
    with_text(&title, |bytes| {
        if !bytes.is_empty() {
            let heading = Web::create(Kind::SectionTitle);
            Web::set_text(heading, bytes);
            Web::append(section, heading);
        }
    });
    section
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_zstack_create() -> i64 {
    Web::create(Kind::ZStack)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_scrollview_create() -> i64 {
    Web::create(Kind::ScrollView)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_scrollview_set_child(scroll: i64, child: i64) {
    if child != 0 {
        // Replacing the text drops the previous content.
        Web::set_text(scroll, b"");
        Web::append(scroll, child);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_image_create_symbol(name: i64) -> i64 {
    let scope = gc::RuntimeHandleScope::new();
    let asset = builtins::js_encode_uri_component(value::js_nanbox_string(name));
    let asset = scope.root_string_ptr(asset as *const StringHeader);
    let node = Web::create(Kind::Symbol);
    with_text(&asset, |bytes| Web::set_symbol(node, bytes));
    node
}

/// Negative and non-finite sizes are ignored, as for `widgetSetMaxWidth`.
fn size(widget: i64, axis: Axis, points: f64) {
    if points.is_finite() && points >= 0.0 {
        Web::set_size(widget, axis, points);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_width(widget: i64, width: f64) {
    size(widget, Axis::Width, width);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_height(widget: i64, height: f64) {
    size(widget, Axis::Height, height);
}

/// As on macOS, a `direction` below 0.5 runs top to bottom, any other left to right.
#[cfg_attr(not(test), unsafe(no_mangle))]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn perry_ui_widget_set_background_gradient(
    widget: i64,
    r1: f64,
    g1: f64,
    b1: f64,
    a1: f64,
    r2: f64,
    g2: f64,
    b2: f64,
    a2: f64,
    direction: f64,
) {
    let line = if direction >= 0.5 {
        "to right"
    } else {
        "to bottom"
    };
    Web::set_gradient(widget, [r1, g1, b1, a1], [r2, g2, b2, a2], line);
}

/// `gradient.angle`: the CSS angle itself, 0 bottom to top, 90 left to right.
#[cfg_attr(not(test), unsafe(no_mangle))]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn perry_ui_widget_set_background_gradient_angle(
    widget: i64,
    r1: f64,
    g1: f64,
    b1: f64,
    a1: f64,
    r2: f64,
    g2: f64,
    b2: f64,
    a2: f64,
    angle: f64,
) {
    let line = format!("{}deg", crate::ui_gradient::css_angle(angle));
    Web::set_gradient(widget, [r1, g1, b1, a1], [r2, g2, b2, a2], &line);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_button_set_bordered(button: i64, bordered: f64) {
    Web::set_bordered(button, bordered != 0.0);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_text_set_decoration(text: i64, decoration: i64) {
    Web::set_decoration(text, decoration);
}

/// The row count of a `ForEach` state: a number, or the length of an array.
fn row_count(state: f64) -> u32 {
    if array::js_array_is_array(state).to_bits() == value::TAG_TRUE {
        array::js_array_length(value::js_nanbox_get_pointer(state) as *const array::ArrayHeader)
    } else {
        // The cast saturates, so NaN and negative counts render nothing.
        builtins::js_number_coerce(state) as u32
    }
}

/// Replaces the container's children with `render(0..count)`, each pass under a new owner so
/// the bindings its rows make end with the pass.
extern "C" fn render_foreach(container: i64, render: f64, state: f64) {
    let scope = gc::RuntimeHandleScope::new();
    let render = scope.root_nanbox_f64(render);
    let count = row_count(state);
    let owner = owners::begin_pass(container);
    Web::set_text(container, b"");
    crate::ui_text_registry::js_ui_owner_push(owner);
    for index in 0..count {
        let callee = value::js_nanbox_get_pointer(render.get_nanbox_f64());
        let child = closure::js_closure_call1(
            callee as *const closure::ClosureHeader,
            closure::plain_call_receiver(),
            f64::from(index),
        );
        let child = value::js_nanbox_get_pointer(child);
        if !owners::is_current(container, owner) {
            // The replacing pass owns the container now; what this row bound after the
            // replacement was recorded under the owner it already ended.
            owners::dispose(owner);
            break;
        }
        if child != 0 {
            Web::append(container, child);
        }
    }
    crate::ui_text_registry::js_ui_owner_pop();
}

/// `js_foreach_register` for the web: native hosts install their render handler
/// at app startup, which the web has no hook for.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_foreach_register(synth_id: f64, container: i64, render: f64) {
    js_register_foreach_render_handler(render_foreach);
    js_foreach_register(synth_id, container, render);
}

// Layout, widget tree, style, animation and navigation. A setter that the web
// has no rendering for is defined and does nothing, so its programs link.

fn stack_with_insets(row: bool, spacing: f64, [top, left, bottom, right]: [f64; 4]) -> i64 {
    let stack = Web::create_stack(row, spacing);
    let padding = format!("{top}px {right}px {bottom}px {left}px");
    Web::set_style(stack, "padding", &padding);
    stack
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_vstack_create_with_insets(
    spacing: f64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> i64 {
    stack_with_insets(false, spacing, [top, left, bottom, right])
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_hstack_create_with_insets(
    spacing: f64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> i64 {
    stack_with_insets(true, spacing, [top, left, bottom, right])
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_splitview_create() -> i64 {
    Web::create_stack(true, 0.0)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_splitview_add_child(split: i64, child: i64) {
    Web::append(split, child);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_frame_split_create(_left_width: f64) -> i64 {
    Web::create_stack(true, 0.0)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_frame_split_add_child(split: i64, child: i64) {
    Web::append(split, child);
}

/// The handle-based `ForEach(state, render)`.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_for_each_init(container: i64, state: i64, render: f64) {
    web_state::bind_rows(state, container, render, render_foreach);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_add_child_at(parent: i64, child: i64, index: f64) {
    Web::insert(parent, child, index);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_remove_child(parent: i64, child: i64) {
    Web::remove(parent, child);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_reorder_child(parent: i64, from: f64, to: f64) {
    Web::move_child(parent, from, to);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_clear_children(parent: i64) {
    Web::clear(parent);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_add_overlay(parent: i64, overlay: i64) {
    Web::set_style(overlay, "position", "absolute");
    Web::append(parent, overlay);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_overlay_frame(
    overlay: i64,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) {
    for (name, points) in [
        ("left", x),
        ("top", y),
        ("width", width),
        ("height", height),
    ] {
        Web::set_style(overlay, name, &format!("{points}px"));
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_match_parent_width(widget: i64) {
    Web::set_style(widget, "width", "100%");
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_match_parent_height(widget: i64) {
    Web::set_style(widget, "height", "100%");
}

/// Below 250 a widget takes its stack's free space, the more the lower it is.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_hugging(widget: i64, priority: f64) {
    Web::set_property(widget, "_perryHugging", priority);
    if priority < 250.0 {
        let flex = format!("{} 1 0%", 250.0 - priority.max(0.0));
        Web::set_style(widget, "flex", &flex);
        Web::set_style(widget, "min-width", "0");
    } else {
        Web::set_style(widget, "flex", "0 0 auto");
    }
}

/// `alignment` is an NSLayoutAttribute, as on macOS.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_stack_set_alignment(stack: i64, alignment: f64) {
    let align = match alignment as i64 {
        1 | 3 | 5 => "flex-start",
        2 | 4 | 6 => "flex-end",
        7 | 8 => "stretch",
        9 | 10 => "center",
        11 => "last baseline",
        12 => "first baseline",
        _ => return,
    };
    Web::set_style(stack, "align-items", align);
}

/// NSStackView distributions: 1 and 2 size the children, 3 and 4 space them.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_stack_set_distribution(stack: i64, distribution: f64) {
    Web::set_property(stack, "_perryDistribution", distribution);
    let justify = match distribution as i64 {
        3 => "space-between",
        4 => "space-around",
        _ => "",
    };
    Web::set_style(stack, "justify-content", justify);
    Web::restack(stack);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_stack_set_detaches_hidden(_stack: i64, _detaches: i64) {}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_scrollview_get_offset(scroll: i64) -> f64 {
    Web::property(scroll, "scrollTop")
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll: i64, _x: f64, y: f64) {
    Web::set_property(scroll, "scrollTop", y);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll: i64, _x: f64, y: f64) {
    Web::set_property(scroll, "scrollTop", y);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_image_create_file(path: i64) -> i64 {
    let scope = gc::RuntimeHandleScope::new();
    let path = scope.root_string_ptr(path as *const StringHeader);
    let image = Web::create(Kind::Image);
    with_text(&path, |bytes| Web::set_attribute(image, "src", bytes));
    image
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_image_set_size(image: i64, width: f64, height: f64) {
    for (name, points) in [("width", width), ("height", height)] {
        if points > 0.0 {
            Web::set_style(image, name, &format!("{points}px"));
        }
    }
}

fn color(widget: i64, property: &str, rgba: [f64; 4]) {
    Web::set_style(widget, property, &dom::rgba(rgba));
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_image_set_tint(image: i64, r: f64, g: f64, b: f64, a: f64) {
    color(image, "color", [r, g, b, a]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_button_set_text_color(button: i64, r: f64, g: f64, b: f64, a: f64) {
    color(button, "color", [r, g, b, a]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_button_set_content_tint_color(
    button: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    color(button, "color", [r, g, b, a]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_set_text_color(field: i64, r: f64, g: f64, b: f64, a: f64) {
    color(field, "color", [r, g, b, a]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_set_background_color(
    field: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    color(field, "background-color", [r, g, b, a]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_set_font_size(field: i64, size: f64) {
    Web::set_style(field, "font-size", &format!("{size}px"));
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_set_borderless(field: i64, borderless: f64) {
    let none = if borderless != 0.0 { "none" } else { "" };
    Web::set_style(field, "border", none);
    Web::set_style(field, "outline", none);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_button_set_title(button: i64, title: i64) {
    let scope = gc::RuntimeHandleScope::new();
    let title = scope.root_string_ptr(title as *const StringHeader);
    with_text(&title, |bytes| Web::set_text(button, bytes));
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_accessibility_label(widget: i64, label: i64) {
    let scope = gc::RuntimeHandleScope::new();
    let label = scope.root_string_ptr(label as *const StringHeader);
    with_text(&label, |bytes| {
        Web::set_attribute(widget, "aria-label", bytes)
    });
}

fn text_attribute(widget: i64, name: &str, text: i64) {
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(text as *const StringHeader);
    with_text(&text, |bytes| Web::set_attribute(widget, name, bytes));
}

/// ARIA has no role for static text, so `"text"` is ignored like an unknown name.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_accessibility_role(widget: i64, role: i64) {
    let scope = gc::RuntimeHandleScope::new();
    let role = scope.root_string_ptr(role as *const StringHeader);
    with_text(&role, |bytes| {
        let role: &[u8] = match bytes {
            b"image" => b"img",
            b"textfield" => b"textbox",
            b"button" | b"link" | b"checkbox" | b"radio" | b"slider" | b"list" | b"group" => bytes,
            _ => return,
        };
        Web::set_attribute(widget, "role", role);
    });
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_accessibility_value(widget: i64, text: i64) {
    text_attribute(widget, "aria-valuetext", text);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_accessibility_hint(widget: i64, text: i64) {
    text_attribute(widget, "aria-description", text);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_accessibility_hidden(widget: i64, hidden: i64) {
    let hidden: &[u8] = if hidden != 0 { b"true" } else { b"false" };
    Web::set_attribute(widget, "aria-hidden", hidden);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_accessibility_identifier(widget: i64, id: i64) {
    text_attribute(widget, "data-testid", id);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_accessibility_announce(text: i64) {
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(text as *const StringHeader);
    with_text(&text, Web::announce);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_control_size(widget: i64, size: i64) {
    let font = match ControlSize::from(size) {
        ControlSize::Mini => "0.75em",
        ControlSize::Small => "0.85em",
        ControlSize::Regular => "",
        ControlSize::Large => "1.2em",
    };
    Web::set_style(widget, "font-size", font);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_text_set_selectable(text: i64, selectable: f64) {
    let select = if selectable != 0.0 { "text" } else { "none" };
    Web::set_style(text, "-webkit-user-select", select);
    Web::set_style(text, "user-select", select);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_text_set_wraps(text: i64, _wraps: f64) {
    Web::set_style(text, "overflow-wrap", "break-word");
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_text_set_letter_spacing(text: i64, points: f64) {
    let spacing = if points == 0.0 {
        "normal".to_owned()
    } else {
        format!("{points}px")
    };
    Web::set_style(text, "letter-spacing", &spacing);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_text_set_line_height(text: i64, multiple: f64) {
    if multiple == 1.0 {
        Web::set_style(text, "line-height", "normal");
    } else if multiple > 0.0 {
        Web::set_style(text, "line-height", &multiple.to_string());
    }
}

/// Lines beyond `lines` are cut with an ellipsis; 0 removes the limit.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_text_set_number_of_lines(text: i64, lines: i64) {
    let clamp = if lines > 0 {
        Web::set_style(text, "display", "-webkit-box");
        Web::set_style(text, "-webkit-box-orient", "vertical");
        lines.to_string()
    } else {
        String::new()
    };
    Web::set_style(text, "-webkit-line-clamp", &clamp);
    Web::set_style(text, "overflow", if lines > 0 { "hidden" } else { "" });
}

/// 0 left, 1 right, 2 center, 3 justified, 4 natural.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_text_set_text_alignment(text: i64, alignment: i64) {
    let align = match alignment {
        1 => "right",
        2 => "center",
        3 => "justify",
        4 => "start",
        _ => "left",
    };
    Web::set_style(text, "text-align", align);
}

// Appearance colours, SF Symbols and image placement have no web rendering.

macro_rules! ignored_appearance_color {
    ($($name:ident),*) => {$(
        #[cfg_attr(not(test), unsafe(no_mangle))]
        #[allow(clippy::too_many_arguments)]
        pub extern "C" fn $name(
            _widget: i64,
            _r1: f64,
            _g1: f64,
            _b1: f64,
            _a1: f64,
            _r2: f64,
            _g2: f64,
            _b2: f64,
            _a2: f64,
        ) {
        }
    )*};
}

ignored_appearance_color!(
    perry_ui_text_set_dynamic_color,
    perry_ui_button_set_dynamic_content_tint_color,
    perry_ui_widget_set_dynamic_background_color,
    perry_ui_widget_set_dynamic_border_color
);

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_button_set_image(_button: i64, _name: i64, _points: f64) {}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_button_set_image_position(_button: i64, _position: i64) {}

enum Widget {
    Window {
        body: i64,
        toolbar: i64,
    },
    Toolbar {
        parent: Option<i64>,
        items: std::collections::BTreeSet<Vec<u8>>,
    },
    Canvas(canvas::Canvas),
    List(lazy::List),
    Table(table::Table),
    View(webview::View),
}

#[derive(Default)]
pub(crate) struct Widgets {
    pub(crate) owners: owners::Owners,
    nodes: BTreeMap<i64, Widget>,
    text_ids: BTreeMap<String, Vec<i64>>,
    images: BTreeMap<Vec<u8>, (i64, f64, f64)>,
    app_toolbar: i64,
}

impl Widgets {
    fn release_image(&mut self, url: &[u8], node: i64) {
        if self.images.get(url).is_some_and(|entry| entry.0 == node) {
            self.images.remove(url);
        }
    }

    pub(crate) fn remove(&mut self, node: i64) {
        self.nodes.remove(&node);
    }
}

fn register_widget(node: i64, state: Widget, listener: i32) {
    web_state::with_widgets(|w| w.nodes.insert(node, state));
    owners::on_widget_cleanup(move || web_state::remove_widget(node, listener));
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_animate_opacity(widget: i64, target: f64, seconds: f64) {
    Web::animate(widget, "opacity", "1", &target.to_string(), seconds);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_animate_position(widget: i64, dx: f64, dy: f64, seconds: f64) {
    let x = Web::property(widget, "_perryOffsetX") + dx;
    let y = Web::property(widget, "_perryOffsetY") + dy;
    Web::set_property(widget, "_perryOffsetX", x);
    Web::set_property(widget, "_perryOffsetY", y);
    let to = format!("translate({x}px, {y}px)");
    Web::animate(widget, "transform", "translate(0px, 0px)", &to, seconds);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_navstack_create() -> i64 {
    Web::create(Kind::Column)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_navstack_push(stack: i64, page: i64, _title: i64) {
    Web::push_page(stack, page);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_navstack_pop(stack: i64) {
    Web::pop_page(stack);
}

extern "C" fn set_route_hidden(widget: i64, hidden: i32) {
    web_state::set_hidden(widget, i64::from(hidden));
}

/// `js_navstack_register_route` for the web, which has no startup hook to
/// install the visibility handler from.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_navstack_register_route(synth_id: f64, name: f64, body: i64) {
    js_register_widget_hidden_handler(set_route_hidden);
    js_navstack_register_route(synth_id, name, body);
}

extern "C" fn set_text_by_id(id: *const u8, id_len: usize, text: *const u8, text_len: usize) {
    // SAFETY: the registry lends both strings for the duration of the call.
    let (id, text) = unsafe {
        (
            std::slice::from_raw_parts(id, id_len),
            std::slice::from_raw_parts(text, text_len),
        )
    };
    let id = String::from_utf8_lossy(id);
    let widgets = web_state::with_widgets(|w| w.text_ids.get(id.as_ref()).cloned());
    for widget in widgets.unwrap_or_default() {
        Web::set_text(widget, text);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_text_create_with_id(text: i64, id: i64) -> i64 {
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(text as *const StringHeader);
    let id = scope.root_string_ptr(id as *const StringHeader);
    let widget = Web::create(Kind::Text);
    with_text(&text, |bytes| Web::set_text(widget, bytes));
    with_text(&id, |bytes| {
        if !bytes.is_empty() {
            let id = String::from_utf8_lossy(bytes).into_owned();
            web_state::with_widgets(|w| w.text_ids.entry(id.clone()).or_default().push(widget));
            owners::on_widget_cleanup(move || {
                web_state::with_widgets(|w| {
                    if let Some(nodes) = w.text_ids.get_mut(&id) {
                        nodes.retain(|&node| node != widget);
                        if nodes.is_empty() {
                            w.text_ids.remove(&id);
                        }
                    }
                })
            });
        }
    });
    js_register_set_text_handler(set_text_by_id);
    widget
}

/// `showToast` for the web.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_show_toast(message: f64) {
    let message = if value::JSValue::from_bits(message.to_bits()).is_undefined()
        || value::JSValue::from_bits(message.to_bits()).is_null()
    {
        String::new()
    } else {
        decode_jsvalue_string(message)
    };
    Web::toast(message.as_bytes());
}
