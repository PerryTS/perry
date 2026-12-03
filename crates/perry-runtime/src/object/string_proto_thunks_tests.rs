//! The String character thunks and the `fromCharCode` / `fromCodePoint`
//! array paths keep their string or array rooted across an argument's
//! `valueOf`, which here runs a moving minor; `fromCodePoint` converts its
//! elements with ToNumber; `RegExp.escape` walks WTF-8 code points.

use super::*;
use crate::gc::RuntimeHandleScope;
use std::cell::Cell;

thread_local! {
    static VALUE_OF_CALLS: Cell<u32> = const { Cell::new(0) };
    static COLLECT: Cell<bool> = const { Cell::new(false) };
}

/// `valueOf`: counts its calls, runs one moving minor when `COLLECT` is set,
/// and returns 3.
extern "C" fn collecting_value_of(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    VALUE_OF_CALLS.with(|calls| calls.set(calls.get() + 1));
    if COLLECT.with(|collect| collect.replace(false)) {
        crate::gc::gc_collect_minor();
    }
    3.0
}

/// A moving minor: objects born now move when one runs, and from-space is
/// poisoned so a stale address does not read as the live object.
struct MovingGc {
    _nursery: crate::gc::CopyingNurseryTestGuard,
    _triggers: crate::gc::GcTriggerThresholdTestGuard,
    _evacuate: crate::gc::knob_overrides::ForcedEvacuationTestGuard,
    _poison: crate::arena::ProtectionModeGuard,
}

fn moving_gc() -> MovingGc {
    let guards = MovingGc {
        _nursery: crate::gc::CopyingNurseryTestGuard::new(0),
        _triggers: crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers(),
        _evacuate: crate::gc::knob_overrides::ForcedEvacuationTestGuard::on(),
        _poison: crate::arena::ProtectionModeGuard::set(
            crate::arena::FromSpaceProtection::PoisonOnly,
        ),
    };
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    crate::gc::gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    guards
}

/// A fresh `{ valueOf }`, rooted in `scope`.
fn value_with_value_of(scope: &RuntimeHandleScope) -> crate::gc::RuntimeHandle<'_> {
    let value_of = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::closure::js_closure_alloc(
            crate::fn_info!(collecting_value_of, 0; with_declared(0)),
            0,
        ) as i64,
    ));
    let value = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(
        crate::string::js_string_from_bytes(b"valueOf".as_ptr(), 7) as i64,
    ));
    value.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        crate::object::js_object_set_field_by_name(
            obj,
            crate::value::js_nanbox_get_pointer(key.get_nanbox_f64()) as *const _,
            value_of.get_nanbox_f64(),
        )
    });
    scope.root_nanbox_f64(
        value.with_const_ptr::<crate::object::ObjectHeader, _>(|obj| {
            crate::value::js_nanbox_pointer(obj as i64)
        }),
    )
}

fn string_value(text: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        text.as_ptr(),
        text.len() as u32,
    ) as i64)
}

fn bytes_of(s: *const crate::StringHeader) -> Vec<u8> {
    unsafe {
        std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize).to_vec()
    }
}

fn bytes_of_value(value: f64) -> Vec<u8> {
    bytes_of(crate::value::js_get_string_pointer_unified(value) as *const crate::StringHeader)
}

/// Runs `call` on a fresh heap receiver and a fresh `{ valueOf }` argument
/// whose call moves the receiver, and checks the receiver did move.
fn with_moving_receiver(call: impl Fn(crate::closure::JsThis, f64) -> f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    // Long enough to be a heap string, not an inline one.
    let receiver = scope.root_nanbox_f64(string_value("abcdefghijklmnopqrstuvwxyz0123456789"));
    let argument = value_with_value_of(&scope);
    let before = receiver.get_nanbox_f64().to_bits();
    VALUE_OF_CALLS.with(|calls| calls.set(0));
    COLLECT.with(|collect| collect.set(true));
    let result = call(
        crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
        argument.get_nanbox_f64(),
    );
    COLLECT.with(|collect| collect.set(false));
    assert_eq!(VALUE_OF_CALLS.with(Cell::get), 1);
    assert_ne!(
        receiver.get_nanbox_f64().to_bits(),
        before,
        "the receiver must move in the collection, or the check is vacuous"
    );
    result
}

#[test]
fn char_thunks_read_the_receiver_after_value_of_moved_it() {
    let _gc = moving_gc();
    let null = std::ptr::null();
    let r = with_moving_receiver(|this, pos| string_proto_char_at_thunk(null, this, pos));
    assert_eq!(bytes_of_value(r), b"d");
    let r = with_moving_receiver(|this, pos| string_proto_char_code_at_thunk(null, this, pos));
    assert_eq!(r, 100.0);
    let r = with_moving_receiver(|this, pos| string_proto_code_point_at_thunk(null, this, pos));
    assert_eq!(r, 100.0);
    let r = with_moving_receiver(|this, pos| string_proto_at_thunk(null, this, pos));
    assert_eq!(bytes_of_value(r), b"d");
}

