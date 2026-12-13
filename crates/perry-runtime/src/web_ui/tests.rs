use super::perry_ui_button_create;
use crate::closure::{js_closure_alloc, ClosureHeader, JsFunctionInfo, JsThis};
use crate::codegen_abi::JsBody0;
use crate::web_state::{perry_web_callback_invoke, perry_web_dispose};
use crate::{gc, string, value};
use std::cell::{Cell, RefCell};

#[derive(Debug, PartialEq)]
enum Op {
    Create(i32, String),
    SetText(i32, String),
    Listen(i32, i32, i32),
}

thread_local! {
    static OPS: RefCell<Vec<Op>> = const { RefCell::new(Vec::new()) };
    static CLICKS: Cell<u32> = const { Cell::new(0) };
}

/// Records what the DOM host would have imported.
pub(super) mod sink {
    use super::{Op, OPS};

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
    let [Op::Create(created, tag), Op::SetText(texted, text), Op::Listen(listened, kind, id)] = ops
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
