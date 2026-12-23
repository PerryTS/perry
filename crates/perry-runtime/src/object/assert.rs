//! Node-compatible `assert` module runtime entry points.
//!
//! Split out of `object/mod.rs` (issue #1103). Pure relocation — no
//! logic changes.

use super::*;
use crate::builtins::arithmetic::{classify_value_typeof, ValueTypeofTag};
use crate::builtins::{deep_equal, DeepEqualMode as Mode};

fn undefined_f64() -> f64 {
    f64::from_bits(crate::value::JSValue::undefined().bits())
}

fn null_f64() -> f64 {
    f64::from_bits(crate::value::JSValue::null().bits())
}

fn string_f64(s: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
}

fn value_to_string(value: f64) -> String {
    unsafe {
        let ptr = crate::value::js_jsvalue_to_string(value);
        if ptr.is_null() {
            return String::new();
        }
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
    }
}

fn is_function_value(value: f64) -> bool {
    classify_value_typeof(value) == ValueTypeofTag::Function
}

fn is_non_null_object(value: f64) -> bool {
    !is_null_or_undefined(value) && classify_value_typeof(value) == ValueTypeofTag::Object
}

fn is_string_value(value: f64) -> bool {
    crate::value::JSValue::from_bits(value.to_bits()).is_any_string()
}

/// Node's `throws`/`rejects` family: a string second argument is the failure
/// message, not a matcher (`assert.throws(fn, "label")` passes for any throw).
fn split_string_matcher(expected: f64, message: f64) -> (f64, f64) {
    if is_string_value(expected) {
        (undefined_f64(), expected)
    } else {
        (expected, message)
    }
}

/// Node's checks of the `error` argument of `throws`/`rejects`, made once the
/// call has settled: a label equal to what was `thrown` was meant as a matcher.
fn check_error_argument(thrown: Option<f64>, expected: f64, message: f64) {
    if is_null_or_undefined(expected) {
        return;
    }
    if is_string_value(expected) && is_null_or_undefined(message) {
        let Some(thrown) = thrown else { return };
        let label = value_to_string(expected);
        let (what, text) = if is_non_null_object(thrown) {
            ("error message", read_property(thrown, "message"))
        } else {
            ("error", thrown)
        };
        if is_string_value(text) && value_to_string(text) == label {
            crate::fs::validate::throw_type_error_with_code(
                &format!(
                    "The \"error/message\" argument is ambiguous. The {what} \"{label}\" is identical to the message."
                ),
                "ERR_AMBIGUOUS_ARGUMENT",
            );
        }
        return;
    }
    check_matcher_type("error", "Error, RegExp, or Object", expected);
}

fn check_matcher_type(argument: &str, classes: &str, matcher: f64) {
    if is_non_null_object(matcher) || is_function_value(matcher) {
        return;
    }
    let text = format!(
        "The \"{argument}\" argument must be of type function or an instance of {classes}. Received {}",
        crate::fs::validate::describe_received(matcher)
    );
    crate::fs::validate::throw_type_error_with_code(&text, "ERR_INVALID_ARG_TYPE")
}

fn is_null_or_undefined(value: f64) -> bool {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    jv.is_null() || jv.is_undefined()
}

