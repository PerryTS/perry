use super::*;
use crate::{gc, string, value};

fn boxed(text: &str) -> f64 {
    value::js_nanbox_string(string::js_string_from_str(text) as i64)
}

fn roots(word: f64) -> usize {
    let mut count = 0;
    gc::image_visit_roots(&mut |bits| count += usize::from(bits == word.to_bits()));
    count
}

#[test]
fn state_tracks_moved_strings_and_drops_replaced_and_released_values() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let original = boxed("before evacuation");
    let state = perry_ui_state_create(original);
    assert_eq!(roots(original), 1);
    gc::gc_collect_minor();
    let moved = perry_ui_state_get(state);
    assert!(
        crate::gc::kept_in_place(original.to_bits(), moved.to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let ptr = value::js_nanbox_get_string_pointer(moved);
    assert_ne!(ptr, 0);
    assert_eq!(string::string_as_str(ptr as *const _), "before evacuation");

    let next = boxed("replacement value");
    perry_ui_state_set(state, next);
    assert_eq!(roots(moved), 0);
    assert_eq!(perry_ui_state_get(state).to_bits(), next.to_bits());
    assert_eq!(roots(next), 1);
    assert_eq!(perry_web_state_release(state), 1);
    assert_eq!(roots(next), 0);
    let other = perry_ui_state_create(42.0);
    perry_ui_state_set(state, 1.0);
    assert_eq!(perry_ui_state_get(state).to_bits(), value::TAG_UNDEFINED);
    assert_eq!(perry_web_state_release(state), 0);
    assert_eq!(perry_ui_state_get(other), 42.0);
    assert_eq!(perry_web_state_release(other), 1);
}

use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis, js_closure_alloc};
use crate::codegen_abi::{JsBody0, JsBody1};
use std::cell::{Cell, RefCell};

pub(crate) fn set_value(handle: i64, ptr: i64) {
    let text = string::string_as_str(ptr as *const _);
    EVENTS.with_borrow_mut(|events| events.push(format!("{handle}= {text}")));
}

thread_local! {
    static STATE: Cell<i64> = const { Cell::new(0) };
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static ON_HIDDEN: Cell<Option<fn()>> = const { Cell::new(None) };
}

pub(super) fn set_text(handle: i64, ptr: i64) {
    let text = string::string_as_str(ptr as *const _);
    EVENTS.with_borrow_mut(|events| events.push(format!("{handle}: {text}")));
}

pub(crate) fn set_hidden(handle: i64, hidden: i64) {
    EVENTS.with_borrow_mut(|events| events.push(format!("{handle}: hidden={hidden}")));
    if let Some(action) = ON_HIDDEN.take() {
        action();
    }
}

#[test]
fn visibility_reloads_between_sinks_on_nested_write_and_disposal() {
    let state = perry_ui_state_create(0.0);
    STATE.set(state);
    ON_HIDDEN.set(Some(|| perry_ui_state_set(STATE.get(), 1.0)));
    perry_ui_state_bind_visibility(state, 11, 12);
    assert_eq!(
        EVENTS.take(),
        [
            "11: hidden=1",
            "11: hidden=0",
            "12: hidden=1",
            "12: hidden=1"
        ]
    );
    #[allow(
        clippy::redundant_closure,
        reason = "the callee is extern \"C\" and the slot holds a Rust fn"
    )]
    ON_HIDDEN.set(Some(|| perry_web_dispose()));
    perry_ui_state_set(state, 0.0);
    assert_eq!(EVENTS.take(), ["11: hidden=1"]);
    perry_ui_state_set(state, 1.0);
    assert!(EVENTS.take().is_empty());
}

#[test]
fn visibility_renders_both_branches_before_listeners_and_stops_on_release() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let state = perry_ui_state_create(boxed("initial string"));
    STATE.set(state);
    gc::gc_collect_minor();
    perry_ui_state_bind_visibility(-1, 1, 2);
    perry_ui_state_bind_visibility(state, 11, 12);
    perry_ui_state_bind_visibility(state, 13, 0);
    assert_eq!(
        EVENTS.take(),
        ["11: hidden=0", "12: hidden=1", "13: hidden=0"]
    );

    perry_ui_state_set(state, f64::from_bits(value::TAG_FALSE));
    assert_eq!(
        EVENTS.take(),
        ["11: hidden=1", "12: hidden=0", "13: hidden=1"]
    );
    perry_ui_state_on_change(state, callback(&COLLECT));
    perry_ui_state_on_change(state, callback(&OBSERVE));
    perry_ui_state_set(state, boxed("new string"));
    assert_eq!(
        EVENTS.take(),
        ["11: hidden=0", "12: hidden=1", "13: hidden=0", "new string"]
    );
    perry_ui_state_bind_visibility(state, 14, 15);
    perry_ui_state_set(state, 0.0);
    assert!(EVENTS.take().is_empty());
}

