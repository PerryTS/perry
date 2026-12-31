use super::zip::{zip_keyed_thunk, zip_thunk};
use crate::closure::JsThis;
use crate::value::{JSValue, TAG_NULL, js_nanbox_get_pointer, js_nanbox_pointer};

fn init() {
    crate::gc::js_gc_init();
    crate::object::static_shapes::js_shape_run_static_seed();
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

unsafe fn array_of(values: &[f64]) -> f64 {
    let mut a = crate::array::js_array_alloc(values.len().max(1) as u32);
    for v in values {
        a = crate::array::js_array_push_f64(a, *v);
    }
    js_nanbox_pointer(a as i64)
}

unsafe fn string(text: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        text.as_ptr(),
        text.len() as u32,
    ) as i64)
}

/// `{ [key]: value, ... }` with a null prototype.
unsafe fn object(entries: &[(&str, f64)]) -> f64 {
    let obj = crate::object::js_object_create(f64::from_bits(TAG_NULL));
    for (key, value) in entries {
        crate::proxy::js_reflect_set(obj, string(key), *value, obj);
    }
    obj
}

unsafe fn zip(iterables: f64, options: f64) -> f64 {
    zip_thunk(
        std::ptr::null(),
        JsThis::from_f64(undefined()),
        iterables,
        options,
    )
}

unsafe fn next(iter: f64) -> Option<f64> {
    super::helper_step(iter)
}

unsafe fn numbers(value: f64) -> Vec<f64> {
    let arr = js_nanbox_get_pointer(value) as *const crate::array::ArrayHeader;
    (0..crate::array::js_array_length(arr))
        .map(|i| crate::array::js_array_get_f64(arr, i))
        .map(|v| {
            if JSValue::from_bits(v.to_bits()).is_undefined() {
                -1.0
            } else {
                v
            }
        })
        .collect()
}

unsafe fn error_name(caught: f64) -> String {
    let name = super::get(caught, b"name");
    crate::string::with_string_value_bytes(name, |b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default()
}

#[test]
fn zip_shortest_stops_at_the_shortest_iterable() {
    init();
    unsafe {
        let it = zip(
            array_of(&[array_of(&[1.0, 2.0, 3.0]), array_of(&[10.0, 20.0])]),
            undefined(),
        );
        assert_eq!(numbers(next(it).unwrap()), vec![1.0, 10.0]);
        assert_eq!(numbers(next(it).unwrap()), vec![2.0, 20.0]);
        assert!(next(it).is_none());
        assert!(next(it).is_none());
    }
}

#[test]
fn zip_longest_pads_exhausted_iterables() {
    init();
    unsafe {
        let options = object(&[("mode", string("longest")), ("padding", array_of(&[7.0]))]);
        let it = zip(
            array_of(&[array_of(&[1.0]), array_of(&[10.0, 20.0])]),
            options,
        );
        assert_eq!(numbers(next(it).unwrap()), vec![1.0, 10.0]);
        // The padding iterator ran out after one value: the second slot pads undefined.
        assert_eq!(numbers(next(it).unwrap()), vec![7.0, 20.0]);
        assert!(next(it).is_none());
    }
}

#[test]
fn zip_strict_rejects_unequal_lengths() {
    init();
    unsafe {
        let options = object(&[("mode", string("strict"))]);
        let it = zip(
            array_of(&[array_of(&[1.0, 2.0]), array_of(&[10.0])]),
            options,
        );
        assert_eq!(numbers(next(it).unwrap()), vec![1.0, 10.0]);
        let caught = crate::exception::catch_js_throw(|| next(it)).unwrap_err();
        assert_eq!(error_name(caught), "TypeError");
        assert!(next(it).is_none(), "a thrown step leaves the zip done");
    }
}

#[test]
fn zip_rejects_bad_options_and_primitive_iterables() {
    init();
    unsafe {
        for options in [
            f64::from_bits(TAG_NULL),
            string("x"),
            object(&[("mode", string("all"))]),
        ] {
            let caught =
                crate::exception::catch_js_throw(|| zip(array_of(&[]), options)).unwrap_err();
            assert_eq!(error_name(caught), "TypeError");
        }
        let caught =
            crate::exception::catch_js_throw(|| zip(array_of(&[string("ab")]), undefined()))
                .unwrap_err();
        assert_eq!(error_name(caught), "TypeError", "strings are not flattened");
    }
}

#[test]
fn zip_keyed_builds_null_prototype_records() {
    init();
    unsafe {
        let iterables = object(&[("a", array_of(&[1.0, 2.0])), ("b", array_of(&[10.0]))]);
        let it = zip_keyed_thunk(
            std::ptr::null(),
            JsThis::from_f64(undefined()),
            iterables,
            undefined(),
        );
        let record = next(it).unwrap();
        assert!(
            JSValue::from_bits(
                crate::object::object_ops::get_prototype_of_resolved(record).to_bits()
            )
            .is_null()
        );
        assert_eq!(super::get(record, b"a"), 1.0);
        assert_eq!(super::get(record, b"b"), 10.0);
        assert!(next(it).is_none());
    }
}

/// A result key is defined, not assigned: `__proto__` is a plain property.
#[test]
fn zip_keyed_defines_a_proto_key() {
    init();
    unsafe {
        let iterables = crate::object::js_object_create(f64::from_bits(TAG_NULL));
        crate::proxy::create_data_property(iterables, string("__proto__"), array_of(&[1.0]));
        let it = zip_keyed_thunk(
            std::ptr::null(),
            JsThis::from_f64(undefined()),
            iterables,
            undefined(),
        );
        let record = next(it).unwrap();
        let keys = js_nanbox_get_pointer(crate::proxy::js_reflect_own_keys(record));
        assert_eq!(crate::array::js_array_length(keys as *const _), 1);
        assert_eq!(super::get(record, b"__proto__"), 1.0);
    }
}

/// Once the first iterator is done, the strict tail probe is IteratorStep: it
/// reads `done` only, so a `value` getter does not run, and the length mismatch
/// closes the tail.
#[test]
fn zip_strict_tail_probe_never_reads_value() {
    use std::cell::Cell;
    thread_local! {
        static RETURNS: Cell<u32> = const { Cell::new(0) };
        static READS: Cell<u32> = const { Cell::new(0) };
        static RESULT: Cell<f64> = const { Cell::new(0.0) };
    }
    extern "C" fn next_result(_: *const crate::closure::ClosureHeader, _: JsThis) -> f64 {
        RESULT.get()
    }
    extern "C" fn read_value(_: *const crate::closure::ClosureHeader, _: JsThis) -> f64 {
        READS.set(READS.get() + 1);
        undefined()
    }
    extern "C" fn close(_: *const crate::closure::ClosureHeader, _: JsThis) -> f64 {
        RETURNS.set(RETURNS.get() + 1);
        undefined()
    }
    unsafe fn function(info: *const crate::closure::JsFunctionInfo) -> f64 {
        js_nanbox_pointer(crate::closure::js_closure_alloc(info, 0) as i64)
    }
    init();
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let getter = object(&[("get", function(crate::fn_info!(read_value, 0)))]);
        let result = object(&[("done", f64::from_bits(crate::value::TAG_FALSE))]);
        crate::proxy::js_reflect_define_property(result, string("value"), getter);
        let result = scope.root_nanbox_f64(result);
        RESULT.set(result.get_nanbox_f64());
        let tail = object(&[
            ("next", function(crate::fn_info!(next_result, 0))),
            ("return", function(crate::fn_info!(close, 0))),
        ]);
        let tail = scope.root_nanbox_f64(tail);
        let empty = scope.root_nanbox_f64(array_of(&[]));
        let strict = || object(&[("mode", string("strict"))]);
        let zipped = zip(
            array_of(&[empty.get_nanbox_f64(), tail.get_nanbox_f64()]),
            strict(),
        );
        let keyed = zip_keyed_thunk(
            std::ptr::null(),
            JsThis::from_f64(undefined()),
            object(&[("a", empty.get_nanbox_f64()), ("b", tail.get_nanbox_f64())]),
            strict(),
        );
        for (closed, it) in [(1, zipped), (2, keyed)] {
            let caught = crate::exception::catch_js_throw(|| next(it)).unwrap_err();
            assert_eq!(error_name(caught), "TypeError");
            assert_eq!((READS.get(), RETURNS.get()), (0, closed));
        }
    }
}

