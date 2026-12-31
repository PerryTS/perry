//! `req.headers` of requests with known names: which lists of lines are
//! answered with a copy, and that each copy is an object of its own.
use super::*;
use crate::object::node_http_known_headers::{empty, learn, made};

fn text(value: &str) -> f64 {
    crate::value::nanbox_string_key(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ))
}

fn read(value: f64) -> String {
    crate::string::with_string_value_bytes(value, |b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_else(|| value.to_string())
}

fn object(value: f64) -> *mut ObjectHeader {
    (value.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader
}

/// What `message_header_view` does with the lines `raw`: the object, and
/// whether it was a copy.
fn headers(raw: &[f64]) -> (f64, bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let array = crate::array::js_array_from_f64(raw.as_ptr(), raw.len() as u32);
    let lines = scope.root_nanbox_f64(boxed(array.cast()));
    let count = raw.len() as f64;
    if let Some(copy) = made(&lines, count) {
        return (copy, true);
    }
    let fresh = empty();
    for line in raw.as_chunks::<2>().0 {
        let name = read(line[0]).to_ascii_lowercase();
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(object(fresh), key, line[1]);
    }
    learn(&lines, count, fresh);
    (fresh, false)
}

fn show(value: f64) -> String {
    let keys = crate::object::js_object_keys(object(value));
    (0..crate::array::js_array_length(keys))
        .map(|at| {
            let key = crate::array::js_array_get_f64(keys, at);
            let name = crate::string::js_string_materialize_to_heap(key);
            let field = crate::object::js_object_get_field_by_name_f64(object(value), name);
            format!("{}={};", read(key), read(field))
        })
        .collect()
}

#[test]
fn names_that_come_a_third_time_are_copied_with_the_values_of_the_request() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let line = |n: &str| {
        [
            text("Host"),
            text(n),
            text("X-Longer-Name"),
            text("a longer value"),
        ]
    };
    let all = ["1", "2", "3", "4"].map(|n| headers(&line(n)));
    assert_eq!(all.map(|(_, copy)| copy), [false, false, true, true]);
    let expected = |n: &str| format!("host={n};x-longer-name=a longer value;");
    for ((value, _), n) in all.iter().zip(["1", "2", "3", "4"]) {
        assert_eq!(show(*value), expected(n));
    }
    // A change of one shows in no other, and not in the next.
    let changed = JSValue::from_bits(text("changed").to_bits());
    crate::object::js_object_set_field(object(all[3].0), 0, changed);
    assert_eq!(show(all[2].0), expected("3"));
    let (next, copy) = headers(&line("5"));
    assert!(copy);
    assert_eq!(show(next), expected("5"));
}

/// Node's default limit is far higher; a browser sends around twenty lines.
#[test]
fn a_request_of_forty_names_is_known_and_one_of_a_hundred_is_not() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    for (count, known) in [(42, true), (100, false)] {
        let line: Vec<f64> = (0..count)
            .flat_map(|at| [text(&format!("X-Of-{count}-{at}")), text(&format!("v{at}"))])
            .collect();
        let all = [0; 3].map(|_| headers(&line));
        assert_eq!(all.map(|(_, copy)| copy), [false, false, known]);
        assert_eq!(show(all[2].0), show(all[0].0));
    }
}

#[test]
fn lines_that_differ_in_more_than_text_values_are_no_copy() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let known = [text("Host"), text("a"), text("X-B"), text("b")];
    for _ in 0..2 {
        headers(&known);
    }
    let cases: [(&[f64], &str); 5] = [
        (
            &[known[0], known[1], text("X-C"), known[3]],
            "host=a;x-c=b;",
        ),
        (&[known[2], known[3], known[0], known[1]], "x-b=b;host=a;"),
        (&[known[0], known[1]], "host=a;"),
        (
            &[known[0], known[1], text("x-b"), known[3]],
            "host=a;x-b=b;",
        ),
        (&[known[0], 7.0, known[2], known[3]], "host=7;x-b=b;"),
    ];
    for (raw, expected) in cases {
        let (value, copy) = headers(raw);
        assert_eq!((show(value).as_str(), copy), (expected, false));
    }
    let (value, copy) = headers(&known);
    assert_eq!((show(value).as_str(), copy), ("host=a;x-b=b;", true));
}

#[test]
fn a_name_that_comes_twice_or_is_an_index_is_never_known() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    for names in [["X-A", "x-a"], ["b", "10"]] {
        for _ in 0..4 {
            let raw = [text(names[0]), text("1"), text(names[1]), text("2")];
            assert!(!headers(&raw).1, "{names:?}");
        }
    }
}

/// Its thread has its own `Object.prototype` and its own patterns.
#[test]
fn a_setter_on_object_prototype_ends_the_copies() {
    let body = || {
        let _no_move = crate::gc::GcSuppressScope::new();
        let _ = crate::object::js_get_global_this();
        let lines = [text("Host"), text("a")];
        let copies = [(); 3].map(|()| headers(&lines).1);
        assert_eq!(copies, [false, false, true]);
        let prototype =
            crate::object::OBJECT_INTRINSIC_PROTO_PTR.load(std::sync::atomic::Ordering::Acquire);
        crate::object::own_override::as_builtin_definition(|| {
            let function = crate::object::js_get_global_this_builtin_value(b"Object".as_ptr(), 6);
            let prototype = crate::value::js_nanbox_pointer(prototype);
            crate::object::js_object_define_setter(prototype, text("x-set"), function);
        });
        let (value, copy) = headers(&lines);
        assert_eq!((show(value).as_str(), copy), ("host=a;", false));
    };
    let thread = std::thread::Builder::new().stack_size(16 << 20);
    thread.spawn(body).unwrap().join().unwrap();
}

#[test]
fn a_request_with_a_line_function_of_its_own_answers_by_that() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let scope = crate::gc::RuntimeHandleScope::new();
    let lines = [text("Host"), text("a")];
    let raw = crate::array::js_array_from_f64(lines.as_ptr(), 2);
    let request = unsafe {
        js_node_http_incoming_message_birth(
            js_node_http_incoming_message_create(undefined()),
            undefined(),
            boxed(raw.cast()),
            1.0,
            1.0,
            text("1.1"),
            text("/"),
            text("GET"),
        )
    };
    assert!(known_fields(&scope, request, HeaderView::Headers).is_some());
    assert!(known_fields(&scope, request, HeaderView::Trailers).is_none());
    unsafe {
        crate::runtime_state_key::js_runtime_state_key_set(
            request,
            b"_addHeaderLine".as_ptr(),
            14,
            undefined(),
        );
    }
    assert!(known_fields(&scope, request, HeaderView::Headers).is_none());
}