fn gc_type_of(value: f64) -> Option<u8> {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let ptr = jv.as_pointer::<u8>();
    if ptr.is_null() || (ptr as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    unsafe {
        let gc_header = ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        Some((*gc_header).obj_type)
    }
}

fn regexp_ptr(pattern: f64) -> Option<*const crate::regex::RegExpHeader> {
    let jv = crate::value::JSValue::from_bits(pattern.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let ptr = jv.as_pointer::<u8>();
    if !crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((ptr) as i64)).is_some() {
        return None;
    }
    Some(ptr as *const crate::regex::RegExpHeader)
}

#[cfg(feature = "regex-engine")]
fn regex_test_value(pattern: f64, input: f64) -> Option<bool> {
    let re = regexp_ptr(pattern)?;
    let input_string = value_to_string(input);
    let input_ptr =
        crate::string::js_string_from_bytes(input_string.as_ptr(), input_string.len() as u32);
    Some(crate::regex::hooked::test(re, input_ptr) != 0)
}

/// Regex engine gated off: no RegExp value can exist, so `expected` is never a
/// RegExp — report "not a RegExp matcher" so callers fall to their non-regex
/// comparison path.
#[cfg(not(feature = "regex-engine"))]
fn regex_test_value(_pattern: f64, _input: f64) -> Option<bool> {
    None
}

#[cfg(feature = "regex-engine")]
fn regex_test_string(re: *const crate::regex::RegExpHeader, input: f64) -> bool {
    let input_ptr =
        crate::value::js_get_string_pointer_unified(input) as *const crate::StringHeader;
    !input_ptr.is_null() && crate::regex::hooked::test(re, input_ptr) != 0
}

#[cfg(not(feature = "regex-engine"))]
fn regex_test_string(_re: *const crate::regex::RegExpHeader, _input: f64) -> bool {
    false
}

fn validate_regexp_argument(regexp: f64) -> *const crate::regex::RegExpHeader {
    if let Some(re) = regexp_ptr(regexp) {
        return re;
    }
    let message = format!(
        "The \"regexp\" argument must be an instance of RegExp. Received {}",
        crate::fs::validate::describe_received(regexp)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn validate_assert_match_string(actual: f64, expected: f64, message: f64, operator: &str) {
    if crate::value::JSValue::from_bits(actual.to_bits()).is_any_string() {
        return;
    }
    let fallback = format!(
        "The \"string\" argument must be of type string. Received {}",
        crate::fs::validate::describe_received(actual)
    );
    throw_assertion(
        assertion_message(message, &fallback),
        actual,
        expected,
        operator,
        is_null_or_undefined(message),
    )
}

fn read_property(value: f64, key: &str) -> f64 {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return undefined_f64();
    }
    let ptr = jv.as_pointer::<ObjectHeader>();
    if ptr.is_null() || (ptr as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return undefined_f64();
    }
    // Making the key can collect and move the object.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key_ptr = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let object = crate::value::JSValue::from_bits(value.get_nanbox_u64()).as_pointer();
    crate::object::js_object_get_field_by_name_f64(object, key_ptr)
}

/// A validator that names the properties to compare: an ordinary object or an
/// Error.
fn is_property_matcher(value: f64) -> bool {
    gc_type_of(value).is_some_and(|gc_type| {
        crate::gc_type_is_object!(gc_type) || gc_type == crate::gc::GC_TYPE_ERROR
    })
}

/// Node's validation object: the thrown object must have every own enumerable
/// key of `expected` (`name` and `message` too when it is an Error) with a
/// deep-strict-equal value, or a string that a RegExp there matches.
fn object_matcher_matches(actual: f64, expected: f64) -> bool {
    if !is_non_null_object(actual) {
        return false;
    }
    // A getter or a Proxy trap can run at any read and move every object here.
    let scope = crate::gc::RuntimeHandleScope::new();
    let actual = scope.root_nanbox_f64(actual);
    let expected = scope.root_nanbox_f64(expected);
    let keys = scope.root_raw_mut_ptr(crate::object::js_object_keys_value(
        expected.get_nanbox_f64(),
    ));
    let mut names: Vec<String> = (0..keys.with_const_ptr(crate::array::js_array_length))
        .map(|index| {
            value_to_string(keys.with_const_ptr(|keys| crate::array::js_array_get_f64(keys, index)))
        })
        .collect();
    if crate::error::is_error_like(expected.get_nanbox_f64()) {
        names.extend(["name".to_string(), "message".to_string()]);
    } else if names.is_empty() {
        let text = format!(
            "The argument 'error' may not be an empty object. Received {}",
            inspected_value_to_string(expected.get_nanbox_f64())
        );
        crate::fs::validate::throw_type_error_with_code(&text, "ERR_INVALID_ARG_VALUE");
    }
    names.iter().all(|name| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let wanted = scope.root_nanbox_f64(read_property(expected.get_nanbox_f64(), name));
        let found = scope.root_nanbox_f64(read_property(actual.get_nanbox_f64(), name));
        if is_string_value(found.get_nanbox_f64())
            && regex_test_value(wanted.get_nanbox_f64(), found.get_nanbox_f64()) == Some(true)
        {
            return true;
        }
        let key = string_f64(name);
        let present = crate::object::js_object_has_property(actual.get_nanbox_f64(), key);
        crate::value::js_is_truthy(present) != 0
            && deep_equal(
                found.get_nanbox_f64(),
                wanted.get_nanbox_f64(),
                Mode::Strict,
            )
    })
}

fn constructor_name_matches_builtin_error(thrown: f64, expected: f64) -> bool {
    // The realm's original constructors: node compares `expected` by
    // identity, never through the global binding.
    fn global_builtin(name: &'static [u8]) -> f64 {
        crate::object::builtin_constructor_value(
            std::str::from_utf8(name).expect("a static ASCII constructor name"),
        )
    }

    let expected_name = if expected.to_bits() == global_builtin(b"Error").to_bits() {
        "Error"
    } else if expected.to_bits() == global_builtin(b"TypeError").to_bits() {
        "TypeError"
    } else if expected.to_bits() == global_builtin(b"RangeError").to_bits() {
        "RangeError"
    } else if expected.to_bits() == global_builtin(b"ReferenceError").to_bits() {
        "ReferenceError"
    } else if expected.to_bits() == global_builtin(b"SyntaxError").to_bits() {
        "SyntaxError"
    } else if expected.to_bits() == global_builtin(b"EvalError").to_bits() {
        "EvalError"
    } else if expected.to_bits() == global_builtin(b"URIError").to_bits() {
        "URIError"
    } else if expected.to_bits() == global_builtin(b"AggregateError").to_bits() {
        "AggregateError"
    } else {
        let expected_name = read_property(expected, "name");
        if is_null_or_undefined(expected_name) {
            return false;
        }
        let expected_name = value_to_string(expected_name);
        if !matches!(
            expected_name.as_str(),
            "Error"
                | "TypeError"
                | "RangeError"
                | "ReferenceError"
                | "SyntaxError"
                | "EvalError"
                | "URIError"
                | "AggregateError"
        ) {
            return false;
        }
        let thrown_name = read_property(thrown, "name");
        return !is_null_or_undefined(thrown_name) && value_to_string(thrown_name) == expected_name;
    };
    if expected_name == "Error" && crate::error::is_error_instance(thrown) {
        return true;
    }
    let thrown_name = read_property(thrown, "name");
    !is_null_or_undefined(thrown_name) && value_to_string(thrown_name) == expected_name
}

fn expected_error_matches(thrown: f64, expected: f64) -> bool {
    if is_null_or_undefined(expected) {
        return true;
    }
    // A RegExp matcher is a complete, terminal matcher category: Node tests it
    // against `String(thrown)` and nothing else, and a non-match is an
    // AssertionError — never a fallthrough to the instanceof /
    // constructor-name / validation-function checks below (`instanceof`
    // against a RegExp throws a TypeError). Retrying the pattern against
    // `thrown.message` was a second, non-Node chance that wrongly accepted
    // anchored patterns: `/^nope/` matched `new Error("nope")` even though
    // `String(err)` is `"Error: nope"`. A RegExp *value on a validator key*
    // (`{ message: /bad/ }`) is a different thing and is still tested against
    // that property in `object_matcher_matches`.
    if let Some(matches_thrown) = regex_test_value(expected, thrown) {
        return matches_thrown;
    }
    // An object validator is a property matcher, never a constructor: it does
    // not reach the instanceof / builtin-constructor checks below, which can
    // accept any error (a validator with `name: "Error"`) and hide a wrong
    // `code`.
    if is_property_matcher(expected) {
        return object_matcher_matches(thrown, expected);
    }
    if !is_function_value(expected) {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let thrown = scope.root_nanbox_f64(thrown);
    let expected = scope.root_nanbox_f64(expected);
    // An arrow function has no `prototype`: `instanceof` against it throws. A
    // throw of any other instance check (a user `@@hasInstance`) is the
    // caller's, as in Node.
    let prototype = unsafe {
        let key = b"prototype";
        crate::value::js_dynamic_object_get_property(
            expected.get_nanbox_f64(),
            key.as_ptr().cast(),
            key.len(),
        )
    };
    if !crate::value::JSValue::from_bits(prototype.to_bits()).is_undefined() {
        let is_instance = crate::object::js_instanceof_dynamic(
            thrown.get_nanbox_f64(),
            expected.get_nanbox_f64(),
        );
        if crate::value::js_is_truthy(is_instance) != 0 {
            return true;
        }
    }
    if constructor_name_matches_builtin_error(thrown.get_nanbox_f64(), expected.get_nanbox_f64()) {
        return true;
    }
    // Any other Error class is a class the thrown value is no instance of. A
    // function that is none is a validator: it matches by returning `true`,
    // and what it throws leaves the assertion.
    let error = crate::object::builtin_constructor_value("Error");
    if unsafe { crate::object::js_object_is_prototype_of_value(error, expected.get_nanbox_f64()) } {
        return false;
    }
    let args = [thrown.get_nanbox_f64()];
    let accepted = unsafe {
        crate::closure::js_native_call_value(
            expected.get_nanbox_f64(),
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            1,
        )
    };
    accepted.to_bits() == crate::value::TAG_TRUE
}

fn call_block_capturing_throw(block: f64) -> Result<f64, crate::exception::Caught> {
    crate::exception::catch_thrown(|| unsafe {
        crate::closure::js_native_call_value(
            block,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    })
}

fn invalid_function_argument(arg_name: &str, value: f64) -> ! {
    let message = format!(
        "The \"{arg_name}\" argument must be of type function. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn invalid_promise_fn_argument(value: f64) -> f64 {
    let message = format!(
        "The \"promiseFn\" argument must be of type function or an instance of Promise. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::build_type_error_with_code_value(&message, "ERR_INVALID_ARG_TYPE")
}

fn invalid_promise_fn_return(value: f64) -> f64 {
    let message = format!(
        "Expected instance of Promise to be returned from the \"promiseFn\" function but got {}.",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::build_type_error_with_code_value(&message, "ERR_INVALID_RETURN_VALUE")
}

fn assertion_message(custom_message: f64, fallback: &str) -> String {
    if is_null_or_undefined(custom_message) {
        fallback.to_string()
    } else {
        value_to_string(custom_message)
    }
}

fn make_assertion_error(
    message: String,
    actual: f64,
    expected: f64,
    operator: &str,
    generated: bool,
) -> f64 {
    assertion_error_on(None, message, actual, expected, operator, generated)
}

/// The AssertionError fields on `receiver` (`super(options)` of a class
/// extending AssertionError: the derived `new` already made `this`, with the
/// subclass prototype), or on a fresh object born linked to
/// `AssertionError.prototype`.
fn assertion_error_on(
    receiver: Option<*mut ObjectHeader>,
    message: String,
    actual: f64,
    expected: f64,
    operator: &str,
    generated: bool,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let actual = scope.root_nanbox_f64(actual);
    let expected = scope.root_nanbox_f64(expected);
    let receiver = receiver.map(|receiver| scope.root_raw_mut_ptr(receiver));
    // node: `class AssertionError extends Error`. The instance is born linked
    // to `assert.AssertionError.prototype`, whose [[Prototype]] is
    // `Error.prototype`: the chain answers `instanceof` and `constructor`.
    let obj = if let Some(receiver) = receiver {
        receiver
    } else {
        let prototype = {
            let constructor =
                scope.root_nanbox_f64(super::native_module::assert_assertion_error_export(0));
            let ptr = crate::value::js_nanbox_get_pointer(constructor.get_nanbox_f64()) as usize;
            scope.root_nanbox_f64(if ptr == 0 {
                undefined_f64()
            } else {
                crate::closure::closure_get_dynamic_prop(ptr, "prototype")
            })
        };
        let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 8));
        if crate::value::JSValue::from_bits(prototype.get_nanbox_u64()).is_pointer() {
            obj.with_mut_ptr::<ObjectHeader, _>(|obj_ptr| {
                super::prototype_chain::object_link_class_default_prototype(
                    obj_ptr as usize,
                    prototype.get_nanbox_u64(),
                )
            });
        }
        obj
    };
    // node's own keys, in its order: `message` and `name` are not enumerable.
    let define = |key: &str, value: f64, enumerable: bool| {
        let value = scope.root_nanbox_f64(value);
        let key_ptr = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
        obj.with_mut_ptr::<ObjectHeader, _>(|obj_ptr| {
            super::define_builtin_data_property(
                obj_ptr,
                key_ptr,
                value.get_nanbox_f64(),
                key.to_string(),
                super::PropertyAttrs::new(true, enumerable, true),
            )
        });
    };
    define("message", string_f64(&message), false);
    define(
        "generatedMessage",
        f64::from_bits(crate::value::JSValue::bool(generated).bits()),
        true,
    );
    define("name", string_f64("AssertionError"), false);
    define("code", string_f64("ERR_ASSERTION"), true);
    define("actual", actual.get_nanbox_f64(), true);
    define("expected", expected.get_nanbox_f64(), true);
    // An absent operator surfaces as `undefined` (matching Node), not an
    // empty string. The assert.* helpers always pass a non-empty operator,
    // so this only affects `new AssertionError({ ... })` with no operator.
    define(
        "operator",
        if operator.is_empty() {
            undefined_f64()
        } else {
            string_f64(operator)
        },
        true,
    );
    define("diff", string_f64("simple"), true);
    obj.with_mut_ptr::<ObjectHeader, _>(|obj_ptr| crate::value::js_nanbox_pointer(obj_ptr as i64))
}

/// `AssertionError.prototype.toString`: `${name} [${code}]: ${message}`, read
/// from the receiver like node's own method.
pub(crate) extern "C" fn js_assert_assertion_error_to_string(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let receiver = this.as_f64();
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let read = |key: &str| -> String {
        let value = unsafe {
            crate::value::js_dynamic_object_get_property(
                receiver.get_nanbox_f64(),
                key.as_ptr().cast(),
                key.len(),
            )
        };
        value_to_string(value)
    };
    let name = read("name");
    let code = read("code");
    let message = read("message");
    string_f64(&format!("{name} [{code}]: {message}"))
}

/// `new <assert constructor export>(...)` reached through the export's value
/// (`new ns.AssertionError(o)`, `const { Assert } = require("assert")`).
/// `None` for an export that is no constructor of this module.
pub(crate) unsafe fn assert_export_construct(
    property: &str,
    args: *const f64,
    len: usize,
) -> Option<f64> {
    let options = if len == 0 || args.is_null() {
        undefined_f64()
    } else {
        *args
    };
    match property {
        "AssertionError" => Some(js_assert_assertion_error_ctor(options)),
        "Assert" => Some(js_assert_assert_ctor(options)),
        _ => None,
    }
}

fn throw_assertion(
    message: String,
    actual: f64,
    expected: f64,
    operator: &str,
    generated: bool,
) -> ! {
    // An AssertionError is built outside the error constructors and carries
    // program values (`actual`, `expected`): open.
    crate::exception::throw_open(make_assertion_error(
        message, actual, expected, operator, generated,
    ))
}

fn if_error_value_message(value: f64) -> Option<String> {
    match gc_type_of(value) {
        Some(
            crate::gc_object_type_pat!() | crate::gc_array_type_pat!() | crate::gc::GC_TYPE_ERROR,
        ) => {}
        _ => return None,
    }

    let message = read_property(value, "message");
    if !crate::value::JSValue::from_bits(message.to_bits()).is_any_string() {
        return None;
    }

    let message = value_to_string(message);
    if !message.is_empty() {
        return Some(message);
    }

    let name = read_property(value, "name");
    if crate::value::JSValue::from_bits(name.to_bits()).is_any_string() {
        let name = value_to_string(name);
        if !name.is_empty() {
            return Some(name);
        }
    }

    Some(message)
}

fn inspected_value_to_string(value: f64) -> String {
    let inspected = crate::builtins::js_util_inspect(value, undefined_f64());
    value_to_string(inspected)
}

fn if_error_message(value: f64) -> String {
    let value_message =
        if_error_value_message(value).unwrap_or_else(|| inspected_value_to_string(value));
    format!("ifError got unwanted exception: {value_message}")
}

fn promise_ptr_from_value(value: f64) -> Option<*mut crate::promise::Promise> {
    if crate::promise::js_value_is_promise(value) == 0 {
        return None;
    }
    let ptr = crate::value::js_nanbox_get_pointer(value) as *mut crate::promise::Promise;
    (!ptr.is_null()).then_some(ptr)
}

fn promise_value_from_ptr(promise: *mut crate::promise::Promise) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(promise as *const u8).bits())
}

fn rejected_promise(reason: f64) -> *mut crate::promise::Promise {
    let promise = crate::promise::js_promise_new();
    crate::promise::js_promise_reject(promise, reason);
    promise
}

struct AssertAsyncInput {
    promise: *mut crate::promise::Promise,
    validation_error: bool,
}

fn promise_from_assert_async_input(input: f64) -> AssertAsyncInput {
    if let Some(promise) = promise_ptr_from_value(input) {
        return AssertAsyncInput {
            promise,
            validation_error: false,
        };
    }
    if !is_function_value(input) {
        return AssertAsyncInput {
            promise: rejected_promise(invalid_promise_fn_argument(input)),
            validation_error: true,
        };
    }
    let (promise, validation_error) = match call_block_capturing_throw(input) {
        Ok(value) => match promise_ptr_from_value(value) {
            Some(promise) => (promise, false),
            None => (rejected_promise(invalid_promise_fn_return(value)), true),
        },
        Err(reason) => (rejected_promise(reason.value()), false),
    };
    AssertAsyncInput {
        promise,
        validation_error,
    }
}

/// Node's `expectsError`: throw unless `thrown`, what the block threw or the
/// promise rejected with, is there and matches `expected`.
fn expects_error(
    thrown: Option<f64>,
    expected: f64,
    message: f64,
    operator: &str,
    [missing, mismatch]: [&str; 2],
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let thrown = thrown.map(|value| scope.root_nanbox_f64(value));
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    let actual = || thrown.as_ref().map(|value| value.get_nanbox_f64());
    let split = || split_string_matcher(expected.get_nanbox_f64(), message.get_nanbox_f64());
    check_error_argument(
        actual(),
        expected.get_nanbox_f64(),
        message.get_nanbox_f64(),
    );
    if actual().is_some_and(|actual| expected_error_matches(actual, split().0)) {
        return;
    }
    let fallback = if thrown.is_some() { mismatch } else { missing };
    let text = assertion_message(split().1, fallback);
    let (matcher, message) = split();
    throw_assertion(
        text,
        actual().unwrap_or_else(undefined_f64),
        matcher,
        operator,
        operator == "rejects" && is_null_or_undefined(message),
    )
}

/// Node's `expectsNoError` for a block that threw or a promise that rejected:
/// a `thrown` value that matches `expected`, or any without a matcher, becomes
/// an AssertionError. On return the caller passes `thrown` on unchanged.
fn expects_no_error(thrown: f64, expected: f64, message: f64, operator: &str, fallback: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let thrown = scope.root_nanbox_f64(thrown);
    let (expected, message) = split_string_matcher(expected, message);
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    if !is_null_or_undefined(expected.get_nanbox_f64()) {
        check_matcher_type("expected", "RegExp", expected.get_nanbox_f64());
        if !expected_error_matches(thrown.get_nanbox_f64(), expected.get_nanbox_f64()) {
            return;
        }
    }
    let text = assertion_message(message.get_nanbox_f64(), fallback);
    let generated = operator == "doesNotReject" && is_null_or_undefined(message.get_nanbox_f64());
    throw_assertion(
        text,
        thrown.get_nanbox_f64(),
        undefined_f64(),
        operator,
        generated,
    )
}

/// Run `check` with the matcher and message a [`closure3`] reaction captured,
/// and settle the assertion's own promise with what it returns or throws. A
/// throw that left the reaction would reject a promise the program never sees.
fn settle_assertion(
    closure: *const crate::closure::ClosureHeader,
    check: impl FnOnce(f64, f64),
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(promise_value_from_ptr(
        crate::closure::closure_capture_ref(closure, 0) as *mut crate::promise::Promise,
    ));
    let expected = crate::closure::js_closure_get_capture_f64(closure, 1);
    let message = crate::closure::js_closure_get_capture_f64(closure, 2);
    let outcome = crate::exception::catch_js_throw(|| check(expected, message));
    let promise = crate::value::js_nanbox_get_pointer(result.get_nanbox_f64())
        as *mut crate::promise::Promise;
    match outcome {
        Ok(()) => crate::promise::js_promise_resolve(promise, undefined_f64()),
        Err(error) => crate::promise::js_promise_reject(promise, error),
    }
    undefined_f64()
}

const REJECTS_FALLBACKS: [&str; 2] = [
    "Missing expected rejection",
    "The rejection did not match the expected matcher",
];

extern "C" fn assert_rejects_fulfilled(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    settle_assertion(closure, |expected, message| {
        expects_error(None, expected, message, "rejects", REJECTS_FALLBACKS)
    })
}

extern "C" fn assert_rejects_rejected(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    settle_assertion(closure, |expected, message| {
        expects_error(
            Some(reason),
            expected,
            message,
            "rejects",
            REJECTS_FALLBACKS,
        )
    })
}

extern "C" fn assert_does_not_reject_fulfilled(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    settle_assertion(closure, |_, _| {})
}

extern "C" fn assert_does_not_reject_rejected(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    settle_assertion(closure, |expected, message| {
        expects_no_error(
            reason.get_nanbox_f64(),
            expected,
            message,
            "doesNotReject",
            "Got unwanted rejection",
        );
        crate::exception::throw_program_value(reason.get_nanbox_f64())
    })
}

/// The promise of `rejects`/`doesNotReject`: `input` settled through the two
/// reactions, which both capture `expected` and `message`.
fn assert_async(
    input: f64,
    expected: f64,
    message: f64,
    [on_fulfilled, on_rejected]: [*const crate::closure::JsFunctionInfo; 2],
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    let source = promise_from_assert_async_input(input);
    if source.validation_error {
        return promise_value_from_ptr(source.promise);
    }
    let source = scope.root_raw_mut_ptr(source.promise);
    let result = scope.root_raw_mut_ptr(crate::promise::js_promise_new());
    let on_fulfilled =
        scope.root_raw_const_ptr(closure3(on_fulfilled, &result, &expected, &message));
    let on_rejected = closure3(on_rejected, &result, &expected, &message);
    source.with_mut_ptr(|source| {
        on_fulfilled.with_const_ptr(|on_fulfilled| {
            crate::promise::js_promise_then(source, on_fulfilled, on_rejected)
        })
    });
    result.with_mut_ptr(promise_value_from_ptr)
}

/// A reaction that captures `result`, `expected` and `message`.
fn closure3(
    func: *const crate::closure::JsFunctionInfo,
    result: &crate::gc::RuntimeHandle<'_>,
    expected: &crate::gc::RuntimeHandle<'_>,
    message: &crate::gc::RuntimeHandle<'_>,
) -> *const crate::closure::ClosureHeader {
    let closure = crate::closure::js_closure_alloc(func, 3);
    result.with_mut_ptr::<crate::promise::Promise, _>(|result| {
        crate::closure::closure_set_capture_ref(closure, 0, result as i64)
    });
    crate::closure::js_closure_set_capture_f64(closure, 1, expected.get_nanbox_f64());
    crate::closure::js_closure_set_capture_f64(closure, 2, message.get_nanbox_f64());
    closure
}

fn assert_same_value(actual: f64, expected: f64) -> bool {
    #[inline(always)]
    fn numeric_value(raw: f64) -> Option<f64> {
        let bits = raw.to_bits();
        let value = crate::value::JSValue::from_bits(bits);
        // Plain IEEE-754 values, including the canonical raw NaN bucket
        // (0x7FF8) and all negative numbers, are numbers. Perry tagged
        // values use 0x7FF9..=0x7FFF, so do not classify them as NaN just
        // because f64::is_nan observes their NaN-box encoding.
        if value.is_number() {
            Some(raw)
        } else {
            None
        }
    }

    // Node assert.strictEqual follows SameValue semantics: NaN equals NaN,
    // but +0 and -0 are different.
    if let (Some(actual_num), Some(expected_num)) = (numeric_value(actual), numeric_value(expected))
    {
        if actual_num.is_nan() && expected_num.is_nan() {
            return true;
        }
        if actual_num == 0.0 && expected_num == 0.0 {
            return actual_num.to_bits() == expected_num.to_bits();
        }
        return actual_num == expected_num;
    }

    crate::value::js_jsvalue_equals(actual, expected) != 0
}

crate::fn_info!(#[realm(throws = passes(1))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_ok(value: f64, message: f64) -> f64 {
    if crate::value::js_is_truthy(value) != 0 {
        return undefined_f64();
    }
    if crate::error::is_error_like(message) {
        // The program's own error passed as the message is thrown as is.
        crate::exception::throw_program_value(message);
    }
    throw_assertion(
        assertion_message(message, "The expression evaluated to a falsy value"),
        value,
        f64::from_bits(crate::value::JSValue::bool(true).bits()),
        "==",
        is_null_or_undefined(message),
    )
}
);

crate::fn_info!(#[realm(throws = passes(0))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_fail(message: f64) -> f64 {
    if crate::error::is_error_like(message) {
        // The program's own error passed as the message is thrown as is.
        crate::exception::throw_program_value(message);
    }
    throw_assertion(
        assertion_message(message, "Failed"),
        undefined_f64(),
        undefined_f64(),
        "fail",
        is_null_or_undefined(message),
    )
}
);

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_strict_equal(actual: f64, expected: f64, message: f64) -> f64 {
    if assert_same_value(actual, expected) {
        return undefined_f64();
    }
    throw_assertion(
        assertion_message(message, "Expected values to be strictly equal:"),
        actual,
        expected,
        "strictEqual",
        is_null_or_undefined(message),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_strict_equal(actual: f64, expected: f64, message: f64) -> f64 {
    if !assert_same_value(actual, expected) {
        return undefined_f64();
    }
    throw_assertion(
        assertion_message(
            message,
            "Expected actual to be strictly unequal to expected",
        ),
        actual,
        expected,
        "notStrictEqual",
        is_null_or_undefined(message),
    )
}

/// The loose equality of `assert.equal` / `assert.notEqual` is the `==`
/// operator, with its ToPrimitive and BigInt rules.
fn assert_loose_eq(actual: f64, expected: f64) -> bool {
    crate::builtins::js_loose_eq(
        crate::value::JSValue::from_bits(actual.to_bits()),
        crate::value::JSValue::from_bits(expected.to_bits()),
    )
    .as_bool()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_equal(actual: f64, expected: f64, message: f64) -> f64 {
    if assert_loose_eq(actual, expected) {
        return undefined_f64();
    }
    throw_assertion(
        assertion_message(message, "Expected values to be loosely equal"),
        actual,
        expected,
        "==",
        is_null_or_undefined(message),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_equal(actual: f64, expected: f64, message: f64) -> f64 {
    if !assert_loose_eq(actual, expected) {
        return undefined_f64();
    }
    throw_assertion(
        assertion_message(message, "Expected values to be loosely unequal"),
        actual,
        expected,
        "!=",
        is_null_or_undefined(message),
    )
}

/// Throw the AssertionError of `operator` unless the deep equality of `actual`
/// and `expected` is `wanted`. The comparison can run a getter that moves its operands.
fn assert_comparison(
    mode: Mode,
    wanted: bool,
    [actual, expected, message]: [f64; 3],
    fallback: &str,
    operator: &str,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let actual = scope.root_nanbox_f64(actual);
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    if deep_equal(actual.get_nanbox_f64(), expected.get_nanbox_f64(), mode) == wanted {
        return undefined_f64();
    }
    let text = assertion_message(message.get_nanbox_f64(), fallback);
    throw_assertion(
        text,
        actual.get_nanbox_f64(),
        expected.get_nanbox_f64(),
        operator,
        is_null_or_undefined(message.get_nanbox_f64()),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_deep_strict_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        Mode::Strict,
        true,
        [actual, expected, message],
        "Expected values to be deeply strictly equal",
        "deepStrictEqual",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_deep_strict_equal_skip_prototype(
    actual: f64,
    expected: f64,
    message: f64,
) -> f64 {
    assert_comparison(
        Mode::SkipPrototype,
        true,
        [actual, expected, message],
        "Expected values to be deeply strictly equal",
        "deepStrictEqual",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_partial_deep_strict_equal(
    actual: f64,
    expected: f64,
    message: f64,
) -> f64 {
    assert_comparison(
        Mode::Partial,
        true,
        [actual, expected, message],
        "Expected values to be partially deeply strictly equal",
        "partialDeepStrictEqual",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_deep_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        Mode::Loose,
        true,
        [actual, expected, message],
        "Expected values to be deeply equal",
        "deepEqual",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_deep_strict_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        Mode::Strict,
        false,
        [actual, expected, message],
        "Expected actual not to be deeply strictly equal to expected",
        "notDeepStrictEqual",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_deep_strict_equal_skip_prototype(
    actual: f64,
    expected: f64,
    message: f64,
) -> f64 {
    assert_comparison(
        Mode::SkipPrototype,
        false,
        [actual, expected, message],
        "Expected actual not to be deeply strictly equal to expected",
        "notDeepStrictEqual",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_deep_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        Mode::Loose,
        false,
        [actual, expected, message],
        "Expected actual not to be deeply equal to expected",
        "notDeepEqual",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_match(actual: f64, expected: f64, message: f64) -> f64 {
    let re = validate_regexp_argument(expected);
    validate_assert_match_string(actual, expected, message, "match");
    if regex_test_string(re, actual) {
        return undefined_f64();
    }
    throw_assertion(
        assertion_message(message, "The input did not match the regular expression"),
        actual,
        expected,
        "match",
        is_null_or_undefined(message),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_does_not_match(actual: f64, expected: f64, message: f64) -> f64 {
    let re = validate_regexp_argument(expected);
    validate_assert_match_string(actual, expected, message, "doesNotMatch");
    if !regex_test_string(re, actual) {
        return undefined_f64();
    }
    throw_assertion(
        assertion_message(
            message,
            "The input was expected to not match the regular expression",
        ),
        actual,
        expected,
        "doesNotMatch",
        is_null_or_undefined(message),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_throws(block: f64, expected: f64, message: f64) -> f64 {
    if !is_function_value(block) {
        invalid_function_argument("fn", block);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    let thrown = call_block_capturing_throw(block).err();
    expects_error(
        thrown.map(|thrown| thrown.value()),
        expected.get_nanbox_f64(),
        message.get_nanbox_f64(),
        "throws",
        [
            "Missing expected exception",
            "The thrown error did not match the expected matcher",
        ],
    );
    undefined_f64()
}

/// A throw that does not match the matcher leaves unchanged; one that does, or
/// any without a matcher, becomes an AssertionError.
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_does_not_throw(block: f64, expected: f64, message: f64) -> f64 {
    if !is_function_value(block) {
        invalid_function_argument("fn", block);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    let Err(thrown) = call_block_capturing_throw(block) else {
        return undefined_f64();
    };
    let thrown = thrown.root(&scope);
    expects_no_error(
        thrown.value(),
        expected.get_nanbox_f64(),
        message.get_nanbox_f64(),
        "doesNotThrow",
        "Got unwanted exception",
    );
    crate::exception::rethrow_caught(thrown.caught())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_rejects(input: f64, expected: f64, message: f64) -> f64 {
    assert_async(
        input,
        expected,
        message,
        [
            crate::fn_info!(assert_rejects_fulfilled, 1),
            crate::fn_info!(assert_rejects_rejected, 1),
        ],
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_does_not_reject(input: f64, expected: f64, message: f64) -> f64 {
    assert_async(
        input,
        expected,
        message,
        [
            crate::fn_info!(assert_does_not_reject_fulfilled, 1),
            crate::fn_info!(assert_does_not_reject_rejected, 1),
        ],
    )
}

/// `new assert.AssertionError({actual, expected, operator, message, ...})`
/// constructor. Reuses `make_assertion_error` so the resulting object is
/// linked to `assert.AssertionError.prototype` (and through it to
/// `Error.prototype`) and has the standard `actual` / `expected` /
/// `operator` / `code` / `message` / `generatedMessage` fields Node
/// attaches.
///
/// #3034 — Node requires an options object: a missing/null/primitive
/// `options` throws `TypeError [ERR_INVALID_ARG_TYPE]`. When `message` is
/// absent, Node generates a default from `actual`/`operator`/`expected`. We
/// emit the generic comparison summary `"<actual> <operator> <expected>"`
/// (the format Node uses for non-diffing operators like `===`, and the one
/// the issue's surface exercises); the elaborate per-operator diff messages
/// for `strictEqual`/`deepStrictEqual`/… are produced by the assert.* helpers
/// themselves, not by this direct-construction path.
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_assertion_error_ctor(options: f64) -> f64 {
    assertion_error_from_options(None, options)
}

/// `super(options)` in a class extending `AssertionError`: initialize the
/// derived receiver, which keeps its own (subclass) prototype.
pub(crate) fn js_assert_assertion_error_init_receiver(receiver: f64, options: f64) -> f64 {
    let jv = crate::value::JSValue::from_bits(receiver.to_bits());
    let receiver = if jv.is_pointer()
        // SAFETY: a POINTER-tagged value; the probe validates the header.
        && unsafe { crate::value::addr_class::try_read_gc_header(jv.as_pointer::<u8>() as usize) }
            .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
    {
        Some(jv.as_pointer::<ObjectHeader>() as *mut ObjectHeader)
    } else {
        None
    };
    assertion_error_from_options(receiver, options)
}

fn assertion_error_from_options(receiver: Option<*mut ObjectHeader>, options: f64) -> f64 {
    let opts_is_obj = {
        let jv = crate::value::JSValue::from_bits(options.to_bits());
        jv.is_pointer() && !jv.as_pointer::<u8>().is_null()
    };
    if !opts_is_obj {
        let message = format!(
            "The \"options\" argument must be of type object. Received {}",
            crate::fs::validate::describe_received(options)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    {
        let read = |key: &str| -> f64 {
            let key_ptr = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
            let obj_ptr =
                crate::value::JSValue::from_bits(options.to_bits()).as_pointer::<ObjectHeader>();
            let v = crate::object::js_object_get_field_by_name_f64(obj_ptr, key_ptr);
            f64::from_bits(v.to_bits())
        };
        let actual = read("actual");
        let expected = read("expected");
        let operator_v = read("operator");
        let message_v = read("message");
        let operator_str = if is_null_or_undefined(operator_v) {
            String::new()
        } else {
            value_to_string(operator_v)
        };
        let (message, generated) = if is_null_or_undefined(message_v) {
            // Node's generated default for a directly-constructed
            // AssertionError is the comparison summary
            // `<actual> <operator> <expected>`, with each absent operand and
            // the operator itself rendered via String() (`undefined` when
            // missing). E.g. `{}` -> "undefined undefined undefined",
            // `{actual:1,expected:2,operator:"==="}` -> "1 === 2".
            let summary = format!(
                "{} {} {}",
                value_to_string(actual),
                value_to_string(operator_v),
                value_to_string(expected)
            );
            (summary, true)
        } else {
            (value_to_string(message_v), false)
        };
        assertion_error_on(
            receiver,
            message,
            actual,
            expected,
            &operator_str,
            generated,
        )
    }
}

fn assert_option_bool(options: f64, key: &str) -> Option<bool> {
    if gc_type_of(options) != Some(crate::gc::GC_TYPE_OBJECT) {
        return None;
    }
    let value = read_property(options, key);
    if crate::value::JSValue::from_bits(value.to_bits()).is_undefined() {
        None
    } else {
        Some(crate::value::js_is_truthy(value) != 0)
    }
}

/// `new assert.Assert(options)` constructor. Instances are represented as
/// native-module namespace objects with private module names that encode the
/// option-sensitive dispatch mode.
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_assert_ctor(options: f64) -> f64 {
    let strict = assert_option_bool(options, "strict").unwrap_or(true);
    let skip_prototype = assert_option_bool(options, "skipPrototype").unwrap_or(false);
    let module_name = match (strict, skip_prototype) {
        (false, false) => "assert.instance",
        (false, true) => "assert.instance.skip",
        (true, false) => "assert/strict.instance",
        (true, true) => "assert/strict.instance.skip",
    };
    let instance = js_create_native_module_namespace(module_name.as_ptr(), module_name.len());
    let jv = crate::value::JSValue::from_bits(instance.to_bits());
    if jv.is_pointer() {
        let obj = jv.as_pointer::<ObjectHeader>() as *mut ObjectHeader;
        if !obj.is_null() {
            let ctor = super::native_module::assert_assert_export(0);
            let key = crate::string::js_string_from_bytes(
                b"constructor".as_ptr(),
                "constructor".len() as u32,
            );
            super::define_builtin_data_property(
                obj,
                key,
                ctor,
                "constructor".to_string(),
                super::PropertyAttrs::new(true, false, true),
            );
        }
    }
    instance
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_if_error(value: f64) -> f64 {
    if is_null_or_undefined(value) {
        return undefined_f64();
    }
    throw_assertion(if_error_message(value), value, null_f64(), "ifError", false)
}

#[cfg(all(test, feature = "regex-engine"))]
mod regexp_matcher_tests {
    use super::*;

    fn jsstr(bytes: &[u8]) -> *mut crate::StringHeader {
        crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
    }

    fn error_value(message: &[u8]) -> f64 {
        let err = crate::error::js_error_new_with_message(jsstr(message));
        crate::value::js_nanbox_pointer(err as i64)
    }

    fn regexp_value(pattern: &[u8]) -> f64 {
        let re = crate::regex::js_regexp_new(jsstr(pattern), jsstr(b""));
        crate::value::js_nanbox_pointer(re as i64)
    }

    /// Node tests a RegExp matcher against `String(thrown)` only. An anchored
    /// pattern that matches the bare message must NOT match, because
    /// `String(new Error("nope"))` is `"Error: nope"`.
    #[test]
    fn regexp_matcher_tests_the_stringified_error_not_the_message() {
        let thrown = error_value(b"nope");
        assert!(!expected_error_matches(thrown, regexp_value(b"^nope")));
        assert!(expected_error_matches(
            thrown,
            regexp_value(b"^Error: nope$")
        ));
    }

    /// A RegExp is a terminal matcher category: a non-match returns `false` so
    /// the caller reports an `AssertionError`, instead of falling through to
    /// `js_instanceof_dynamic(thrown, regexp)`, which throws a `TypeError`.
    #[test]
    fn non_matching_regexp_is_terminal() {
        assert!(!expected_error_matches(
            error_value(b"nope"),
            regexp_value(b"will-not-match")
        ));
    }

    /// An arrow-function validator has no `prototype`; Node skips the
    /// `instanceof` check and calls it. It must not throw a TypeError.
    #[test]
    fn arrow_validator_without_prototype_is_called() {
        extern "C" fn accept_all(
            _closure: *const crate::closure::ClosureHeader,
            _this: crate::closure::JsThis,
            _arg: f64,
        ) -> f64 {
            f64::from_bits(crate::value::JSValue::bool(true).bits())
        }
        let validator = crate::closure::js_closure_alloc(crate::fn_info!(accept_all, 1), 0);
        let validator = crate::value::js_nanbox_pointer(validator as i64);
        assert!(expected_error_matches(error_value(b"x"), validator));
    }

    /// An object validator compares every own key, including fields an Error
    /// subclass sets (`{ status: 503 }`), not only name/message/code/errno.
    #[test]
    fn object_validator_compares_custom_fields() {
        let thrown = error_value(b"x");
        let thrown_ptr =
            crate::value::JSValue::from_bits(thrown.to_bits()).as_pointer::<ObjectHeader>();
        crate::object::js_object_set_field_by_name(thrown_ptr as *mut _, jsstr(b"status"), 503.0);
        let validator = crate::object::js_object_alloc(0, 1);
        crate::object::js_object_set_field_by_name(validator, jsstr(b"status"), 503.0);
        let validator = crate::value::js_nanbox_pointer(validator as i64);
        assert!(expected_error_matches(thrown, validator));
        let other = crate::object::js_object_alloc(0, 1);
        crate::object::js_object_set_field_by_name(other, jsstr(b"status"), 400.0);
        let other = crate::value::js_nanbox_pointer(other as i64);
        assert!(!expected_error_matches(thrown, other));
    }

    /// `assert.throws(fn, "label")`: the string is the message, not a matcher.
    #[test]
    fn string_second_argument_is_the_message() {
        let label = string_f64("label");
        let (expected, message) = split_string_matcher(label, undefined_f64());
        assert!(is_null_or_undefined(expected));
        assert_eq!(message.to_bits(), label.to_bits());
        assert!(expected_error_matches(error_value(b"x"), expected));
    }

    /// A RegExp *value on a validator key* is a different matcher and is still
    /// tested against that property, not against the stringified error.
    #[test]
    fn validator_key_regexp_still_tests_the_property() {
        let thrown = error_value(b"bad value");
        let validator = crate::object::js_object_alloc(0, 1);
        crate::object::js_object_set_field_by_name(
            validator,
            jsstr(b"message"),
            regexp_value(b"^bad"),
        );
        let validator = crate::value::js_nanbox_pointer(validator as i64);
        assert!(expected_error_matches(thrown, validator));
    }
}
