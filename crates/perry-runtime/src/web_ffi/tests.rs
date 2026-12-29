use super::*;
use crate::closure::{JsFunctionInfo, js_closure_alloc};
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
    if this.bits() == value::TAG_TRUE { b } else { a }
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
    assert!(
        crate::gc::kept_in_place(moved.to_bits(), f.to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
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
    assert!(
        crate::gc::kept_in_place(result, first),
        "the queued argument is rooted across the collection"
    );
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
    crate::pheap::scan::test_force_scan();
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
    use crate::web_ffi::{Settled, hold};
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
    /// Page object 1 is a constructor and 3 a function; every page object has
    /// `name`, its text, and `make`, page object 1.
    pub unsafe fn perry_page_get(page: u32, key: u64) -> u64 {
        match super::text_of(f64::from_bits(key)).as_str() {
            "name" => perry_page_string(page),
            "make" => crate::web_ffi::perry_web_ffi_page_object(1),
            _ => crate::value::TAG_UNDEFINED,
        }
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
        match page {
            1 => 2,
            3 => 1,
            _ => 0,
        }
    }
}

#[test]
fn a_page_object_is_released_once_the_program_drops_it() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let mut held_objects = crate::gc::RootedSlice::new();
    held_objects.push(scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new())));
    held_objects.push(scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new())));
    let (promise, kept) = (&held_objects[0], &held_objects[1]);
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
    // The sweep freed 3..=MIN_SWEEP, and the next object takes the last id freed.
    assert_eq!(
        perry_web_ffi_page_id(last.get_nanbox_u64()),
        MIN_SWEEP as u32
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
    let args = [1.0, 2.0];
    let called = unsafe {
        crate::closure::native_call_value_this(
            function.get_nanbox_f64(),
            JsThis::UNDEFINED,
            args.as_ptr(),
            args.len(),
        )
    };
    assert_eq!(called, 3.0);
    unsafe {
        use crate::object::method_call::{js_method_call_value_text, member_value_is_callable};
        assert!(member_value_is_callable(function.get_nanbox_f64()));
        assert!(!member_value_is_callable(object.get_nanbox_f64()));
        let called = js_method_call_value_text(
            function.get_nanbox_f64(),
            object.get_nanbox_f64(),
            args.as_ptr(),
            args.len(),
            c"o.greet.call".as_ptr(),
        );
        assert_eq!(called, 3.0);
    }
    let constructed =
        unsafe { members::call_page(function.get_nanbox_f64(), 0.0, args.as_ptr(), 2, true) };
    assert_eq!(constructed, Some(-1.0));
    let text = unsafe { members::call_page(boxed("text"), 0.0, args.as_ptr(), 2, false) };
    assert_eq!(text, None);
}

#[test]
fn a_throwing_program_getter_leaves_the_page_answering() {
    gc::register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    let getter = closure(&SEVEN);
    crate::object::object_ops::js_object_define_getter(
        object.get_nanbox_f64(),
        boxed("boom"),
        getter,
    );
    let thrown = crate::exception::catch_js_throw(|| {
        value::js_dyn_index_get(object.get_nanbox_f64(), boxed("boom"))
    });
    assert_eq!(thrown, Err(7.0));
    let name = value::js_dyn_index_get(object.get_nanbox_f64(), boxed("name"));
    assert_eq!(text_of(name), "the page object number 1");
    assert_eq!(
        crate::object::js_in_operator(object.get_nanbox_f64(), boxed("name")).to_bits(),
        value::TAG_TRUE
    );
}

extern "C" fn local_name(_: *const ClosureHeader, this: JsThis) -> f64 {
    value::js_dyn_index_get(this.as_f64(), boxed("name"))
}
static LOCAL_NAME: JsFunctionInfo = JsFunctionInfo::of(local_name as JsBody0<ClosureHeader>);

#[test]
fn what_the_program_has_answers_first_and_its_getters_still_ask_the_page() {
    gc::register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    let object = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    let function = scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new()));
    let read = |key: &str| value::js_dyn_index_get(object.get_nanbox_f64(), boxed(key));

    crate::object::object_ops::js_object_define_getter(
        object.get_nanbox_f64(),
        boxed("local"),
        closure(&LOCAL_NAME),
    );
    assert_eq!(text_of(read("local")), "the page object number 2");
    let undefined = f64::from_bits(value::TAG_UNDEFINED);
    value::js_dyn_index_set(object.get_nanbox_f64(), boxed("name"), undefined);
    assert_eq!(read("name").to_bits(), value::TAG_UNDEFINED);

    let constructs = crate::object::property_ops::is_constructor_function;
    assert!(constructs(constructor.get_nanbox_f64()));
    assert!(!constructs(function.get_nanbox_f64()));

    let args = [boxed("a")];
    let name = boxed("make");
    let made = unsafe {
        crate::object::js_native_call_method_str_key(
            object.get_nanbox_f64(),
            value::js_nanbox_get_pointer(name) as i64,
            args.as_ptr(),
            1,
        )
    };
    assert_eq!(made, 2.0);

    assert!(members::iterator(object.get_nanbox_f64()).is_some());
    let iterator = crate::symbol::well_known_symbol("iterator");
    let iterator = f64::from_bits(value::JSValue::pointer(iterator as *const u8).bits());
    value::js_dyn_index_set(object.get_nanbox_f64(), iterator, closure(&LOCAL_NAME));
    assert_eq!(members::iterator(object.get_nanbox_f64()), None);

    let number = 1.1f64.to_bits() as usize as *const crate::ObjectHeader;
    let key = string::js_string_from_bytes(b"name".as_ptr(), 4);
    assert!(members::read(number, key).is_none());
}

