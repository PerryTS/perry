use super::*;
use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis, js_closure_alloc};
use crate::codegen_abi::{JsBody0, JsBody1};
use crate::web_state::{
    perry_web_callback_invoke, perry_web_control_invoke, perry_web_dispose,
    perry_web_input_reserve, perry_web_text_invoke,
};
use crate::{gc, string, value};
use std::cell::{Cell, RefCell};

#[derive(Debug, PartialEq)]
enum Op {
    Create(i32, String),
    SetText(i32, String),
    Listen(i32, i32, i32),
    Attr(i32, String, String),
    Style(i32, String, String),
    Append(i64, i64),
    Announce(String),
}

thread_local! {
    static OPS: RefCell<Vec<Op>> = const { RefCell::new(Vec::new()) };
    static CLICKS: Cell<u32> = const { Cell::new(0) };
    static RECEIVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Records what the DOM host would have imported.
pub(super) mod sink {
    use super::{OPS, Op};

    unsafe fn text(ptr: *const u8, len: usize) -> String {
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        String::from_utf8(bytes.to_vec()).expect("UTF-8 slice")
    }

    fn record(op: Op) {
        OPS.with_borrow_mut(|ops| ops.push(op));
    }

    pub(crate) unsafe fn perry_dom_create(node: i32, tag: *const u8, len: usize) {
        record(Op::Create(node, unsafe { text(tag, len) }));
    }

    pub(crate) unsafe fn perry_dom_set_text(node: i32, ptr: *const u8, len: usize) {
        record(Op::SetText(node, unsafe { text(ptr, len) }));
    }

    pub(crate) unsafe fn perry_dom_listen(node: i32, kind: i32, listener: i32) {
        record(Op::Listen(node, kind, listener));
    }

    pub(crate) unsafe fn perry_dom_set_attribute(
        node: i32,
        name: *const u8,
        name_len: usize,
        value: *const u8,
        value_len: usize,
    ) {
        let (name, value) = unsafe { (text(name, name_len), text(value, value_len)) };
        record(Op::Attr(node, name, value));
    }

    pub(crate) unsafe fn perry_dom_set_style(
        node: i32,
        name: *const u8,
        name_len: usize,
        value: *const u8,
        value_len: usize,
    ) {
        let (name, value) = unsafe { (text(name, name_len), text(value, value_len)) };
        record(Op::Style(node, name, value));
    }

    pub(crate) unsafe fn perry_dom_set_property(_: i32, _: *const u8, _: usize, _: f64) {}

    pub(crate) unsafe fn perry_dom_get_property(_: i32, _: *const u8, _: usize) -> f64 {
        0.0
    }

    pub(crate) unsafe fn perry_dom_insert(_: i32, _: i32, _: f64) {}
    pub(crate) unsafe fn perry_dom_remove(_: i32, _: i32) {}
    pub(crate) unsafe fn perry_dom_move(_: i32, _: f64, _: f64) {}
    pub(crate) unsafe fn perry_dom_clear(_: i32) {}
    pub(crate) unsafe fn perry_dom_restack(_: i32) {}
    pub(crate) unsafe fn perry_dom_push_page(_: i32, _: i32) {}
    pub(crate) unsafe fn perry_dom_pop_page(_: i32) {}

    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn perry_dom_animate(
        _: i32,
        _: *const u8,
        _: usize,
        _: *const u8,
        _: usize,
        _: *const u8,
        _: usize,
        _: f64,
    ) {
    }

    pub(crate) unsafe fn perry_dom_toast(_: *const u8, _: usize) {}

    pub(crate) unsafe fn perry_dom_announce(ptr: *const u8, len: usize) {
        record(Op::Announce(unsafe { text(ptr, len) }));
    }

    pub(crate) unsafe fn perry_ui_vstack_create(_: f64) -> i64 {
        1
    }

    pub(crate) unsafe fn perry_ui_hstack_create(_: f64) -> i64 {
        2
    }

    pub(crate) unsafe fn perry_ui_widget_add_child(parent: i64, child: i64) {
        record(Op::Append(parent, child));
    }
}

extern "C" fn click(_: *const ClosureHeader, _: JsThis) -> f64 {
    CLICKS.set(CLICKS.get() + 1);
    0.0
}

static CLICK_INFO: JsFunctionInfo = JsFunctionInfo::of(click as JsBody0<ClosureHeader>);

fn roots(word: f64) -> usize {
    let mut count = 0;
    gc::image_visit_roots(&mut |bits| count += usize::from(bits == word.to_bits()));
    count
}

/// The listener ID of the one button `ops` describes.
fn listener(ops: &[Op], node: i64, label: &str) -> i32 {
    let node = i32::try_from(node).unwrap();
    let [
        Op::Create(created, tag),
        Op::SetText(texted, text),
        Op::Listen(listened, kind, id),
    ] = ops
    else {
        panic!("unexpected ops {ops:?}");
    };
    assert_eq!([*created, *texted, *listened], [node; 3]);
    assert_eq!((tag.as_str(), text.as_str(), *kind), ("button", label, 0));
    *id
}

#[test]
fn button_emits_primitives_and_roots_its_callback_once() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let callback = value::js_nanbox_pointer(js_closure_alloc(&CLICK_INFO, 0) as i64);
    let label = string::js_string_from_str("Añadir 🐟");
    let first = perry_ui_button_create(label as i64, callback);
    assert!(first >= i64::from(super::dom::FIRST_NODE));
    let first_id = listener(&OPS.take(), first, "Añadir 🐟");
    assert_eq!(roots(callback), 1);

    let second = perry_ui_button_create(string::js_string_from_str("") as i64, callback);
    assert_ne!(first, second);
    let second_id = listener(&OPS.take(), second, "");
    assert_ne!(first_id, second_id);
    assert_eq!(roots(callback), 1);

    gc::gc_collect_minor();
    assert_eq!(perry_web_callback_invoke(first_id), 1);
    assert_eq!(perry_web_callback_invoke(second_id), 1);
    assert_eq!(CLICKS.get(), 2);
    perry_web_dispose();
    assert_eq!(perry_web_callback_invoke(first_id), 0);
}

