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
    // `undefined` given as the message is the same here as no message, which Node
    // tells apart by the argument count.
    let has_message = !crate::value::JSValue::from_bits(message.to_bits()).is_undefined();
    if is_string_value(expected) && !has_message {
        let Some(thrown) = thrown else { return };
        let scope = crate::gc::RuntimeHandleScope::new();
        let thrown = scope.root_nanbox_f64(thrown);
        let label = scope.root_nanbox_f64(expected);
        let thrown = thrown.get_nanbox_f64();
        let (what, text) = if is_non_null_object(thrown) {
            ("error message", read_property(thrown, "message"))
        } else {
            ("error", thrown)
        };
        // Lone surrogates are lost in a Rust string: compare the JS ones.
        if crate::value::js_jsvalue_equals(text, label.get_nanbox_f64()) != 0 {
            let label = value_to_string(label.get_nanbox_f64());
            crate::fs::validate::throw_type_error_with_code(
                &format!(
                    "The \"error/message\" argument is ambiguous. The {what} \"{label}\" is identical to the message."
                ),
                "ERR_AMBIGUOUS_ARGUMENT",
            );
        }
        return;
    }
    if !is_non_null_object(expected) && !is_function_value(expected) {
        invalid_matcher("error", "Error, RegExp, or Object", expected);
    }
}

