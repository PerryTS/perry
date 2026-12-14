//! Widget semantics over a small host interface. `dom` is the web host.
use crate::ui_text_registry::{js_foreach_register, js_register_foreach_render_handler};
use crate::{array, builtins, closure, gc, value, web_state, StringHeader};

mod dom;
#[cfg(test)]
mod tests;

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
    fn set_gradient(node: i64, from: [f64; 4], to: [f64; 4], horizontal: bool);
    fn set_bordered(node: i64, bordered: bool);
    /// 1 underlines, 2 strikes through, anything else clears.
    fn set_decoration(node: i64, decoration: i64);
    /// `asset` is a symbol name, percent-encoded as one path segment.
    fn set_symbol(node: i64, asset: &[u8]);
}

/// Lends the bytes of a guest string to `write`, unless the pointer is null.
fn with_text(text: &gc::RuntimeHandle<'_>, write: impl FnOnce(&[u8])) {
    if text.get_raw_const_ptr::<StringHeader>().is_null() {
        return;
    }
    // SAFETY: every `write` here is a host call, which cannot reenter the guest.
    unsafe { text.with_string_bytes(write) };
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
    Web::set_gradient(widget, [r1, g1, b1, a1], [r2, g2, b2, a2], direction >= 0.5);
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

/// Replaces the container's children with `render(0..count)`.
extern "C" fn render_foreach(container: i64, render: f64, state: f64) {
    let scope = gc::RuntimeHandleScope::new();
    let render = scope.root_nanbox_f64(render);
    let count = row_count(state);
    Web::set_text(container, b"");
    for index in 0..count {
        let callee = value::js_nanbox_get_pointer(render.get_nanbox_f64());
        let child = closure::js_closure_call1(
            callee as *const closure::ClosureHeader,
            closure::plain_call_receiver(),
            f64::from(index),
        );
        let child = value::js_nanbox_get_pointer(child);
        if child != 0 {
            Web::append(container, child);
        }
    }
}

/// `js_foreach_register` for the web: native hosts install their render handler
/// at app startup, which the web has no hook for.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_foreach_register(synth_id: f64, container: i64, render: f64) {
    js_register_foreach_render_handler(render_foreach);
    js_foreach_register(synth_id, container, render);
}