#[test]
fn button_rejects_a_non_function_before_creating_an_element() {
    let label = string::js_string_from_str("Broken");
    assert_eq!(perry_ui_button_create(label as i64, 42.0), 0);
    assert_eq!(OPS.take(), [Op::Listen(0, 0, 0)]);
}

extern "C" fn receive(_: *const ClosureHeader, _: JsThis, argument: f64) -> f64 {
    let text = crate::builtins::js_string_coerce(argument);
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(text);
    // SAFETY: copying the bytes allocates nothing on the guest heap.
    let copy =
        unsafe { text.with_string_bytes(|bytes| String::from_utf8_lossy(bytes).into_owned()) };
    RECEIVED.with_borrow_mut(|received| received.push(copy));
    0.0
}

static RECEIVE_INFO: JsFunctionInfo = JsFunctionInfo::of(receive as JsBody1<ClosureHeader>);

fn receiver() -> f64 {
    value::js_nanbox_pointer(js_closure_alloc(&RECEIVE_INFO, 0) as i64)
}

fn str_ptr(text: &str) -> i64 {
    string::js_string_from_str(text) as i64
}

fn listen(ops: &[Op]) -> (i32, i32) {
    let Some(Op::Listen(_, kind, listener)) = ops.last() else {
        panic!("unexpected ops {ops:?}");
    };
    (*kind, *listener)
}

fn node32(node: i64) -> i32 {
    i32::try_from(node).unwrap()
}

fn style(node: i64, name: &str, value: &str) -> Op {
    Op::Style(node32(node), name.into(), value.into())
}

