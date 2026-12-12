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
    assert_ne!(original.to_bits(), moved.to_bits());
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

use crate::closure::{js_closure_alloc, ClosureHeader, JsFunctionInfo, JsThis};
use crate::codegen_abi::{JsBody0, JsBody1};
use std::cell::{Cell, RefCell};

thread_local! {
    static STATE: Cell<i64> = const { Cell::new(0) };
    static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn set_text(handle: i64, ptr: i64) {
    let text = string::string_as_str(ptr as *const _);
    EVENTS.with_borrow_mut(|events| events.push(format!("{handle}: {text}")));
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
fn button_dispatch_updates_bound_text_and_revokes_listener_handles() {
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
    assert_eq!(perry_web_callback_release(duplicate), 1);
    assert_eq!(roots(button), 1);
    assert_eq!(perry_web_callback_retain(42.0), 0);
    assert_eq!(perry_web_callback_invoke(state as i32), 0);
    gc::gc_collect_minor();
    assert_eq!(roots(button), 0);
    assert_eq!(perry_web_callback_invoke(id), 1);
    assert_eq!(EVENTS.take(), ["23: Count: 1.5 points"]);
    assert_eq!(perry_web_callback_release(id), 1);
    assert_eq!(perry_web_callback_release(id), 0);

    let other = callback(&CLICK);
    let next = perry_web_callback_retain(other);
    assert_eq!(perry_web_callback_invoke(id), 0);
    assert_eq!(roots(other), 1);
    perry_web_dispose();
    assert_eq!(roots(other), 0);
    let reattached = perry_web_callback_retain(other);
    assert!(reattached > 0);
    assert_eq!(perry_web_callback_invoke(next), 0);
    assert_eq!(perry_web_callback_release(reattached), 1);
    assert_eq!(roots(other), 0);
    perry_ui_state_set(state, 17.0);
    assert!(EVENTS.take().is_empty());
}
