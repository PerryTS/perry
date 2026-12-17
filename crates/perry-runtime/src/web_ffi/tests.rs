use super::*;
use crate::closure::{js_closure_alloc, JsFunctionInfo};
use crate::codegen_abi::{JsBody0, JsBody2};
use crate::{gc, string, value};

fn boxed(text: &str) -> f64 {
    value::js_nanbox_string(string::js_string_from_str(text) as i64)
}

fn text_of(word: f64) -> String {
    string::with_string_value_bytes(word, |bytes| String::from_utf8(bytes.to_vec()).unwrap())
        .expect("a string")
}

/// The held text. `address << 32 | length` packs a wasm32 address, so a native
/// test reads the buffer itself and checks only the length.
fn held(packed: u64) -> String {
    let text = TEXT.with(|text| String::from_utf8(text.borrow().clone()).unwrap());
    assert_eq!(packed as u32 as usize, text.len());
    text
}

fn roots(word: f64) -> usize {
    let mut count = 0;
    gc::image_visit_roots(&mut |bits| count += usize::from(bits == word.to_bits()));
    count
}

fn closure(info: &'static JsFunctionInfo) -> f64 {
    value::js_nanbox_pointer(js_closure_alloc(info, 0) as i64)
}

fn mark(value: f64) -> String {
    text_of(mark_functions(
        std::ptr::null(),
        JsThis::UNDEFINED,
        boxed(""),
        value,
    ))
}

fn call_with(id: i32, words: &[f64]) -> (i32, u64) {
    perry_web_ffi_arguments();
    for word in words {
        perry_web_ffi_argument(word.to_bits());
    }
    let result = perry_web_ffi_call(id);
    (perry_web_ffi_status(), result)
}

extern "C" fn pair(_: *const ClosureHeader, this: JsThis, a: f64, b: f64) -> f64 {
    if this.bits() == value::TAG_TRUE {
        b
    } else {
        a
    }
}
static PAIR: JsFunctionInfo = JsFunctionInfo::of(pair as JsBody2<ClosureHeader>).with_declared(2);

extern "C" fn range_error(_: *const ClosureHeader, _: JsThis) -> f64 {
    let error = crate::error::js_error_new_kind_from_value(2, boxed("bad \"range\""));
    crate::exception::throw_program_value(value::js_nanbox_pointer(error as i64))
}
static RANGE_ERROR: JsFunctionInfo = JsFunctionInfo::of(range_error as JsBody0<ClosureHeader>);

extern "C" fn seven(_: *const ClosureHeader, _: JsThis) -> f64 {
    crate::exception::throw_program_value(7.0)
}
static SEVEN: JsFunctionInfo = JsFunctionInfo::of(seven as JsBody0<ClosureHeader>);

#[test]
fn a_closure_keeps_one_id_and_marked_strings_round_trip() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let f = closure(&PAIR);
    let marker = mark(f);
    let (id, length) = marker
        .strip_prefix('\u{FDD0}')
        .unwrap()
        .split_once(',')
        .unwrap();
    assert_eq!(length, "2");
    let id: i32 = id.parse().unwrap();
    assert_eq!(roots(f), 1);
    gc::gc_collect_minor();
    let moved = super::closure(id).unwrap();
    assert_ne!(moved.to_bits(), f.to_bits());
    assert_eq!(mark(moved), marker);
    assert_eq!(perry_web_ffi_closure(id), moved.to_bits());

    assert_eq!(mark(boxed("\u{FDD0}x")), "\u{FDD0}\u{FDD0}x");
    assert_eq!(mark(boxed("plain")), "plain");
    let json = held(unsafe { perry_web_ffi_text(moved.to_bits()) });
    assert_eq!(json, format!("\"{marker}\""));

    assert_eq!(perry_web_ffi_release(id), 1);
    assert_eq!(perry_web_ffi_release(id), 0);
    assert_eq!(roots(moved), 0);
    assert_eq!(perry_web_ffi_closure(id), value::TAG_UNDEFINED);
    assert_eq!(call_with(id, &[]).0, 3);
    assert!(FUNCTIONS.with(|functions| functions.borrow().frames.is_empty()));
}