fn attr(node: i64, name: &str, value: &str) -> Op {
    Op::Attr(node32(node), name.into(), value.into())
}

fn create(node: i64, tag: &str) -> Op {
    Op::Create(node32(node), tag.into())
}

#[test]
fn text_inputs_report_their_whole_text() {
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    for (make, tag) in [
        (
            perry_ui_securefield_create as extern "C" fn(i64, f64) -> i64,
            "input",
        ),
        (perry_ui_textarea_create, "textarea"),
    ] {
        let node = make(str_ptr("Secret…"), receiver());
        let ops = OPS.take();
        let (kind, listener) = listen(&ops);
        let mut expected = vec![create(node, tag)];
        if tag == "input" {
            expected.push(attr(node, "type", "password"));
        }
        expected.push(attr(node, "placeholder", "Secret…"));
        expected.push(Op::Listen(node32(node), 1, listener));
        assert_eq!((ops, kind), (expected, 1));

        let typed = "hunter2 🐟".as_bytes();
        let at = perry_web_input_reserve(typed.len());
        // SAFETY: the reservation is `typed.len()` writable bytes.
        unsafe { std::ptr::copy_nonoverlapping(typed.as_ptr(), at, typed.len()) };
        assert_eq!(perry_web_text_invoke(listener), 1);
        assert_eq!(RECEIVED.take(), ["hunter2 🐟"]);
    }
    perry_web_dispose();
}

#[test]
fn picker_lists_items_and_reports_the_selected_index() {
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let picker = perry_ui_picker_create(receiver());
    let ops = OPS.take();
    let (_, listener) = listen(&ops);
    assert_eq!(
        ops,
        [
            create(picker, "select"),
            Op::Listen(node32(picker), 2, listener)
        ]
    );

    perry_ui_picker_add_item(picker, str_ptr("Option A"));
    let ops = OPS.take();
    let Some(Op::Create(item, _)) = ops.first() else {
        panic!("unexpected ops {ops:?}");
    };
    let item = i64::from(*item);
    assert_eq!(
        ops,
        [
            create(item, "option"),
            Op::SetText(node32(item), "Option A".into()),
            Op::Append(picker, item),
        ]
    );

    assert_eq!(perry_web_control_invoke(listener, 2.0), 1);
    assert_eq!(perry_web_control_invoke(listener, -1.0), 0);
    assert_eq!(RECEIVED.take(), ["2"]);
    perry_web_dispose();
}

#[test]
fn controls_reject_a_non_function_before_creating_an_element() {
    let placeholder = str_ptr("Broken");
    assert_eq!(perry_ui_securefield_create(placeholder, 42.0), 0);
    assert_eq!(perry_ui_textarea_create(placeholder, 42.0), 0);
    assert_eq!(perry_ui_picker_create(42.0), 0);
    assert_eq!(
        OPS.take(),
        [
            Op::Listen(0, 1, 0),
            Op::Listen(0, 1, 0),
            Op::Listen(0, 2, 0)
        ]
    );
}

#[test]
fn a_section_has_a_heading_only_when_titled() {
    let section = perry_ui_section_create(str_ptr("Personal"));
    let ops = OPS.take();
    let Some(Op::Create(heading, _)) = ops.iter().rfind(|op| matches!(op, Op::Create(..))) else {
        panic!("unexpected ops {ops:?}");
    };
    let heading = i64::from(*heading);
    assert_eq!(
        ops,
        [
            create(section, "fieldset"),
            style(section, "display", "flex"),
            style(section, "flex-direction", "column"),
            style(section, "gap", "8px"),
            create(heading, "legend"),
            Op::SetText(node32(heading), "Personal".into()),
            Op::Append(section, heading),
        ]
    );

    perry_ui_section_create(str_ptr(""));
    assert!(!OPS.take().iter().any(|op| matches!(op, Op::Append(..))));
}