extern "C" fn click(_: *const ClosureHeader, _: JsThis) -> f64 {
    perry_ui_state_set(STATE.get(), 1.5);
    0.0
}

extern "C" fn collect(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
    gc::gc_collect_minor();
    0.0
}

extern "C" fn observe(_: *const ClosureHeader, _: JsThis, arg: f64) -> f64 {
    let text =
        string::with_string_value_bytes(arg, |bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_else(|| arg.to_string());
    EVENTS.with_borrow_mut(|events| events.push(text));
    perry_web_state_release(STATE.get());
    0.0
}

fn callback(info: &'static JsFunctionInfo) -> f64 {
    value::js_nanbox_pointer(js_closure_alloc(info, 0) as i64)
}

static CLICK: JsFunctionInfo = JsFunctionInfo::of(click as JsBody0<ClosureHeader>);
static COLLECT: JsFunctionInfo =
    JsFunctionInfo::of(collect as JsBody1<ClosureHeader>).with_declared(1);
static OBSERVE: JsFunctionInfo =
    JsFunctionInfo::of(observe as JsBody1<ClosureHeader>).with_declared(1);

#[test]
fn notification_reloads_moving_listeners_and_stops_on_reentrant_release() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let state = perry_ui_state_create(0.0);
    STATE.set(state);
    perry_ui_state_on_change(state, callback(&COLLECT));
    perry_ui_state_on_change(state, callback(&OBSERVE));
    perry_ui_state_on_change(state, callback(&OBSERVE));
    let message = boxed("callback argument");
    perry_ui_state_set(state, message);
    assert_eq!(EVENTS.take(), ["callback argument"]);
    assert_eq!(perry_web_state_release(state), 0);
}

#[test]
fn button_dispatch_updates_bound_text_and_dispose_revokes_listeners() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let state = perry_ui_state_create(0.0);
    STATE.set(state);
    let prefix = string::js_string_from_str("Count: ");
    let suffix = string::js_string_from_str(" points");
    perry_ui_state_bind_text_numeric(state, 23, prefix as i64, suffix as i64);
    assert_eq!(EVENTS.take(), ["23: Count: 0 points"]);
    let button = callback(&CLICK);
    let id = perry_web_callback_retain(button);
    assert!(id > 0);
    let duplicate = perry_web_callback_retain(button);
    assert_ne!(id, duplicate);
    assert_eq!(roots(button), 1);
    assert_eq!(perry_web_callback_retain(42.0), 0);
    assert_eq!(perry_web_callback_invoke(state as i32), 0);
    gc::gc_collect_minor();
    assert_eq!(roots(button), 1);
    assert!(
        crate::gc::kept_in_place(button, button),
        "the retained button listener is reached by the collection"
    );
    assert_eq!(perry_web_callback_invoke(id), 1);
    assert_eq!(EVENTS.take(), ["23: Count: 1.5 points"]);

    let other = callback(&CLICK);
    let next = perry_web_callback_retain(other);
    assert_eq!(roots(other), 1);
    perry_web_dispose();
    assert_eq!(perry_web_callback_invoke(id), 0);
    assert_eq!(roots(other), 0);
    let reattached = perry_web_callback_retain(other);
    assert!(reattached > 0);
    assert_eq!(perry_web_callback_invoke(next), 0);
    perry_web_dispose();
    assert_eq!(roots(other), 0);
    perry_ui_state_set(state, 17.0);
    assert!(EVENTS.take().is_empty());
}

extern "C" fn write_control(_: *const ClosureHeader, _: JsThis, arg: f64) -> f64 {
    perry_ui_state_set(STATE.get(), arg);
    0.0
}