#[test]
fn a_call_passes_this_and_rooted_arguments() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let (id, _) = hand_out(closure(&PAIR)).unwrap();
    let first = boxed("the first argument, long enough for the heap");
    perry_web_ffi_arguments();
    perry_web_ffi_argument(value::TAG_UNDEFINED);
    perry_web_ffi_argument(first.to_bits());
    perry_web_ffi_argument(2f64.to_bits());
    gc::gc_collect_minor();
    let result = f64::from_bits(perry_web_ffi_call(id));
    assert_eq!(perry_web_ffi_status(), 0);
    assert_ne!(result.to_bits(), first.to_bits());
    assert_eq!(
        text_of(result),
        "the first argument, long enough for the heap"
    );

    let this = f64::from_bits(value::TAG_TRUE);
    assert_eq!(call_with(id, &[this, 1.0, 2.0]), (0, 2f64.to_bits()));
    // No `this` and no arguments: both read as `undefined`.
    assert_eq!(call_with(id, &[]), (0, value::TAG_UNDEFINED));
    assert_eq!(call_with(0, &[1.0]).0, 3);
    perry_web_ffi_release(id);
}

extern "C" fn collecting_name(_: *const ClosureHeader, _: JsThis) -> f64 {
    gc::gc_collect_minor();
    boxed("Moved")
}
static COLLECTING_NAME: JsFunctionInfo =
    JsFunctionInfo::of(collecting_name as JsBody0<ClosureHeader>);

#[test]
fn an_error_survives_a_collection_while_it_is_described() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let error = crate::error::js_error_new_kind_from_value(2, boxed("the message of the error"));
    let error = scope.root_nanbox_f64(value::js_nanbox_pointer(error as i64));
    let name = scope.root_nanbox_f64(boxed("name"));
    let getter = closure(&COLLECTING_NAME);
    crate::object::js_object_define_getter(error.get_nanbox_f64(), name.get_nanbox_f64(), getter);
    assert_eq!(
        String::from_utf8(describe(error.get_nanbox_f64())).unwrap(),
        r#"{"name":"Moved","message":"the message of the error"}"#
    );
}

#[test]
fn a_throw_reports_an_error_by_class_and_any_other_value_as_itself() {
    gc::register_runtime_handle_root_scanner_for_tests();
    let (error, _) = hand_out(closure(&RANGE_ERROR)).unwrap();
    let (status, packed) = call_with(error, &[value::TAG_UNDEFINED].map(f64::from_bits));
    assert_eq!(status, 2);
    assert_eq!(
        held(packed),
        r#"{"name":"RangeError","message":"bad \"range\""}"#
    );

    let (thrown, _) = hand_out(closure(&SEVEN)).unwrap();
    assert_eq!(call_with(thrown, &[]), (1, 7f64.to_bits()));
    assert!(FUNCTIONS.with(|functions| functions.borrow().frames.is_empty()));
    perry_web_ffi_release(error);
    perry_web_ffi_release(thrown);
}

/// A page whose object 1 is a promise and which records what it is told to release.
pub mod page {
    use crate::web_ffi::{hold, Settled};
    use std::cell::RefCell;

    crate::perry_thread_local! {
        pub static RELEASED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    }