#[test]
fn containers_layer_and_scroll() {
    let layers = perry_ui_zstack_create();
    assert_eq!(
        OPS.take(),
        [
            create(layers, "div"),
            style(layers, "display", "grid"),
            style(layers, "position", "relative"),
            style(layers, "flex", "1 1 0%"),
            attr(layers, "data-perry-zstack", ""),
        ]
    );

    let scroll = perry_ui_scrollview_create();
    assert_eq!(
        OPS.take(),
        [
            create(scroll, "div"),
            style(scroll, "overflow", "auto"),
            style(scroll, "flex", "1 1 0%"),
            style(scroll, "min-height", "0"),
        ]
    );

    perry_ui_scrollview_set_child(scroll, 0);
    assert_eq!(OPS.take(), []);
    perry_ui_scrollview_set_child(scroll, layers);
    assert_eq!(
        OPS.take(),
        [
            Op::SetText(node32(scroll), String::new()),
            Op::Append(scroll, layers),
        ]
    );
}

#[test]
fn replacing_scroll_content_keeps_the_callbacks() {
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();
    let callback = value::js_nanbox_pointer(js_closure_alloc(&CLICK_INFO, 0) as i64);
    let scroll = perry_ui_scrollview_create();
    OPS.take();
    let button = perry_ui_button_create(str_ptr("press"), callback);
    let id = listener(&OPS.take(), button, "press");
    perry_ui_scrollview_set_child(scroll, button);
    perry_ui_scrollview_set_child(scroll, perry_ui_zstack_create());
    OPS.take();

    // Only disposal releases: the detached button is still rooted and callable.
    gc::gc_collect_minor();
    assert_eq!(perry_web_callback_invoke(id), 1);
    perry_web_dispose();
    assert_eq!(perry_web_callback_invoke(id), 0);
}

#[test]
fn a_fixed_size_pins_one_axis_and_ignores_invalid_values() {
    for invalid in [-1.0, f64::NAN, f64::INFINITY] {
        perry_ui_widget_set_width(7, invalid);
        perry_ui_widget_set_height(7, invalid);
    }
    assert_eq!(OPS.take(), []);

    perry_ui_widget_set_width(7, 32.5);
    assert_eq!(
        OPS.take(),
        [
            style(7, "margin-left", ""),
            style(7, "margin-right", ""),
            style(7, "width", "32.5px"),
            style(7, "min-width", "32.5px"),
            style(7, "max-width", "32.5px"),
        ]
    );
    perry_ui_widget_set_height(7, 0.0);
    assert_eq!(
        OPS.take(),
        [
            style(7, "height", "0px"),
            style(7, "min-height", "0px"),
            style(7, "max-height", "0px"),
        ]
    );
}

#[test]
fn a_gradient_runs_down_unless_the_direction_says_across() {
    for (direction, side) in [(0.0, "bottom"), (1.0, "right"), (90.0, "right")] {
        perry_ui_widget_set_background_gradient(
            7, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.5, direction,
        );
        let css = format!("linear-gradient(to {side},rgba(255,0,0,1),rgba(0,0,255,0.5))");
        assert_eq!(OPS.take(), [style(7, "background-image", &css)]);
    }
}

#[test]
fn a_gradient_angle_is_the_css_angle_and_a_non_finite_one_runs_down() {
    for (angle, line) in [
        (0.0, "0deg"),
        (45.0, "45deg"),
        (-90.0, "-90deg"),
        (450.0, "450deg"),
        (f64::NAN, "180deg"),
        (f64::INFINITY, "180deg"),
    ] {
        perry_ui_widget_set_background_gradient_angle(
            7, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.5, angle,
        );
        let css = format!("linear-gradient({line},rgba(255,0,0,1),rgba(0,0,255,0.5))");
        assert_eq!(OPS.take(), [style(7, "background-image", &css)]);
    }
}