/// JSON text of a tape, keys and strings unescaped: enough to compare with the JSON
/// path's output for values without quotes or backslashes in them.
fn tape_json(bytes: &[u8], at: &mut usize) -> String {
    let take = |at: &mut usize, n: usize| {
        *at += n;
        &bytes[*at - n..*at]
    };
    let u32_at = |at: &mut usize| u32::from_le_bytes(take(at, 4).try_into().unwrap());
    let tag = take(at, 1)[0];
    match tag {
        0 => "null".into(),
        1 => "false".into(),
        2 => "true".into(),
        3 => format!("{}", f64::from_le_bytes(take(at, 8).try_into().unwrap())),
        4 => {
            let n = u32_at(at) as usize;
            format!("\"{}\"", std::str::from_utf8(take(at, n)).unwrap())
        }
        5 => {
            let id = u32_at(at) as i32;
            format!("\"fn {id},{}\"", u32_at(at))
        }
        6 => {
            let items: Vec<String> = (0..u32_at(at)).map(|_| tape_json(bytes, at)).collect();
            format!("[{}]", items.join(","))
        }
        7 => {
            let pairs: Vec<String> = (0..u32_at(at))
                .map(|_| {
                    let n = u32_at(at) as usize;
                    let key = std::str::from_utf8(take(at, n)).unwrap().to_owned();
                    format!("\"{key}\":{}", tape_json(bytes, at))
                })
                .collect();
            format!("{{{}}}", pairs.join(","))
        }
        _ => panic!("tape tag {tag}"),
    }
}

fn tape_of(value: f64) -> Option<String> {
    let packed = unsafe { perry_web_ffi_tape(value.to_bits()) };
    if packed == 0 {
        return None;
    }
    let bytes = TEXT.with(|text| text.borrow().clone());
    assert_eq!(packed as u32 as usize, bytes.len());
    let mut at = 0;
    let json = tape_json(&bytes, &mut at);
    assert_eq!(at, bytes.len());
    Some(json)
}

fn parsed(json: &str) -> f64 {
    let source = string::js_string_from_bytes(json.as_ptr(), json.len() as u32);
    f64::from_bits(unsafe { crate::json::test_json_parse_direct(source) }.bits())
}

