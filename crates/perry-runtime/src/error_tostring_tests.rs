//! `error.rs` to-string / throw-bridge regressions.
//!
//! Split out of `error.rs` to keep that file under the 2,000-line CI
//! cap (`scripts/check_file_size.sh`). Included from there with
//! `#[cfg(test)] #[path = "error_tostring_tests.rs"] mod tostring_tests;`,
//! so `use super::*` still resolves against `error.rs`.

use super::*;

#[test]
fn not_a_function_throw_bridge_is_unwind_capable() {
    let _: extern "C-unwind" fn(*const u8, usize, *const u8, usize) -> ! =
        js_throw_type_error_not_a_function;
}

fn s(bytes: &[u8]) -> *mut StringHeader {
    js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

#[test]
fn error_to_string_name_and_message() {
    let e = js_error_new_with_message(s(b"boom"));
    let out = unsafe { read_string_header_owned(js_error_to_string(e)) };
    assert_eq!(out, "Error: boom");
}

#[test]
fn error_to_string_no_message_is_just_name() {
    let e = js_error_new_with_message(s(b""));
    let out = unsafe { read_string_header_owned(js_error_to_string(e)) };
    assert_eq!(out, "Error");
}

#[test]
fn typed_error_to_string_uses_subclass_name() {
    let e = js_error_new_with_name_message(b"TypeError", s(b"bad"));
    let out = unsafe { read_string_header_owned(js_error_to_string(e)) };
    assert_eq!(out, "TypeError: bad");
}

#[test]
fn get_errors_on_regular_object_reads_real_property_not_fixed_slot() {
    // Codegen lowers EVERY `obj.errors` read to `js_error_get_errors` and
    // then OR-s POINTER_TAG onto the result. For a *regular* object (not a
    // native error), the `ErrorHeader.errors` byte offset (+48) is an
    // unrelated slot, so the `errors` property is resolved generically for non-errors;
    // otherwise the caller's re-tag turns NaN-boxed garbage into a handle-band id (e.g.
    // `0x7FFD_0000_0000_0001`), crashing `for…of`.
    let arr = crate::array::js_array_alloc(2);
    crate::array::js_array_push_f64(arr, 11.0);
    crate::array::js_array_push_f64(arr, 22.0);
    let arr_boxed = crate::value::js_nanbox_pointer(arr as i64);

    // Plain object with an own `errors` property pointing at `arr`.
    let obj = crate::object::js_object_alloc(0, 2);
    let key = s(b"errors");
    crate::object::js_object_set_field_by_name(obj, key, arr_boxed);

    // The accessor receives the *cleaned* (untagged) pointer, as codegen
    // strips the tag before the call.
    let got = js_error_get_errors(obj as *mut ErrorHeader);
    assert_eq!(
        got as usize, arr as usize,
        "regular object's .errors must resolve to its real array property, \
         not the +48 ErrorHeader slot"
    );

    // An object with no `errors` property yields null (→ caller re-tag is a
    // null receiver that `for…of` rejects as not iterable, matching the
    // generic property read).
    let empty = crate::object::js_object_alloc(0, 1);
    assert!(js_error_get_errors(empty as *mut ErrorHeader).is_null());

    // A small-handle-band "pointer" must never be dereferenced.
    assert!(js_error_get_errors(1usize as *mut ErrorHeader).is_null());
}

#[test]
fn get_errors_on_native_aggregate_error_uses_fixed_slot() {
    let arr = crate::array::js_array_alloc(1);
    crate::array::js_array_push_f64(arr, 7.0);
    let agg = js_aggregateerror_new(arr, s(b"agg"));
    let got = js_error_get_errors(agg);
    assert_eq!(
        got as usize, arr as usize,
        "native AggregateError must read its fixed errors slot"
    );
}

#[test]
fn eval_and_uri_errors_have_distinct_kinds_and_names() {
    let eval = js_evalerror_new(s(b"eval"));
    assert_eq!(js_error_get_kind(eval), ERROR_KIND_EVAL_ERROR);
    assert_eq!(
        unsafe { read_string_header_owned(js_error_get_name(eval)) },
        "EvalError"
    );

    let uri = js_urierror_new(s(b"uri"));
    assert_eq!(js_error_get_kind(uri), ERROR_KIND_URI_ERROR);
    assert_eq!(
        unsafe { read_string_header_owned(js_error_get_name(uri)) },
        "URIError"
    );
}

#[test]
fn node_internal_error_names_its_code_in_to_string_and_stack() {
    let message = s(b"bad size");
    crate::node_submodules::register_error_code_pub(message, "ERR_OUT_OF_RANGE");
    let e = js_rangeerror_new(message);
    assert!(unsafe { error_is_node_internal(e) });
    let text = unsafe { read_string_header_owned(js_error_to_string(e)) };
    assert_eq!(text, "RangeError [ERR_OUT_OF_RANGE]: bad size");
    let stack = unsafe { read_string_header_owned(js_error_get_stack(e)) };
    assert_eq!(
        stack.lines().next(),
        Some("RangeError [ERR_OUT_OF_RANGE]: bad size")
    );
}

#[test]
fn a_system_or_user_code_is_not_a_node_internal_header() {
    let message = s(b"ENOENT: missing");
    crate::node_submodules::register_error_code_pub(message, "ENOENT");
    let system = js_error_new_with_message(message);
    let user = js_typeerror_new(s(b"bad thing"));
    let code = crate::value::js_nanbox_string(s(b"ERR_USER") as i64);
    crate::node_submodules::set_error_user_prop(user as usize, "code", code);
    for (error, head) in [
        (system, "Error: ENOENT: missing"),
        (user, "TypeError: bad thing"),
    ] {
        assert!(!unsafe { error_is_node_internal(error) });
        let text = unsafe { read_string_header_owned(js_error_to_string(error)) };
        assert_eq!(text, head);
    }
    assert_eq!(
        crate::node_submodules::error_own_string(system, "code").as_deref(),
        Some("ENOENT")
    );
}