/// Closing a zip checks what `return` gave: a symbol is not an Object.
#[test]
fn zip_close_rejects_a_symbol_result() {
    extern "C" fn close(_: *const crate::closure::ClosureHeader, _: JsThis) -> f64 {
        let symbol = crate::symbol::well_known_symbol("iterator");
        f64::from_bits(JSValue::pointer(symbol as *const u8).bits())
    }
    init();
    unsafe {
        let close = js_nanbox_pointer(
            crate::closure::js_closure_alloc(crate::fn_info!(close, 0), 0) as i64,
        );
        let open = object(&[("return", close)]);
        // The empty first iterator ends the zip, which closes the second one.
        let it = zip(array_of(&[array_of(&[]), open]), undefined());
        let caught = crate::exception::catch_js_throw(|| next(it)).unwrap_err();
        assert_eq!(error_name(caught), "TypeError");
        assert!(next(it).is_none());
    }
}

/// A native object (`Response`) is an Object wherever zip and zipKeyed ask.
#[test]
fn zip_takes_a_native_handle_for_an_object() {
    init();
    unsafe {
        let handle = crate::value::js_nanbox_handle(
            crate::value::addr_class::FETCH_HANDLE_BAND_START as i64 + 1,
        );
        let keyed = |iterables, options| {
            zip_keyed_thunk(
                std::ptr::null(),
                JsThis::from_f64(undefined()),
                iterables,
                options,
            )
        };
        let longest = || object(&[("mode", string("longest")), ("padding", handle)]);

        // As options: no `mode`, so the shortest one ends it.
        let it = zip(array_of(&[array_of(&[1.0]), array_of(&[])]), handle);
        assert!(next(it).is_none());
        let it = keyed(object(&[("a", array_of(&[1.0]))]), handle);
        assert_eq!(super::get(next(it).unwrap(), b"a"), 1.0);

        // As padding: zipKeyed reads its keys, zip iterates it.
        let it = keyed(
            object(&[("a", array_of(&[1.0])), ("b", array_of(&[]))]),
            longest(),
        );
        let record = next(it).unwrap();
        assert_eq!(super::get(record, b"a"), 1.0);
        assert!(JSValue::from_bits(super::get(record, b"b").to_bits()).is_undefined());
        let message = |caught| {
            let text = super::get(caught, b"message");
            crate::string::with_string_value_bytes(text, |b| {
                String::from_utf8_lossy(b).into_owned()
            })
            .unwrap_or_default()
        };
        let caught =
            crate::exception::catch_js_throw(|| zip(array_of(&[array_of(&[1.0])]), longest()))
                .unwrap_err();
        assert_eq!(message(caught), "object is not iterable");

        // As the iterables, and as one of them: an iterator without `next`.
        let caught = crate::exception::catch_js_throw(|| zip(handle, undefined())).unwrap_err();
        assert_eq!(message(caught), "object is not iterable");
        let it = zip(array_of(&[handle]), undefined());
        let caught = crate::exception::catch_js_throw(|| next(it)).unwrap_err();
        assert_eq!(error_name(caught), "TypeError");
    }
}