// A tree of plain records and arrays reads back as its JSON would, a closure in it as
// the id the page knows it by, and `undefined` and holes as JSON writes them.
#[test]
fn a_plain_tree_crosses_as_a_tape_with_its_closures() {
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();

    let json = r#"{"type":"li","props":{"label":"東京","n":1.5,"on":true,"none":null},"kids":[1,"a",[false],{}]}"#;
    let tree = parsed(json);
    // The JSON path makes the default-prototype lookup the tape declines to make.
    assert_eq!(tape_of(tree), None);
    assert_eq!(held(unsafe { perry_web_ffi_text(tree.to_bits()) }), json);
    assert_eq!(tape_of(tree).as_deref(), Some(json));

    // Fields set in place keep the record's form; one added after it is made may not.
    let props = parsed(r#"{"a":1,"onTap":0,"gone":0}"#);
    let f = closure(&PAIR);
    let key = |k: &str| string::js_string_from_str(k);
    let obj = value::js_nanbox_get_pointer(props) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field_by_name(obj, key("onTap"), f);
    crate::object::js_object_set_field_by_name(
        obj,
        key("gone"),
        f64::from_bits(value::TAG_UNDEFINED),
    );
    let tape = tape_of(props).unwrap();
    let id = FUNCTIONS.with(|functions| functions.borrow().ids[&f.to_bits()]);
    assert_eq!(tape, format!(r#"{{"a":1,"onTap":"fn {id},2"}}"#));
    assert_eq!(tape_of(f), Some(format!(r#""fn {id},2""#)));
    assert_eq!(perry_web_ffi_release(id), 1);
}

// What the tape does not cover takes the JSON path, and the closures the tape handed
// out before it gave up are released again.
#[test]
fn a_value_the_tape_does_not_cover_takes_the_json_and_releases_its_closures() {
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();

    let plain = parsed(r#"{"a":1}"#);
    unsafe { perry_web_ffi_text(plain.to_bits()) };
    assert!(tape_of(plain).is_some());
    assert_eq!(tape_of(parsed(r#"{"1":2}"#)), None);
    let outer = parsed(r#"{"x":0,"inner":{"0":1}}"#);
    let f = closure(&PAIR);
    let obj = value::js_nanbox_get_pointer(outer) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field_by_name(obj, string::js_string_from_str("x"), f);
    assert_eq!(tape_of(outer), None);
    assert!(FUNCTIONS.with(|functions| functions.borrow().live.is_empty()));
    let lone = [0xED, 0xA0, 0x80];
    let surrogate = value::js_nanbox_string(string::js_string_from_bytes(lone.as_ptr(), 3) as i64);
    let list = parsed("[0]");
    crate::array::js_array_set_f64(value::js_nanbox_get_pointer(list) as *mut _, 0, surrogate);
    assert_eq!(tape_of(list), None);
}

// A hole reads through the prototype chain, so the tape leaves a re-parented array
// to the JSON path, which reads it.
#[test]
fn a_hole_crosses_as_what_its_prototype_holds() {
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();

    let list = parsed("[0,1]");
    let arr = value::js_nanbox_get_pointer(list) as *mut crate::ArrayHeader;
    crate::array::js_array_set_f64(arr, 0, f64::from_bits(value::TAG_HOLE));
    unsafe { perry_web_ffi_text(list.to_bits()) };
    assert_eq!(tape_of(list).as_deref(), Some("[null,1]"));
    crate::object::js_object_set_prototype_of(list, parsed(r#"{"0":7}"#));
    assert_eq!(held(unsafe { perry_web_ffi_text(list.to_bits()) }), "[7,1]");
    assert_eq!(tape_of(list), None);
    let null = f64::from_bits(value::TAG_NULL);
    let indented = unsafe { crate::json::js_json_stringify_full(list, null, 1.0) };
    assert_eq!(text_of(f64::from_bits(indented as u64)), "[\n 7,\n 1\n]");
}

// An array that inherits `toJSON` from `Array.prototype` crosses as what it returns.
#[test]
fn an_array_that_inherits_to_json_crosses_as_its_result() {
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();

    let list = parsed("[1]");
    unsafe { perry_web_ffi_text(list.to_bits()) };
    assert_eq!(tape_of(list).as_deref(), Some("[1]"));
    crate::object::js_get_global_this();
    crate::object::js_object_set_field_by_name(
        crate::array::array_prototype_addr() as *mut crate::ObjectHeader,
        string::js_string_from_str("toJSON"),
        closure(&PAIR),
    );
    assert_eq!(tape_of(list), None);
    // `PAIR` returns its first argument, the key `toJSON` is called with.
    assert_eq!(held(unsafe { perry_web_ffi_text(list.to_bits()) }), r#""""#);
}

#[test]
fn page_objects_keep_their_ids_and_one_shape_across_a_moving_collection() {
    crate::pheap::scan::test_force_scan();
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = gc::knob_overrides::ForcedEvacuationTestGuard::on();
    gc::register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let objects: crate::gc::RootedSlice<'_> = (0..4)
        .map(|_| scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new())))
        .collect();
    let shape = |bits: u64| unsafe {
        let obj = value::js_nanbox_get_pointer(f64::from_bits(bits)) as *mut crate::ObjectHeader;
        crate::object::shapes::object_shape_stamp(obj).0
    };
    // The first birth records its birth shape and the shape its exotic mark reaches;
    // the later ones are born marked, in the second.
    let first = shape(objects[0].get_nanbox_u64());
    assert_ne!(PAGE_BIRTH.with(Cell::get) >> 32, 0);
    assert_eq!(PAGE_BIRTH.with(Cell::get) as u32, first);
    for object in &objects {
        assert_eq!(shape(object.get_nanbox_u64()), first);
        let obj = value::js_nanbox_get_pointer(object.get_nanbox_f64()) as usize;
        assert!(unsafe { crate::object::proto_validity::object_is_exotic_read_receiver(obj) });
    }
    gc::js_gc_collect();
    let ids: Vec<u32> = objects
        .iter()
        .map(|object| perry_web_ffi_page_id(object.get_nanbox_u64()))
        .collect();
    assert_eq!(ids, vec![1, 2, 3, 4]);
    let text = value::js_jsvalue_to_string(objects[3].get_nanbox_f64());
    assert_eq!(string::string_as_str(text), "the page object number 4");
}

#[test]
fn every_dropped_page_object_is_released_and_no_kept_one() {
    let _nursery = gc::CopyingNurseryTestGuard::new(0);
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let mut held_objects = crate::gc::RootedSlice::new();
    held_objects.push(scope.root_nanbox_f64(f64::from_bits(perry_web_ffi_page_new())));
    let kept = &held_objects[0];
    for _ in 1..(2 * MIN_SWEEP) {
        perry_web_ffi_page_new();
    }
    gc::js_gc_collect();
    perry_web_ffi_page_new();
    let mut released = page::RELEASED.with(|released| released.borrow().clone());
    released.sort_unstable();
    assert_eq!(released, (2..=2 * MIN_SWEEP as u32).collect::<Vec<_>>());
    assert_eq!(perry_web_ffi_page_id(kept.get_nanbox_u64()), 1);
}