#[test]
fn a_symbol_masks_the_current_colour_with_its_encoded_asset() {
    let symbol = perry_ui_image_create_symbol(str_ptr("a b/\"c"));
    let ops = OPS.take();
    assert_eq!(ops[0], create(symbol, "span"));
    assert!(ops.contains(&style(symbol, "background-color", "currentColor")));
    assert!(ops.contains(&attr(symbol, "aria-hidden", "true")));
    let url = "url(\"symbols/a%20b%2F%22c.svg\")";
    assert!(ops.contains(&style(symbol, "mask-image", url)));
    assert!(ops.contains(&style(symbol, "-webkit-mask-image", url)));
}

#[test]
fn a_progress_view_is_indeterminate() {
    let progress = perry_ui_progressview_create();
    assert_eq!(OPS.take(), [create(progress, "progress")]);
}

#[test]
fn borders_and_text_decorations_are_single_styles() {
    perry_ui_button_set_bordered(7, 0.0);
    perry_ui_button_set_bordered(7, 1.0);
    for decoration in [1, 2, 0] {
        perry_ui_text_set_decoration(7, decoration);
    }
    assert_eq!(
        OPS.take(),
        [
            style(7, "border", "none"),
            style(7, "border", ""),
            style(7, "text-decoration", "underline"),
            style(7, "text-decoration", "line-through"),
            style(7, "text-decoration", "none"),
        ]
    );
}

#[test]
fn accessibility_setters_write_aria_attributes() {
    let node = perry_ui_zstack_create();
    OPS.take();
    for (name, role) in [("image", "img"), ("textfield", "textbox"), ("link", "link")] {
        perry_ui_widget_set_accessibility_role(node, str_ptr(name));
        assert_eq!(OPS.take(), [attr(node, "role", role)]);
    }
    perry_ui_widget_set_accessibility_role(node, str_ptr("text"));
    perry_ui_widget_set_accessibility_role(node, str_ptr("no-such-role"));
    assert_eq!(OPS.take(), []);

    perry_ui_widget_set_accessibility_value(node, str_ptr("3 of 5"));
    perry_ui_widget_set_accessibility_hint(node, str_ptr("Opens the page"));
    perry_ui_widget_set_accessibility_identifier(node, str_ptr("go-button"));
    perry_ui_widget_set_accessibility_hidden(node, 1);
    perry_ui_widget_set_accessibility_hidden(node, 0);
    perry_ui_accessibility_announce(str_ptr("Saved"));
    assert_eq!(
        OPS.take(),
        [
            attr(node, "aria-valuetext", "3 of 5"),
            attr(node, "aria-description", "Opens the page"),
            attr(node, "data-testid", "go-button"),
            attr(node, "aria-hidden", "true"),
            attr(node, "aria-hidden", "false"),
            Op::Announce("Saved".into()),
        ]
    );
}

#[test]
fn widget_lifetime_follows_count_and_keyed_rows() {
    use crate::ui_text_registry::{js_ui_owner_pop, js_ui_owner_push};
    perry_web_dispose();
    let pass = owners::begin_pass(901);
    let make_row = |owner| {
        js_ui_owner_push(owner);
        let text = perry_ui_text_create_with_id(str_ptr("row"), str_ptr("shared"));
        let toolbar = chrome::perry_ui_toolbar_create();
        js_ui_owner_pop();
        (text, toolbar)
    };
    let (_, first) = make_row(pass);
    let (text, second) = make_row(42);
    owners::begin_pass(901);
    web_state::with_widgets(|w| {
        assert!(!w.nodes.contains_key(&first));
        assert!(w.nodes.contains_key(&second));
        assert_eq!(w.text_ids["shared"], [text]);
    });
    owners::dispose(42);
    web_state::with_widgets(|w| {
        assert!(w.nodes.is_empty());
        assert!(w.text_ids.is_empty());
    });
    chrome::perry_ui_toolbar_create();
    perry_web_dispose();
    web_state::with_widgets(|w| assert!(w.nodes.is_empty()));
}