fn invalid_matcher(argument: &str, classes: &str, matcher: f64) -> ! {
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

/// Node's `!message`: an empty string counts as no message.
fn is_falsy(value: f64) -> bool {
    crate::value::js_is_truthy(value) == 0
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
    regexp_ptr(pattern)?;
    // `String(input)` can run a `toString` and move the RegExp.
    let scope = crate::gc::RuntimeHandleScope::new();
    let pattern = scope.root_nanbox_f64(pattern);
    let input_string = value_to_string(input);
    let input_ptr =
        crate::string::js_string_from_bytes(input_string.as_ptr(), input_string.len() as u32);
    Some(crate::regex::hooked::test(regexp_ptr(pattern.get_nanbox_f64())?, input_ptr) != 0)
}

/// Regex engine gated off: no RegExp value can exist, so `expected` is never a
/// RegExp — report "not a RegExp matcher" so callers fall to their non-regex
/// comparison path.
#[cfg(not(feature = "regex-engine"))]
fn regex_test_value(_pattern: f64, _input: f64) -> Option<bool> {
    None
}

#[cfg(feature = "regex-engine")]
fn regex_test_string(pattern: &crate::gc::RuntimeHandle<'_>, input: f64) -> bool {
    // Getting the pointer of a short string can collect and move the RegExp.
    let input_ptr =
        crate::value::js_get_string_pointer_unified(input) as *const crate::StringHeader;
    !input_ptr.is_null()
        && regexp_ptr(pattern.get_nanbox_f64())
            .is_some_and(|re| crate::regex::hooked::test(re, input_ptr) != 0)
}

#[cfg(not(feature = "regex-engine"))]
fn regex_test_string(_pattern: &crate::gc::RuntimeHandle<'_>, _input: f64) -> bool {
    false
}

/// Node's `internalMatch`: `actual` must be a string whose match against the
/// RegExp `expected` is `wanted`.
fn assert_regexp(
    wanted: bool,
    [actual, expected, message]: [f64; 3],
    fallback: &str,
    operator: &str,
) -> f64 {
    if regexp_ptr(expected).is_none() {
        let text = format!(
            "The \"regexp\" argument must be an instance of RegExp. Received {}",
            crate::fs::validate::describe_received(expected)
        );
        crate::fs::validate::throw_type_error_with_code(&text, "ERR_INVALID_ARG_TYPE");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let actual = scope.root_nanbox_f64(actual);
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    let not_a_string = (!is_string_value(actual.get_nanbox_f64())).then(|| {
        format!(
            "The \"string\" argument must be of type string. Received {}",
            crate::fs::validate::describe_received(actual.get_nanbox_f64())
        )
    });
    if not_a_string.is_none() && regex_test_string(&expected, actual.get_nanbox_f64()) == wanted {
        return undefined_f64();
    }
    let message = message.get_nanbox_f64();
    fail_assertion(
        [
            actual.get_nanbox_f64(),
            expected.get_nanbox_f64(),
            given_or_undefined(message),
        ],
        not_a_string.as_deref().unwrap_or(fallback),
        operator,
        Some(crate::value::JSValue::from_bits(message.to_bits()).is_undefined()),
    )
}

fn read_property(value: f64, key: &str) -> f64 {
    // Making the key can collect and move the object.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = string_f64(key);
    read_key(&value, key)
}

fn read_key(object: &crate::gc::RuntimeHandle<'_>, key: f64) -> f64 {
    if !crate::value::JSValue::from_bits(object.get_nanbox_u64()).is_pointer() {
        return undefined_f64();
    }
    // Getting the pointer of a short string can collect and move the object.
    let key = crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
    super::field_get_set::get_field_by_name_of_value(object.get_nanbox_f64(), key)
}

/// Node's validation object: the thrown object must have every own enumerable
/// key of `expected` (`name` and `message` too when it is an Error) with a
/// deep-strict-equal value, or a string that a RegExp there matches. The reads
/// are Node's, in its order, because a getter can see them or change the thrown
/// object; a mismatch without a message (not `labelled`) reads every key again.
fn object_matcher_matches(actual: f64, expected: f64, labelled: bool) -> bool {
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
    let length = || keys.with_const_ptr(|keys| crate::array::js_array_length(keys));
    if crate::error::is_error_like(expected.get_nanbox_f64()) {
        for name in ["name", "message"] {
            let name = string_f64(name);
            keys.set_raw_mut_ptr(
                keys.with_mut_ptr(|keys| crate::array::js_array_push_f64(keys, name)),
            );
        }
    } else if length() == 0 {
        let text = format!(
            "The argument 'error' may not be an empty object. Received {}",
            inspected_value_to_string(expected.get_nanbox_f64())
        );
        crate::fs::validate::throw_type_error_with_code(&text, "ERR_INVALID_ARG_VALUE");
    }
    // The keys stay JS strings: a Rust one loses a lone surrogate.
    let key = |index: u32| keys.with_const_ptr(|keys| crate::array::js_array_get_f64(keys, index));
    let read = |object: &crate::gc::RuntimeHandle<'_>, index: u32| read_key(object, key(index));
    let has = |object: &crate::gc::RuntimeHandle<'_>, index: u32| {
        let present = crate::object::js_object_has_property(object.get_nanbox_f64(), key(index));
        crate::value::js_is_truthy(present) != 0
    };
    let regexp_matches = |index: u32| {
        if !is_string_value(read(&actual, index)) || regexp_ptr(read(&expected, index)).is_none() {
            return false;
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let pattern = scope.root_nanbox_f64(read(&expected, index));
        let input = read(&actual, index);
        regex_test_value(pattern.get_nanbox_f64(), input) == Some(true)
    };
    let equals = |index: u32| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let found = scope.root_nanbox_f64(read(&actual, index));
        let wanted = read(&expected, index);
        deep_equal(found.get_nanbox_f64(), wanted, Mode::Strict)
    };
    let matches =
        (0..length()).all(|index| regexp_matches(index) || (has(&actual, index) && equals(index)));
    if !matches && !labelled {
        for index in (0..length()).filter(|&index| has(&actual, index)) {
            read(&actual, index);
        }
        for index in (0..length()).filter(|&index| has(&expected, index)) {
            let shown = if regexp_matches(index) {
                &actual
            } else {
                &expected
            };
            read(shown, index);
        }
    }
    matches
}

fn expected_error_matches(thrown: f64, expected: f64, labelled: bool) -> bool {
    if is_null_or_undefined(expected) {
        return true;
    }
    // A RegExp matcher is a complete, terminal matcher category: Node tests it
    // against `String(thrown)` and nothing else, and a non-match is an
    // AssertionError — never a fallthrough to the instanceof /
    // validation-function checks below (`instanceof` against a RegExp throws a
    // TypeError). Retrying the pattern against
    // `thrown.message` was a second, non-Node chance that wrongly accepted
    // anchored patterns: `/^nope/` matched `new Error("nope")` even though
    // `String(err)` is `"Error: nope"`. A RegExp *value on a validator key*
    // (`{ message: /bad/ }`) is a different thing and is still tested against
    // that property in `object_matcher_matches`.
    if let Some(matches_thrown) = regex_test_value(expected, thrown) {
        return matches_thrown;
    }
    // An object validator is a property matcher, never a constructor.
    if is_non_null_object(expected) {
        return object_matcher_matches(thrown, expected, labelled);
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
    // Any other Error class is a class the thrown value is no instance of. A
    // function that is none is a validator: it matches by returning `true`,
    // and what it throws leaves the assertion.
    let error = crate::object::builtin_constructor_value("Error");
    if unsafe { crate::object::js_object_is_prototype_of_value(error, expected.get_nanbox_f64()) } {
        return false;
    }
    let receiver = crate::value::js_nanbox_pointer(js_object_alloc(0, 0) as i64);
    let args = [thrown.get_nanbox_f64()];
    let accepted = unsafe {
        crate::closure::js_native_call_value(
            expected.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(receiver),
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

/// Node's `message || default`: a falsy message counts as none.
fn given_or_undefined(message: f64) -> f64 {
    if is_falsy(message) {
        undefined_f64()
    } else {
        message
    }
}

/// Node's `innerFail`: the text of the message a failed assertion was given. A
/// string is the text, an Error is thrown as it is, a function makes the text
/// from the operands (another result, or a throw, counts as no message), and any
/// other type is refused. `undefined` counts as absent: the entry points do not
/// receive the argument count, by which Node refuses an explicit `undefined`.
fn message_text(
    actual: &crate::gc::RuntimeHandle<'_>,
    expected: &crate::gc::RuntimeHandle<'_>,
    message: f64,
) -> Option<String> {
    if crate::value::JSValue::from_bits(message.to_bits()).is_undefined() {
        return None;
    }
    if is_string_value(message) {
        return Some(value_to_string(message));
    }
    // The instance check can run a Proxy trap.
    let scope = crate::gc::RuntimeHandleScope::new();
    let message = scope.root_nanbox_f64(message);
    if crate::error::is_error_like(message.get_nanbox_f64()) {
        crate::exception::throw_program_value(message.get_nanbox_f64());
    }
    if is_function_value(message.get_nanbox_f64()) {
        let made = crate::exception::catch_js_throw(|| {
            let args = [actual.get_nanbox_f64(), expected.get_nanbox_f64()];
            unsafe {
                crate::closure::js_native_call_value(
                    message.get_nanbox_f64(),
                    crate::closure::plain_call_receiver(),
                    args.as_ptr(),
                    2,
                )
            }
        });
        return made
            .ok()
            .filter(|made| is_string_value(*made))
            .map(value_to_string);
    }
    let text = format!(
        "The \"message\" argument must be one of type string or function. Received {}",
        crate::fs::validate::describe_received(message.get_nanbox_f64())
    );
    crate::fs::validate::throw_type_error_with_code(&text, "ERR_INVALID_ARG_TYPE")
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
    receiver: Option<crate::gc::RuntimeHandle<'_>>,
    message: String,
    actual: f64,
    expected: f64,
    operator: &str,
    generated: bool,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let actual = scope.root_nanbox_f64(actual);
    let expected = scope.root_nanbox_f64(expected);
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

/// Throw the AssertionError of `operator` with the text of `message`, or
/// `fallback` without one. `generated` is `generatedMessage` where Node sets it
/// itself; otherwise it is true for no text and for an empty one.
fn fail_assertion(
    [actual, expected, message]: [f64; 3],
    fallback: &str,
    operator: &str,
    generated: Option<bool>,
) -> ! {
    let scope = crate::gc::RuntimeHandleScope::new();
    let actual = scope.root_nanbox_f64(actual);
    let expected = scope.root_nanbox_f64(expected);
    let text = message_text(&actual, &expected, message);
    let generated = generated.unwrap_or(text.as_deref().is_none_or(str::is_empty));
    throw_assertion(
        text.unwrap_or_else(|| fallback.to_string()),
        actual.get_nanbox_f64(),
        expected.get_nanbox_f64(),
        operator,
        generated,
    )
}

fn if_error_value_message(value: f64) -> Option<String> {
    match gc_type_of(value) {
        Some(
            crate::gc_object_type_pat!() | crate::gc_array_type_pat!() | crate::gc::GC_TYPE_ERROR,
        ) => {}
        _ => return None,
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let message = read_property(value.get_nanbox_f64(), "message");
    if !crate::value::JSValue::from_bits(message.to_bits()).is_any_string() {
        return None;
    }

    let message = value_to_string(message);
    if !message.is_empty() {
        return Some(message);
    }

    let name = read_property(value.get_nanbox_f64(), "name");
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

fn if_error_message(value: &crate::gc::RuntimeHandle<'_>) -> String {
    let value_message = if_error_value_message(value.get_nanbox_f64())
        .unwrap_or_else(|| inspected_value_to_string(value.get_nanbox_f64()));
    format!("ifError got unwanted exception: {value_message}")
}

/// Node's `checkIsPromise`: a promise, or an object with callable `then` and
/// `catch`. Reading them can throw.
fn is_promise_like(value: f64) -> bool {
    if crate::promise::js_value_is_promise(value) != 0 {
        return true;
    }
    if !is_non_null_object(value) {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    ["then", "catch"]
        .iter()
        .all(|key| is_function_value(read_property(value.get_nanbox_f64(), key)))
}

fn promise_value_from_ptr(promise: *mut crate::promise::Promise) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(promise as *const u8).bits())
}

fn rejected_promise(reason: f64) -> *mut crate::promise::Promise {
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let promise = crate::promise::js_promise_new();
    crate::promise::js_promise_reject(promise, reason.get_nanbox_f64());
    promise
}

/// Node's `waitForActual`: the promise to watch, or the reason the assertion
/// rejects with unchecked, which includes what a function throws synchronously.
fn promise_from_assert_async_input(input: f64) -> Result<*mut crate::promise::Promise, f64> {
    let is_call = is_function_value(input);
    let value = if is_call {
        call_block_capturing_throw(input).map_err(|reason| reason.value())?
    } else {
        input
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    if crate::exception::catch_js_throw(|| is_promise_like(value.get_nanbox_f64()))? {
        // What `await` throws on the way to the promise counts as its rejection.
        return Ok(
            crate::promise::js_promise_resolved_catching(value.get_nanbox_f64())
                .unwrap_or_else(rejected_promise),
        );
    }
    Err(if is_call {
        invalid_promise_fn_return(value.get_nanbox_f64())
    } else {
        invalid_promise_fn_argument(value.get_nanbox_f64())
    })
}

/// The `: label` of a missing or an unwanted throw, a period without a label.
fn label_details(message: f64) -> String {
    if is_falsy(message) {
        ".".to_string()
    } else {
        format!(": {}", value_to_string(message))
    }
}

/// Node's `expectsError`: throw unless `thrown`, what the block threw or the
/// promise rejected with, is there and matches `expected`. The message of a
/// missing throw (`what` was missed) always counts as given, as in Node. Of the
/// mismatches only the one of an object validator reads the message like the
/// other assertions; the rest turn any message, an Error included, into text.
fn expects_error(thrown: Option<f64>, expected: f64, message: f64, operator: &str, what: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let thrown = thrown.map(|value| scope.root_nanbox_f64(value));
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    let actual = || thrown.as_ref().map(|value| value.get_nanbox_f64());
    check_error_argument(
        actual(),
        expected.get_nanbox_f64(),
        message.get_nanbox_f64(),
    );
    let (matcher, label) =
        split_string_matcher(expected.get_nanbox_f64(), message.get_nanbox_f64());
    let matcher = scope.root_nanbox_f64(matcher);
    let label = scope.root_nanbox_f64(label);
    let Some(actual) = &thrown else {
        let name = || matcher_name(matcher.get_nanbox_f64());
        let name = if is_falsy(name()) {
            String::new()
        } else {
            format!(" ({})", value_to_string(name()))
        };
        let details = label_details(label.get_nanbox_f64());
        throw_assertion(
            format!("Missing expected {what}{name}{details}"),
            undefined_f64(),
            matcher.get_nanbox_f64(),
            operator,
            false,
        )
    };
    let labelled = !is_falsy(label.get_nanbox_f64());
    if expected_error_matches(actual.get_nanbox_f64(), matcher.get_nanbox_f64(), labelled) {
        return;
    }
    let compared_keys = is_non_null_object(actual.get_nanbox_f64())
        && is_non_null_object(matcher.get_nanbox_f64())
        && regexp_ptr(matcher.get_nanbox_f64()).is_none();
    let mismatch = format!("The {what} did not match the expected matcher");
    if compared_keys || !labelled {
        fail_assertion(
            [
                actual.get_nanbox_f64(),
                matcher.get_nanbox_f64(),
                given_or_undefined(label.get_nanbox_f64()),
            ],
            &mismatch,
            operator,
            None,
        )
    }
    let text = value_to_string(label.get_nanbox_f64());
    throw_assertion(
        text,
        actual.get_nanbox_f64(),
        matcher.get_nanbox_f64(),
        operator,
        false,
    )
}

/// `error?.name` of the matcher of a missing throw.
fn matcher_name(matcher: f64) -> f64 {
    if is_null_or_undefined(matcher) {
        return undefined_f64();
    }
    let key = b"name";
    unsafe { crate::value::js_dynamic_object_get_property(matcher, key.as_ptr().cast(), key.len()) }
}

/// Node's `expectsNoError` for a block that threw or a promise that rejected:
/// a `thrown` value that matches `expected`, or any without a matcher, becomes
/// an AssertionError. On return the caller passes `thrown` on unchanged.
fn expects_no_error(thrown: f64, expected: f64, message: f64, operator: &str, what: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let thrown = scope.root_nanbox_f64(thrown);
    let (expected, message) = split_string_matcher(expected, message);
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    let matcher = expected.get_nanbox_f64();
    if crate::value::js_is_truthy(matcher) != 0 {
        if !is_function_value(matcher) && regexp_ptr(matcher).is_none() {
            invalid_matcher("expected", "RegExp", matcher);
        }
        if !expected_error_matches(thrown.get_nanbox_f64(), matcher, true) {
            return;
        }
    }
    let details = label_details(message.get_nanbox_f64());
    let found = value_to_string(read_property(thrown.get_nanbox_f64(), "message"));
    throw_assertion(
        format!("Got unwanted {what}{details}\nActual message: \"{found}\""),
        thrown.get_nanbox_f64(),
        expected.get_nanbox_f64(),
        operator,
        false,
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

extern "C" fn assert_rejects_fulfilled(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    settle_assertion(closure, |expected, message| {
        expects_error(None, expected, message, "rejects", "rejection")
    })
}

extern "C" fn assert_rejects_rejected(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    settle_assertion(closure, |expected, message| {
        expects_error(Some(reason), expected, message, "rejects", "rejection")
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
            "rejection",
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
    let source = match promise_from_assert_async_input(input) {
        Ok(source) => scope.root_raw_mut_ptr(source),
        Err(reason) => return promise_value_from_ptr(rejected_promise(reason)),
    };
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
    let absent = is_null_or_undefined(message);
    let message = if absent { undefined_f64() } else { message };
    let expected = f64::from_bits(crate::value::JSValue::bool(true).bits());
    fail_assertion(
        [value, expected, message],
        "The expression evaluated to a falsy value",
        "==",
        Some(absent),
    )
}
);

crate::fn_info!(#[realm(throws = passes(0))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_fail(message: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let message = scope.root_nanbox_f64(message);
    if crate::error::is_error_like(message.get_nanbox_f64()) {
        // The program's own error passed as the message is thrown as is.
        crate::exception::throw_program_value(message.get_nanbox_f64());
    }
    // Unlike the other assertions, `fail` turns any other type into text.
    let given = crate::value::JSValue::from_bits(message.get_nanbox_u64());
    let text = if given.is_undefined() {
        "Failed".to_string()
    } else if given.is_null() {
        "undefined fail undefined".to_string()
    } else {
        value_to_string(message.get_nanbox_f64())
    };
    let generated = is_falsy(message.get_nanbox_f64());
    throw_assertion(text, undefined_f64(), undefined_f64(), "fail", generated)
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_strict_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        assert_same_value,
        true,
        [actual, expected, message],
        "Expected values to be strictly equal:",
        "strictEqual",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_strict_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        assert_same_value,
        false,
        [actual, expected, message],
        "Expected actual to be strictly unequal to expected",
        "notStrictEqual",
    )
}
);

/// The loose equality of `assert.equal` / `assert.notEqual` is the `==`
/// operator, with its ToPrimitive and BigInt rules.
fn assert_loose_eq(actual: f64, expected: f64) -> bool {
    crate::builtins::js_loose_eq(
        crate::value::JSValue::from_bits(actual.to_bits()),
        crate::value::JSValue::from_bits(expected.to_bits()),
    )
    .as_bool()
}

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        assert_loose_eq,
        true,
        [actual, expected, message],
        "Expected values to be loosely equal",
        "==",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        assert_loose_eq,
        false,
        [actual, expected, message],
        "Expected values to be loosely unequal",
        "!=",
    )
}
);

/// Throw the AssertionError of `operator` unless `equal(actual, expected)` is
/// `wanted`. The comparison can run a getter that moves its operands.
fn assert_comparison(
    equal: impl FnOnce(f64, f64) -> bool,
    wanted: bool,
    [actual, expected, message]: [f64; 3],
    fallback: &str,
    operator: &str,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let actual = scope.root_nanbox_f64(actual);
    let expected = scope.root_nanbox_f64(expected);
    let message = scope.root_nanbox_f64(message);
    if equal(actual.get_nanbox_f64(), expected.get_nanbox_f64()) == wanted {
        return undefined_f64();
    }
    fail_assertion(
        [
            actual.get_nanbox_f64(),
            expected.get_nanbox_f64(),
            message.get_nanbox_f64(),
        ],
        fallback,
        operator,
        None,
    )
}

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_deep_strict_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        |actual, expected| deep_equal(actual, expected, Mode::Strict),
        true,
        [actual, expected, message],
        "Expected values to be deeply strictly equal",
        "deepStrictEqual",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_deep_strict_equal_skip_prototype(
    actual: f64,
    expected: f64,
    message: f64,
) -> f64 {
    assert_comparison(
        |actual, expected| deep_equal(actual, expected, Mode::SkipPrototype),
        true,
        [actual, expected, message],
        "Expected values to be deeply strictly equal",
        "deepStrictEqual",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_partial_deep_strict_equal(
    actual: f64,
    expected: f64,
    message: f64,
) -> f64 {
    assert_comparison(
        |actual, expected| deep_equal(actual, expected, Mode::Partial),
        true,
        [actual, expected, message],
        "Expected values to be partially deeply strictly equal",
        "partialDeepStrictEqual",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_deep_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        |actual, expected| deep_equal(actual, expected, Mode::Loose),
        true,
        [actual, expected, message],
        "Expected values to be deeply equal",
        "deepEqual",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_deep_strict_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        |actual, expected| deep_equal(actual, expected, Mode::Strict),
        false,
        [actual, expected, message],
        "Expected actual not to be deeply strictly equal to expected",
        "notDeepStrictEqual",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_deep_strict_equal_skip_prototype(
    actual: f64,
    expected: f64,
    message: f64,
) -> f64 {
    assert_comparison(
        |actual, expected| deep_equal(actual, expected, Mode::SkipPrototype),
        false,
        [actual, expected, message],
        "Expected actual not to be deeply strictly equal to expected",
        "notDeepStrictEqual",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_not_deep_equal(actual: f64, expected: f64, message: f64) -> f64 {
    assert_comparison(
        |actual, expected| deep_equal(actual, expected, Mode::Loose),
        false,
        [actual, expected, message],
        "Expected actual not to be deeply equal to expected",
        "notDeepEqual",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_match(actual: f64, expected: f64, message: f64) -> f64 {
    assert_regexp(
        true,
        [actual, expected, message],
        "The input did not match the regular expression",
        "match",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
#[unsafe(no_mangle)]
pub extern "C" fn js_assert_does_not_match(actual: f64, expected: f64, message: f64) -> f64 {
    assert_regexp(
        false,
        [actual, expected, message],
        "The input was expected to not match the regular expression",
        "doesNotMatch",
    )
}
);

crate::fn_info!(#[realm(throws = passes(2))] declare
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
        "exception",
    );
    undefined_f64()
}
);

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
        "exception",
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
        // A getter in `options`, or the text of an operand, can run code that
        // moves every value here.
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = receiver.map(|receiver| scope.root_raw_mut_ptr(receiver));
        let options = scope.root_nanbox_f64(options);
        let read = |key: &str| scope.root_nanbox_f64(read_property(options.get_nanbox_f64(), key));
        let actual = read("actual");
        let expected = read("expected");
        let operator_v = read("operator");
        let message_v = read("message");
        let text = |value: &crate::gc::RuntimeHandle<'_>| value_to_string(value.get_nanbox_f64());
        let operator_str = if is_null_or_undefined(operator_v.get_nanbox_f64()) {
            String::new()
        } else {
            text(&operator_v)
        };
        let (message, generated) = if is_null_or_undefined(message_v.get_nanbox_f64()) {
            // Node's generated default for a directly-constructed
            // AssertionError is the comparison summary
            // `<actual> <operator> <expected>`, with each absent operand and
            // the operator itself rendered via String() (`undefined` when
            // missing). E.g. `{}` -> "undefined undefined undefined",
            // `{actual:1,expected:2,operator:"==="}` -> "1 === 2".
            let summary = format!(
                "{} {} {}",
                text(&actual),
                text(&operator_v),
                text(&expected)
            );
            (summary, true)
        } else {
            (text(&message_v), is_falsy(message_v.get_nanbox_f64()))
        };
        assertion_error_on(
            receiver,
            message,
            actual.get_nanbox_f64(),
            expected.get_nanbox_f64(),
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

/// `super(options)` in a class extending `Assert`: node's constructor on the
/// derived receiver, whose methods come from `Assert.prototype`.
pub(crate) fn js_assert_assert_init_receiver(receiver: f64, options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let options = scope.root_nanbox_f64(options);
    let strict = assert_option_bool(options.get_nanbox_f64(), "strict").unwrap_or(true);
    let skip_prototype =
        assert_option_bool(options.get_nanbox_f64(), "skipPrototype").unwrap_or(false);
    let object = || {
        crate::value::JSValue::from_bits(receiver.get_nanbox_u64()).as_pointer::<ObjectHeader>()
            as *mut ObjectHeader
    };
    let define = |name: &str, value: f64, enumerable: bool| {
        let value = scope.root_nanbox_f64(value);
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        super::define_builtin_data_property(
            object(),
            key,
            value.get_nanbox_f64(),
            name.to_string(),
            super::PropertyAttrs::new(true, enumerable, true),
        );
    };
    let error = super::native_module::assert_assertion_error_export(0);
    define("AssertionError", error, true);
    if skip_prototype {
        // The option is a fact of the module name these methods are bound to.
        let module = "assert.instance.skip";
        let methods = scope.root_nanbox_f64(js_create_native_module_namespace(
            module.as_ptr(),
            module.len(),
        ));
        for name in ["deepStrictEqual", "notDeepStrictEqual"] {
            define(name, read_property(methods.get_nanbox_f64(), name), false);
        }
    }
    if strict {
        for (name, strict_name) in [
            ("equal", "strictEqual"),
            ("deepEqual", "deepStrictEqual"),
            ("notEqual", "notStrictEqual"),
            ("notDeepEqual", "notDeepStrictEqual"),
        ] {
            define(
                name,
                read_property(receiver.get_nanbox_f64(), strict_name),
                true,
            );
        }
    }
    receiver.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_assert_if_error(value: f64) -> f64 {
    if is_null_or_undefined(value) {
        return undefined_f64();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let text = if_error_message(&value);
    throw_assertion(text, value.get_nanbox_f64(), null_f64(), "ifError", false)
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
        assert!(!expected_error_matches(
            thrown,
            regexp_value(b"^nope"),
            true
        ));
        assert!(expected_error_matches(
            thrown,
            regexp_value(b"^Error: nope$"),
            true
        ));
    }

    /// A RegExp is a terminal matcher category: a non-match returns `false` so
    /// the caller reports an `AssertionError`, instead of falling through to
    /// `js_instanceof_dynamic(thrown, regexp)`, which throws a `TypeError`.
    #[test]
    fn non_matching_regexp_is_terminal() {
        assert!(!expected_error_matches(
            error_value(b"nope"),
            regexp_value(b"will-not-match"),
            true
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
        assert!(expected_error_matches(error_value(b"x"), validator, true));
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
        assert!(expected_error_matches(thrown, validator, true));
        let other = crate::object::js_object_alloc(0, 1);
        crate::object::js_object_set_field_by_name(other, jsstr(b"status"), 400.0);
        let other = crate::value::js_nanbox_pointer(other as i64);
        assert!(!expected_error_matches(thrown, other, true));
    }

    /// `assert.throws(fn, "label")`: the string is the message, not a matcher.
    #[test]
    fn string_second_argument_is_the_message() {
        let label = string_f64("label");
        let (expected, message) = split_string_matcher(label, undefined_f64());
        assert!(is_null_or_undefined(expected));
        assert_eq!(message.to_bits(), label.to_bits());
        assert!(expected_error_matches(error_value(b"x"), expected, true));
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
        assert!(expected_error_matches(thrown, validator, true));
    }
}
