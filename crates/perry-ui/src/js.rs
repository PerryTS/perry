//! Values that cross between a backend and the program. Allocating one can move every other,
//! so each is read again from its root after an allocation.

use perry_ffi::{
    alloc_object, alloc_string, copy_string_from_raw, js_array_alloc, js_array_get,
    js_array_length, js_array_push, ArrayHeader, JsThis, JsValue, TransientRootScope,
};
use std::ffi::c_void;

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
    fn js_jsvalue_to_string(value: f64) -> *const u8;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_closure_call0(closure: *const u8, this: JsThis) -> f64;
    fn js_closure_call_array(closure: i64, this: JsThis, args: *const f64, count: i64) -> f64;
    fn js_object_set_field_by_name(object: *mut c_void, key: *const c_void, value: f64);
    fn js_json_parse(text: *const c_void) -> u64;
    fn js_run_stdlib_pump();
    fn js_promise_run_microtasks() -> i32;
}

/// Let the program finish what it has ready, before an event of the system calls it. This runs
/// program code, so a callback is read after it.
pub fn pump() {
    unsafe {
        js_run_stdlib_pump();
        js_promise_run_microtasks();
    }
}

fn number(value: JsValue) -> f64 {
    f64::from_bits(value.bits())
}

pub fn truthy(value: f64) -> bool {
    unsafe { js_is_truthy(value) != 0 }
}

pub fn boolean(value: bool) -> f64 {
    number(JsValue::from_bool(value))
}

pub fn string(text: &str) -> f64 {
    number(JsValue::from_string_ptr(alloc_string(text).as_raw()))
}

/// `undefined` for `None`.
pub fn optional_string(text: Option<&str>) -> f64 {
    text.map_or(number(JsValue::UNDEFINED), string)
}

/// Two values that are both allocated, as the arguments of a call.
pub fn pair(first: impl FnOnce() -> f64, second: impl FnOnce() -> f64) -> [f64; 2] {
    let roots = TransientRootScope::enter();
    let first = roots.root_nanbox(first());
    let second = second();
    [first.get(), second]
}

/// A string in the form the functions that return a pointer use.
pub fn raw_string(text: &str) -> i64 {
    alloc_string(text).as_raw() as i64
}

/// The value of a JSON text.
pub fn json(text: &str) -> f64 {
    f64::from_bits(unsafe { js_json_parse(alloc_string(text).as_raw().cast()) })
}

/// An array of `items`.
pub fn strings(items: &[String]) -> f64 {
    let roots = TransientRootScope::enter();
    let array = unsafe { js_array_alloc(items.len() as u32) };
    let array = roots.root_nanbox(number(JsValue::from_object_ptr(array)));
    for item in items {
        let item = JsValue::from_bits(string(item).to_bits());
        // It was allocated with room for every item, so a push leaves it in place.
        unsafe { js_array_push(js_nanbox_get_pointer(array.get()) as *mut ArrayHeader, item) };
    }
    array.get()
}

/// The address in a pointer value, or 0 for any other value.
pub fn pointer(value: f64) -> i64 {
    unsafe { js_nanbox_get_pointer(value) }
}

/// The items of an array of strings, with an empty one for any other value, so that each keeps
/// its position.
pub fn read_strings(array: i64) -> Vec<String> {
    let array = array as *const ArrayHeader;
    if array.is_null() {
        return Vec::new();
    }
    unsafe {
        (0..js_array_length(array))
            .map(|i| js_array_get(array, i).to_owned_string().unwrap_or_default())
            .collect()
    }
}

/// What `callback` returns, as a string. `None` for undefined or null, or without a callback.
pub fn call_for_string(callback: f64) -> Option<String> {
    unsafe {
        let closure = js_nanbox_get_pointer(callback) as *const u8;
        if closure.is_null() {
            return None;
        }
        let value = js_closure_call0(closure, JsThis::UNDEFINED);
        if [JsValue::UNDEFINED.bits(), JsValue::NULL.bits()].contains(&value.to_bits()) {
            return None;
        }
        let text = js_jsvalue_to_string(value);
        (!text.is_null()).then(|| copy_string_from_raw(text))
    }
}

/// Call `callback` with the value `argument` builds, when there is a callback.
pub fn call(callback: f64, argument: impl FnOnce() -> f64) {
    call_with(callback, || [argument()]);
}

/// Call `callback` with the values `arguments` builds. `None` without a callback. Only the last
/// argument can be one that is allocated.
pub fn call_with<const N: usize>(
    callback: f64,
    arguments: impl FnOnce() -> [f64; N],
) -> Option<f64> {
    let roots = TransientRootScope::enter();
    let callback = roots.root_nanbox(callback);
    let arguments = arguments();
    unsafe {
        let closure = js_nanbox_get_pointer(callback.get());
        (closure != 0).then(|| {
            js_closure_call_array(closure, JsThis::UNDEFINED, arguments.as_ptr(), N as i64)
        })
    }
}

/// Whether a callback that can refuse something accepts it: it returned a truthy value or
/// nothing, or there is none.
pub fn accepts(answer: Option<f64>) -> bool {
    answer.is_none_or(|answer| answer.to_bits() == JsValue::UNDEFINED.bits() || truthy(answer))
}

/// The address of a buffer that the program reads while a callback runs.
pub fn address<T>(buffer: &[T]) -> f64 {
    number(JsValue::from_object_ptr(buffer.as_ptr().cast_mut()))
}

/// Call `callback` without arguments, when there is a callback.
pub fn run(callback: f64) {
    unsafe {
        let closure = js_nanbox_get_pointer(callback) as *const u8;
        if !closure.is_null() {
            js_closure_call0(closure, JsThis::UNDEFINED);
        }
    }
}

/// An object of `fields`, whose values are built one at a time.
pub fn object(fields: &[(&str, &dyn Fn() -> f64)]) -> f64 {
    let roots = TransientRootScope::enter();
    let object = roots.root_nanbox(number(alloc_object()));
    for (key, value) in fields {
        let value = roots.root_nanbox(value());
        let key = alloc_string(key);
        unsafe {
            js_object_set_field_by_name(
                js_nanbox_get_pointer(object.get()) as *mut c_void,
                key.as_raw().cast(),
                value.get(),
            );
        }
    }
    object.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_go_into_an_array_and_back() {
        let items = ["", "ok", "a string too long to store inline"].map(String::from);
        let array = strings(&items);
        assert_eq!(read_strings(unsafe { js_nanbox_get_pointer(array) }), items);
        assert_eq!(read_strings(0), [""; 0]);
    }

    #[test]
    fn a_json_text_becomes_its_value() {
        let array = json(r#"["a", "b"]"#);
        assert_eq!(read_strings(pointer(array)), ["a", "b"]);
    }

    #[test]
    fn only_a_falsy_answer_refuses() {
        for (answer, accepted) in [
            (None, true),
            (Some(number(JsValue::UNDEFINED)), true),
            (Some(boolean(true)), true),
            (Some(boolean(false)), false),
            (Some(number(JsValue::NULL)), false),
        ] {
            assert_eq!(accepts(answer), accepted);
        }
    }

    #[test]
    fn an_item_that_is_no_string_keeps_its_place() {
        let array = unsafe { js_array_alloc(2) };
        let array = unsafe { js_array_push(array, JsValue::from_number(1.0)) };
        let array = unsafe { js_array_push(array, JsValue::from_bits(string("b").to_bits())) };
        assert_eq!(read_strings(array as i64), ["", "b"]);
    }
}