/// `[65, { valueOf }, 66, ...]`: a fresh array whose second element's
/// `valueOf` moves it. Returns the array, rooted in `scope`.
fn array_with_value_of_element(scope: &RuntimeHandleScope) -> crate::gc::RuntimeHandle<'_> {
    let element = value_with_value_of(scope);
    let arr = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    for value in [65.0, element.get_nanbox_f64(), 66.0, 67.0, 68.0] {
        let grown = crate::array::js_array_push_f64(arr.get_raw_mut_ptr(), value);
        arr.set_raw_mut_ptr(grown);
    }
    arr
}

fn from_array_moving_it(build: impl Fn(f64) -> *mut crate::StringHeader) -> Vec<u8> {
    let scope = RuntimeHandleScope::new();
    let arr = array_with_value_of_element(&scope);
    let before = arr.get_raw_const_ptr::<u8>() as usize;
    VALUE_OF_CALLS.with(|calls| calls.set(0));
    COLLECT.with(|collect| collect.set(true));
    let s = build(crate::value::js_nanbox_pointer(
        arr.get_raw_const_ptr::<u8>() as i64,
    ));
    COLLECT.with(|collect| collect.set(false));
    assert_eq!(VALUE_OF_CALLS.with(Cell::get), 1);
    assert_ne!(
        arr.get_raw_const_ptr::<u8>() as usize,
        before,
        "the array must move in the collection, or the check is vacuous"
    );
    bytes_of(s)
}

#[test]
fn from_char_code_and_from_code_point_arrays_read_elements_after_value_of_moved_them() {
    let _gc = moving_gc();
    let expected = b"A\x03BCD";
    assert_eq!(
        // An `extern "C"` fn item is no `Fn` on the pinned toolchain.
        from_array_moving_it(|v| crate::string::js_string_from_char_code_array(v)),
        expected
    );
    assert_eq!(
        from_array_moving_it(crate::string::js_string_from_code_point_array),
        expected
    );
}

#[test]
fn from_code_point_applies_to_number_to_every_argument() {
    let _lock = crate::gc::global_side_table_test_lock();
    let scope = RuntimeHandleScope::new();
    // String.fromCodePoint("65", true, { valueOf: () => 3 }) === "A\u0001\u0003"
    let element = value_with_value_of(&scope);
    let numeric = scope.root_nanbox_f64(string_value("65"));
    let arr = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    for value in [
        numeric.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_TRUE),
        element.get_nanbox_f64(),
    ] {
        let grown = crate::array::js_array_push_f64(arr.get_raw_mut_ptr(), value);
        arr.set_raw_mut_ptr(grown);
    }
    let s = crate::string::js_string_from_code_point_array(crate::value::js_nanbox_pointer(
        arr.get_raw_const_ptr::<u8>() as i64,
    ));
    assert_eq!(bytes_of(s), b"A\x01\x03");
    // The one-argument entry converts the same way.
    let s = crate::string::js_string_from_code_point(numeric.get_nanbox_f64());
    assert_eq!(bytes_of(s), b"A");
}

/// A string of the given UTF-16 code units (lone surrogates stay WTF-8).
fn string_of_units(units: &[u16]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    for &unit in units {
        let grown = crate::array::js_array_push_f64(arr.get_raw_mut_ptr(), unit as f64);
        arr.set_raw_mut_ptr(grown);
    }
    crate::value::js_nanbox_string(crate::string::js_string_from_char_code_array(
        crate::value::js_nanbox_pointer(arr.get_raw_const_ptr::<u8>() as i64),
    ) as i64)
}

#[test]
fn regexp_escape_walks_code_points_and_escapes_lone_surrogates() {
    let _lock = crate::gc::global_side_table_test_lock();
    let cases: [(&[u16], &str); 5] = [
        (&[0xD800], "\\ud800"),
        (&[0x61, 0xDC00, 0x62], "\\x61\\udc00b"),
        // A pair built from two lone halves is one code point.
        (&[0xD83D, 0xDE00], "\u{1F600}"),
        (&[0x78, 0xD83D], "\\x78\\ud83d"),
        (
            &[0x31, 0x2E, 0x2028, 0x20, 0x2C],
            "\\x31\\.\\u2028\\x20\\x2c",
        ),
    ];
    for (units, expected) in cases {
        let escaped = crate::regex::js_regexp_escape(string_of_units(units));
        assert_eq!(
            bytes_of_value(escaped),
            expected.as_bytes(),
            "units {units:x?}"
        );
    }
    let escaped = crate::regex::js_regexp_escape(string_value("a\u{1F600}b"));
    assert_eq!(bytes_of_value(escaped), "\\x61\u{1F600}b".as_bytes());
}