#[test]
fn typed_events_survive_collection() {
    static WRITE: JsFunctionInfo =
        JsFunctionInfo::of(write_control as JsBody1<ClosureHeader>).with_declared(1);
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let state = perry_ui_state_create(42.0);
    STATE.set(state);
    let handler = callback(&WRITE);
    let toggle = retain(handler, Control::Toggle);
    let slider = retain(
        handler,
        Control::Slider {
            min: -2.0,
            max: 1.0,
        },
    );
    assert_eq!(roots(handler), 1);
    gc::gc_collect_minor();
    assert_eq!(roots(handler), 1);
    assert!(
        crate::gc::kept_in_place(handler, handler),
        "the control handler is reached by the collection"
    );
    assert_eq!(perry_web_callback_invoke(toggle), 0);
    assert_eq!(perry_web_control_invoke(toggle, 0.5), 0);
    assert_eq!(
        perry_web_control_invoke(slider, f64::from_bits(value::TAG_TRUE)),
        0
    );
    assert_eq!(perry_web_control_invoke(slider, 2.0), 0);
    assert_eq!(perry_ui_state_get(state), 42.0);
    for (input, expected) in [(1.0, value::TAG_TRUE), (0.0, value::TAG_FALSE)] {
        assert_eq!(perry_web_control_invoke(toggle, input), 1);
        assert_eq!(perry_ui_state_get(state).to_bits(), expected);
    }
    assert_eq!(perry_web_control_invoke(slider, -1.25), 1);
    assert_eq!(perry_ui_state_get(state), -1.25);
    perry_ui_state_on_change(state, callback(&OBSERVE));
    assert_eq!(perry_web_control_invoke(slider, 1.0), 1);
    assert_eq!(EVENTS.take(), ["1"]);
    assert_eq!(perry_web_state_release(state), 0);
    perry_web_dispose();
    assert_eq!(perry_web_control_invoke(slider, 0.0), 0);
}

fn type_into(id: i32, input: &[u8]) -> i32 {
    let at = perry_web_input_reserve(input.len());
    assert!(!at.is_null());
    // SAFETY: reserve returned `input.len()` initialized bytes.
    unsafe { std::ptr::copy_nonoverlapping(input.as_ptr(), at, input.len()) };
    perry_web_text_invoke(id)
}

fn current(state: i64) -> String {
    let mut text = Vec::new();
    string::with_string_value_bytes(perry_ui_state_get(state), |b| text.extend_from_slice(b));
    String::from_utf8(text).unwrap()
}

#[test]
fn text_events_are_guest_owned_and_drive_bound_fields() {
    static WRITE: JsFunctionInfo =
        JsFunctionInfo::of(write_control as JsBody1<ClosureHeader>).with_declared(1);
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let echoed = perry_ui_state_create(0.0);
    STATE.set(echoed);
    let bound = perry_ui_state_create(boxed("start"));
    let field = retain(callback(&WRITE), Control::Text { widget: 0 });
    attach(field, 7);
    EVENTS.take();
    perry_ui_state_bind_textfield(bound, 7);
    assert_eq!(EVENTS.take(), ["7= start"]);

    gc::gc_collect_minor();
    let typed = "h\u{e9}llo \u{1f980} and long enough for the heap";
    assert_eq!(type_into(field, typed.as_bytes()), 1);
    gc::gc_collect_minor();
    assert_eq!(current(echoed), typed);
    assert_eq!(current(bound), typed);
    assert_eq!(EVENTS.take(), [format!("7= {typed}")]);
    assert_eq!(type_into(field, b""), 1);
    assert_eq!(current(bound), "");

    perry_ui_state_set(bound, 5.0);
    assert_eq!(EVENTS.take(), ["7= ", "7= 5"]);
    assert_eq!(type_into(field, &[0xff]), 0);
    assert_eq!(perry_web_control_invoke(field, 1.0), 0);
    assert_eq!(perry_ui_state_get(bound), 5.0);
    perry_web_dispose();
    assert_eq!(type_into(field, b"late"), 0);
}

#[test]
fn completed_file_and_choice_controls_release_their_callbacks() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();

    let picked = callback(&CLICK);
    let file = retain(picked, Control::File { data: false });
    assert_eq!(perry_web_text_invoke(file), 1);
    assert_eq!(roots(picked), 0);
    assert_eq!(perry_web_text_invoke(file), 0);

    let chosen = callback(&CLICK);
    let buttons = [0, 1].map(|index| retain(chosen, Control::Choice { dialog: 7, index }));
    let other = retain(
        chosen,
        Control::Choice {
            dialog: 8,
            index: 0,
        },
    );
    assert_eq!(perry_web_callback_invoke(buttons[0]), 1);
    assert_eq!(perry_web_callback_invoke(buttons[0]), 0);
    assert_eq!(perry_web_callback_invoke(buttons[1]), 0);
    assert_eq!(perry_web_callback_invoke(other), 1);
    assert_eq!(roots(chosen), 0);
}