    pub unsafe fn perry_page_string(page: u32) -> u64 {
        super::boxed(&format!("the page object number {page}")).to_bits()
    }
    pub unsafe fn perry_page_json(page: u32) -> i32 {
        if page == 1 {
            return -1;
        }
        hold(format!(r#"{{"page":{page}}}"#).as_bytes()) as u32 as i32
    }
    pub unsafe fn perry_page_thenable(page: u32) -> i32 {
        (page == 1) as i32
    }
    pub unsafe fn perry_page_await(_: u32, _: u32) {}
    pub unsafe fn perry_page_release(page: u32) {
        RELEASED.with(|released| released.borrow_mut().push(page));
    }
    pub unsafe fn perry_page_settled(_: *mut Settled) -> i32 {
        0
    }
    /// Page object 1 is a function; every page object has `name`, its text.
    pub unsafe fn perry_page_get(page: u32, key: u64) -> u64 {
        if super::text_of(f64::from_bits(key)) == "name" {
            return perry_page_string(page);
        }
        crate::value::TAG_UNDEFINED
    }
    pub unsafe fn perry_page_has(_: u32, key: u64) -> i32 {
        (super::text_of(f64::from_bits(key)) == "name") as i32
    }
    /// The page object's id plus the argument count, or minus it for `new`.
    pub unsafe fn perry_page_call(page: u32, _: u64, args: u64, construct: i32) -> u64 {
        let count = crate::web_ffi::perry_web_ffi_count(args) as f64;
        let sign = if construct != 0 { -1.0 } else { 1.0 };
        (page as f64 + sign * count).to_bits()
    }
    pub unsafe fn perry_page_iterator(_: u32) -> u64 {
        crate::value::TAG_UNDEFINED
    }
    pub unsafe fn perry_page_kind(page: u32) -> i32 {
        (page == 1) as i32
    }
}

#[test]
fn a_page_object_is_released_once_the_program_drops_it() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    let kept = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    for _ in 2..MIN_SWEEP {
        perry_web_ffi_page_new();
    }
    gc::js_gc_collect();

    // The next object makes the table due for a sweep.
    let last = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    let mut released = page::RELEASED.with(|released| released.borrow().clone());
    released.sort_unstable();
    assert_eq!(released, (3..=MIN_SWEEP as u32).collect::<Vec<_>>());
    assert_eq!(perry_web_ffi_page_object(3), value::TAG_UNDEFINED);
    assert_eq!(perry_web_ffi_page_object(2), kept.get_nanbox_u64());
    assert_eq!(
        perry_web_ffi_page_id(last.get_nanbox_u64()),
        MIN_SWEEP as u32 + 1
    );
    assert_eq!(perry_web_ffi_page_id(boxed("text").to_bits()), 0);

    let json = |bits: u64| unsafe { perry_web_ffi_text(bits) };
    assert_eq!(held(json(kept.get_nanbox_u64())), r#"{"page":2}"#);
    assert_eq!(json(promise.get_nanbox_u64()), 0);
    let text = value::js_jsvalue_to_string(kept.get_nanbox_f64());
    assert_eq!(string::string_as_str(text), "the page object number 2");
}

#[test]
fn the_page_answers_what_the_program_side_does_not() {
    gc::register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    let object = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    let read = |key: &str| {
        let text = value::js_dyn_index_get(object.get_nanbox_f64(), boxed(key));
        string::with_string_value_bytes(text, |bytes| String::from_utf8(bytes.to_vec()).unwrap())
    };
    let has = |key: &str| {
        crate::object::js_in_operator(object.get_nanbox_f64(), boxed(key)).to_bits()
            == value::TAG_TRUE
    };

    assert_eq!(read("name").as_deref(), Some("the page object number 2"));
    assert_eq!(read("missing"), None);
    assert!(has("name") && !has("missing") && has("toString"));
    value::js_dyn_index_set(
        object.get_nanbox_f64(),
        boxed("name"),
        boxed("the program's"),
    );
    assert_eq!(read("name").as_deref(), Some("the program's"));

    let typeof_of = |word: f64| string::string_as_str(crate::builtins::js_value_typeof(word));
    assert_eq!(typeof_of(function.get_nanbox_f64()), "function");
    assert_eq!(typeof_of(object.get_nanbox_f64()), "object");

    // The fake page returns the callee's id plus the argument count, minus it for `new`.
    let args = [boxed("a"), boxed("b")];
    let called = unsafe {
        crate::closure::native_call_value_this(
            function.get_nanbox_f64(),
            JsThis::UNDEFINED,
            args.as_ptr(),
            args.len(),
        )
    };
    assert_eq!(called, 3.0);
    let constructed =
        unsafe { members::call_page(function.get_nanbox_f64(), 0.0, args.as_ptr(), 2, true) };
    assert_eq!(constructed, Some(-1.0));
    let text = unsafe { members::call_page(boxed("text"), 0.0, args.as_ptr(), 2, false) };
    assert_eq!(text, None);
}
