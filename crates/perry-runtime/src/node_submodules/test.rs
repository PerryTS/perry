//! Minimal `node:test` and `node:test/reporters` runtime surface.
//!
//! The implementation focuses on Perry's parity fixtures: import shapes,
//! snapshot comparison helpers, mock timer control, and deterministic reporter
//! formatting for synthetic events.

use std::cell::{Cell, RefCell};
use std::fs;

use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_call0, js_closure_call1,
    js_closure_get_capture_f64, js_closure_get_capture_ptr, js_closure_set_capture_f64,
};
use crate::object::{js_object_alloc, js_object_set_field_by_name};
use crate::string::js_string_from_bytes;
use crate::value::{JSValue, POINTER_MASK, TAG_UNDEFINED};

#[path = "test_mock_options.rs"]
mod mock_options;
#[path = "test_property.rs"]
mod property_mock;
#[path = "test_reporters.rs"]
pub(super) mod reporters;
#[path = "test_runner.rs"]
pub(crate) mod runner;
#[path = "test_snapshot.rs"]
mod snapshot;

use mock_options::{mock_option_times, parse_mock_fn_options};
use snapshot::{
    assert_file_snapshot, assert_snapshot, snapshot_object_value, snapshot_set_default_serializers,
    snapshot_set_resolve_snapshot_path,
};

const REPORTER_SPEC: i32 = 0;
const REPORTER_TAP: i32 = 1;
const REPORTER_DOT: i32 = 2;
const REPORTER_JUNIT: i32 = 3;
const REPORTER_LCOV: i32 = 4;
const TEST_OVERRIDE_NONE: i8 = 0;
const TEST_OVERRIDE_SKIP: i8 = 1;
const TEST_OVERRIDE_TODO: i8 = 2;

thread_local! {
    static MOCK_OBJECT: RefCell<Option<*mut crate::object::ObjectHeader>> = const { RefCell::new(None) };
    static SNAPSHOT_OBJECT: RefCell<Option<*mut crate::object::ObjectHeader>> = const { RefCell::new(None) };
    static SNAPSHOT_RESOLVER: Cell<f64> = const { Cell::new(f64::from_bits(TAG_UNDEFINED)) };
    static CURRENT_TEST_NAME: RefCell<Option<String>> = const { RefCell::new(None) };
    static CURRENT_DIAGNOSTICS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static CURRENT_SNAPSHOT_INDEX: Cell<u32> = const { Cell::new(0) };
    static CURRENT_ASSERT_COUNT: Cell<u32> = const { Cell::new(0) };
    static CURRENT_PLAN: Cell<Option<u32>> = const { Cell::new(None) };
    static CURRENT_TEST_OVERRIDE: Cell<i8> = const { Cell::new(TEST_OVERRIDE_NONE) };
    static NEXT_MOCK_ID: Cell<i64> = const { Cell::new(1) };
    static MOCK_STATES: RefCell<Vec<MockState>> = const { RefCell::new(Vec::new()) };
}

fn undefined_value() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn is_undefined_value(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_undefined()
}

fn boxed_ptr<T>(ptr: *const T) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *const u8).bits())
}

fn string_value(value: &str) -> f64 {
    let ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn set_field(obj: *mut crate::object::ObjectHeader, name: &str, value: f64) {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    js_object_set_field_by_name(obj, key, value);
}

fn make_closure(
    info: *const crate::closure::JsFunctionInfo,
    arity: u32,
    captures: u32,
) -> *mut crate::closure::ClosureHeader {
    let closure = js_closure_alloc(info, captures);
    // Optimized Windows links may fold identical COMDAT function bodies, so a
    // code address is not a stable identity for reflective metadata. Pin the
    // requested arity to this closure instance as well.
    crate::object::set_builtin_closure_length(closure as usize, arity);
    closure
}

fn closure_value(info: *const crate::closure::JsFunctionInfo, arity: u32) -> f64 {
    boxed_ptr(make_closure(info, arity, 0))
}

fn closure_value_with_id(info: *const crate::closure::JsFunctionInfo, arity: u32, id: i64) -> f64 {
    let closure = make_closure(info, arity, 1);
    crate::closure::closure_set_capture_word(closure, 0, id);
    boxed_ptr(closure)
}

fn rest_closure_value_with_id(
    info: *const crate::closure::JsFunctionInfo,
    fixed_arity: u32,
    id: i64,
) -> f64 {
    let closure = js_closure_alloc(info, 1);
    crate::object::set_builtin_closure_length(closure as usize, fixed_arity);
    crate::closure::closure_set_capture_word(closure, 0, id);
    boxed_ptr(closure)
}

fn closure_id(closure: *const ClosureHeader) -> i64 {
    js_closure_get_capture_ptr(closure, 0)
}

fn raw_ptr_from_value(value: f64) -> usize {
    let bits = crate::value::flat_string_bits(value.to_bits());
    let jsval = JSValue::from_bits(bits);
    if jsval.is_pointer() || jsval.is_string() || jsval.is_bigint() {
        return (bits & POINTER_MASK) as usize;
    }
    0
}

unsafe fn gc_type_for_ptr(raw: usize) -> Option<u8> {
    if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let header = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    let gc_type = (*header).obj_type;
    (gc_type <= crate::gc::GC_TYPE_MAX).then_some(gc_type)
}

fn is_array_value(value: f64) -> bool {
    let raw = raw_ptr_from_value(value);
    raw >= 0x10000
        && !crate::buffer::is_registered_buffer(raw)
        && unsafe { gc_type_for_ptr(raw) == Some(crate::gc::GC_TYPE_ARRAY) }
}

fn is_callable_value(value: f64) -> bool {
    let raw = raw_ptr_from_value(value);
    raw >= 0x10000
        && !crate::buffer::is_registered_buffer(raw)
        && unsafe { gc_type_for_ptr(raw) == Some(crate::gc::GC_TYPE_CLOSURE) }
        && crate::closure::is_closure_ptr(raw)
}

fn array_values(value: f64) -> Option<Vec<f64>> {
    if !is_array_value(value) {
        return None;
    }
    let arr = raw_ptr_from_value(value) as *const crate::array::ArrayHeader;
    let len = crate::array::js_array_length(arr);
    let mut values = Vec::with_capacity(len as usize);
    for i in 0..len {
        values.push(crate::array::js_array_get_f64(arr, i));
    }
    Some(values)
}

fn value_to_string(value: f64) -> Option<String> {
    crate::builtins::jsvalue_string_content(value)
}

fn object_property(value: f64, name: &[u8]) -> Option<f64> {
    super::stream_promises::get_object_property(value, name)
}

fn object_string(value: f64, name: &[u8]) -> Option<String> {
    object_property(value, name).and_then(value_to_string)
}

fn catch_js<F: FnOnce() -> f64>(f: F) -> Result<f64, f64> {
    crate::exception::catch_js_throw(f)
}

fn throw_error_with_code(message: &str, code: &'static str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, code);
    let err = crate::error::CoreError::error(msg);
    crate::exception::throw_core(err)
}

fn throw_invalid_arg_type(arg: &str, expected: &str, value: f64) -> ! {
    let message = format!(
        "The \"{}\" argument must be of type {}. Received {}",
        arg,
        expected,
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

fn assert_callable_arg(arg: &str, value: f64) {
    if !is_callable_value(value) {
        throw_invalid_arg_type(arg, "function", value);
    }
}

fn assert_mock_target_method(value: f64) {
    if !is_callable_value(value) {
        crate::validators::throw_invalid_arg_value(
            "methodName",
            "must be a method",
            &crate::fs::validate::describe_received(value),
        );
    }
}

extern "C" fn mock_timers_enable(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let (apis, now) = parse_mock_timer_options(options);
    crate::timer::js_mock_timers_enable(apis, now);
    undefined_value()
}

extern "C" fn mock_timers_tick(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    ms: f64,
) -> f64 {
    let delay = if is_undefined_value(ms) {
        1.0
    } else {
        validate_mock_timer_number("time", ms, false)
    };
    crate::timer::js_mock_timers_tick(delay);
    undefined_value()
}

extern "C" fn mock_timers_run_all(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::timer::js_mock_timers_run_all();
    undefined_value()
}

extern "C" fn mock_timers_set_time(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    ms: f64,
) -> f64 {
    let time = validate_mock_timer_number("time", ms, false);
    crate::timer::js_mock_timers_set_time(time);
    undefined_value()
}

extern "C" fn mock_timers_reset(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::timer::js_mock_timers_reset();
    undefined_value()
}

fn validate_mock_timer_number(arg: &str, value: f64, reject_nan: bool) -> f64 {
    let js = JSValue::from_bits(value.to_bits());
    if !crate::fs::validate::is_numeric(js) {
        throw_invalid_arg_type(arg, "number", value);
    }
    let n = crate::builtins::js_number_coerce(value);
    if n < 0.0 || (reject_nan && n.is_nan()) {
        let message = format!(
            "The \"{}\" argument must be a non-negative number. Received {}",
            arg,
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
    }
    n
}

fn parse_mock_timer_options(options: f64) -> (u32, f64) {
    let mut apis_value = options;
    let mut now = 0.0;
    let js = JSValue::from_bits(options.to_bits());
    if js.is_undefined() || js.is_null() || !js.is_pointer() {
        return (crate::timer::MOCK_TIMERS_ALL_APIS, now);
    }
    if !is_array_value(options) {
        apis_value = object_property(options, b"apis").unwrap_or(undefined_value());
        if let Some(now_value) = object_property(options, b"now") {
            now = validate_mock_timer_number("options.now", now_value, true);
        }
    }
    if JSValue::from_bits(apis_value.to_bits()).is_undefined() {
        return (crate::timer::MOCK_TIMERS_ALL_APIS, now);
    }
    if !is_array_value(apis_value) {
        throw_invalid_arg_type("options.apis", "Array", apis_value);
    }
    let mut mask = 0u32;
    for api in array_values(apis_value).unwrap_or_default() {
        let Some(name) = value_to_string(api) else {
            throw_invalid_arg_type("options.apis", "string", api);
        };
        match name.as_str() {
            "Date" => mask |= crate::timer::MOCK_TIMERS_API_DATE,
            "setTimeout" => mask |= crate::timer::MOCK_TIMERS_API_SET_TIMEOUT,
            "setInterval" => mask |= crate::timer::MOCK_TIMERS_API_SET_INTERVAL,
            "setImmediate" => mask |= crate::timer::MOCK_TIMERS_API_SET_IMMEDIATE,
            "AbortSignal.timeout" => mask |= crate::timer::MOCK_TIMERS_API_ABORT_SIGNAL_TIMEOUT,
            _ => {
                let message = format!(
                    "The property 'options.apis' option {name} is not supported. Received '{name}'"
                );
                crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
            }
        }
    }
    (mask, now)
}

#[derive(Clone)]
enum MockRestoreTarget {
    None,
    // Node 26.5 accepts Symbol method names, but its restore path only
    // recognizes string names and falls through to the bare-function case.
    ObjectSymbolMethod,
    ObjectProperty {
        target: f64,
        property: String,
        original: f64,
    },
    ObjectAccessor {
        target: f64,
        property: String,
        original_accessor: Option<crate::object::AccessorDescriptor>,
        original_attrs: Option<crate::object::PropertyAttrs>,
        original_value: f64,
    },
}

struct MockState {
    id: i64,
    tracked: bool,
    original: f64,
    implementation: f64,
    implementation_limit: Option<u64>,
    once: Vec<(usize, f64)>,
    calls: f64,
    context: f64,
    function: f64,
    restore: MockRestoreTarget,
}

fn next_mock_id() -> i64 {
    NEXT_MOCK_ID.with(|slot| {
        let id = slot.get();
        slot.set(id + 1);
        id
    })
}

fn update_mock_context_calls(context: f64, calls: f64) {
    let ptr = raw_ptr_from_value(context);
    if ptr >= 0x10000 {
        set_field(ptr as *mut crate::object::ObjectHeader, "calls", calls);
    }
}

fn set_property_value(target: f64, property: &str, value: f64) {
    let raw = raw_ptr_from_value(target);
    if raw < 0x10000 {
        throw_invalid_arg_type("object", "object", target);
    }
    if crate::closure::is_closure_ptr(raw) {
        crate::closure::closure_set_dynamic_prop(raw, property, value);
    } else {
        set_field(raw as *mut crate::object::ObjectHeader, property, value);
    }
}

fn set_method_property_value(target: f64, property: &str, value: f64) {
    let raw = raw_ptr_from_value(target);
    if let Some(class_id) = crate::object::class_id_for_decl_prototype_object(raw) {
        unsafe {
            crate::object::js_register_prototype_method(
                class_id,
                property.as_ptr(),
                property.len(),
                value,
            );
        }
    } else {
        set_property_value(target, property, value);
    }
}

fn get_property_value(target: f64, property: &str) -> f64 {
    let raw = raw_ptr_from_value(target);
    if raw >= 0x10000 && crate::closure::is_closure_ptr(raw) {
        return crate::closure::closure_get_dynamic_prop(raw, property);
    }
    object_property(target, property.as_bytes()).unwrap_or(undefined_value())
}

fn property_name(value: f64) -> String {
    value_to_string(value).unwrap_or_else(|| {
        throw_invalid_arg_type("propertyName", "string", value);
    })
}

fn object_target_addr(target: f64) -> usize {
    let js = JSValue::from_bits(target.to_bits());
    if !js.is_pointer() || unsafe { crate::symbol::js_is_symbol(target) } != 0 {
        throw_invalid_arg_type("object", "object", target);
    }
    let raw = raw_ptr_from_value(target);
    if raw < 0x10000 {
        throw_invalid_arg_type("object", "object", target);
    }
    raw
}

fn accessor_function_value(bits: u64) -> f64 {
    if bits == 0 {
        undefined_value()
    } else {
        f64::from_bits(bits)
    }
}

#[derive(Clone, Copy)]
struct MockMethodOptions {
    getter: bool,
    setter: bool,
    times: Option<u64>,
}

fn is_non_null_object(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_pointer() && !is_callable_value(value)
}

fn mock_option_bool(options: f64, name: &str, default: bool) -> bool {
    let Some(value) = object_property(options, name.as_bytes()) else {
        return default;
    };
    match value.to_bits() {
        crate::value::TAG_TRUE => true,
        crate::value::TAG_FALSE => false,
        crate::value::TAG_UNDEFINED => default,
        _ => throw_invalid_arg_type(&format!("options.{name}"), "boolean", value),
    }
}

fn parse_mock_method_options(
    options: f64,
    default_getter: bool,
    default_setter: bool,
) -> MockMethodOptions {
    if is_undefined_value(options) {
        return MockMethodOptions {
            getter: default_getter,
            setter: default_setter,
            times: None,
        };
    }
    crate::validators::validate_object(options, "options");
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let getter = mock_option_bool(options.get_nanbox_f64(), "getter", default_getter);
    let setter = mock_option_bool(options.get_nanbox_f64(), "setter", default_setter);
    let times = mock_option_times(options.get_nanbox_f64());
    MockMethodOptions {
        getter,
        setter,
        times,
    }
}

fn normalize_mock_method_args(implementation: f64, options: f64) -> (f64, f64) {
    if is_non_null_object(implementation) {
        (undefined_value(), implementation)
    } else {
        (implementation, options)
    }
}

fn throw_invalid_mock_option_value(arg: &str, value: f64, reason: &str) -> ! {
    crate::validators::throw_invalid_arg_value(
        arg,
        reason,
        &crate::fs::validate::describe_received(value),
    );
}

fn validate_mock_accessor_options(options: MockMethodOptions, kind: &str) {
    if kind == "getter" && !options.getter {
        throw_invalid_mock_option_value(
            "options.getter",
            f64::from_bits(crate::value::TAG_FALSE),
            "cannot be false",
        );
    }
    if kind == "setter" && !options.setter {
        throw_invalid_mock_option_value(
            "options.setter",
            f64::from_bits(crate::value::TAG_FALSE),
            "cannot be false",
        );
    }
    if options.getter && options.setter {
        throw_invalid_mock_option_value(
            "options.setter",
            f64::from_bits(crate::value::TAG_TRUE),
            "cannot be used with 'options.getter'",
        );
    }
}

fn install_accessor_mock(target: f64, property: &str, accessor: crate::object::AccessorDescriptor) {
    let raw = object_target_addr(target);
    let key = js_string_from_bytes(property.as_ptr(), property.len() as u32);
    unsafe {
        crate::object::ensure_key_in_keys_array(raw as *mut crate::object::ObjectHeader, key);
    }
    crate::object::set_accessor_descriptor(raw, property.to_string(), accessor);
    crate::object::set_property_attrs(
        raw,
        property.to_string(),
        crate::object::PropertyAttrs::new(true, true, true),
    );
}

fn restore_accessor_mock(
    target: f64,
    property: &str,
    original_accessor: Option<crate::object::AccessorDescriptor>,
    original_attrs: Option<crate::object::PropertyAttrs>,
    original_value: f64,
) {
    let raw = object_target_addr(target);
    if let Some(accessor) = original_accessor {
        crate::object::set_accessor_descriptor(raw, property.to_string(), accessor);
    } else {
        crate::object::clear_accessor_descriptor(raw, property);
        set_property_value(target, property, original_value);
    }

    if let Some(attrs) = original_attrs {
        crate::object::set_property_attrs(raw, property.to_string(), attrs);
    } else {
        crate::object::clear_property_attrs(raw, property);
    }
}

fn mock_context_object(id: i64, calls: f64, include_call_tracking: bool) -> f64 {
    let obj = js_object_alloc(0, 6);
    if include_call_tracking {
        set_field(obj, "calls", calls);
        set_field(
            obj,
            "callCount",
            closure_value_with_id(
                crate::fn_info!(mock_context_call_count, 0; with_declared(0)),
                0,
                id,
            ),
        );
        set_field(
            obj,
            "resetCalls",
            closure_value_with_id(
                crate::fn_info!(mock_context_reset_calls, 0; with_declared(0)),
                0,
                id,
            ),
        );
        set_field(
            obj,
            "mockImplementation",
            closure_value_with_id(
                crate::fn_info!(mock_context_mock_implementation, 1; with_declared(1)),
                1,
                id,
            ),
        );
        set_field(
            obj,
            "mockImplementationOnce",
            closure_value_with_id(
                crate::fn_info!(mock_context_mock_implementation_once, 2; with_declared(2)),
                2,
                id,
            ),
        );
    }
    set_field(
        obj,
        "restore",
        closure_value_with_id(
            crate::fn_info!(mock_context_restore, 0; with_declared(0)),
            0,
            id,
        ),
    );
    boxed_ptr(obj)
}

fn mock_function_metadata(original: f64) -> (String, u32) {
    if !is_callable_value(original) {
        return ("mockFn".to_string(), 0);
    }
    let closure = raw_ptr_from_value(original) as *const ClosureHeader;
    let dynamic_name = crate::closure::closure_get_own_dynamic_prop(closure as usize, "name")
        .and_then(value_to_string);
    let name = dynamic_name
        .or_else(|| unsafe { crate::builtins::registered_name_for_closure(closure) })
        .unwrap_or_default();
    let length = crate::closure::closure_length(closure).unwrap_or(0);
    (name, length)
}

fn create_mock_function(
    original: f64,
    implementation: f64,
    implementation_limit: Option<u64>,
    restore: MockRestoreTarget,
) -> f64 {
    if !JSValue::from_bits(original.to_bits()).is_undefined() {
        assert_callable_arg("original", original);
    }
    if !JSValue::from_bits(implementation.to_bits()).is_undefined() {
        assert_callable_arg("implementation", implementation);
    }

    let (name, length) = mock_function_metadata(original);
    let scope = crate::gc::RuntimeHandleScope::new();
    let original = scope.root_nanbox_f64(original);
    let implementation = scope.root_nanbox_f64(implementation);
    let id = next_mock_id();
    let calls = scope.root_nanbox_f64(boxed_ptr(crate::array::js_array_alloc(0)));
    let context = scope.root_nanbox_f64(mock_context_object(id, calls.get_nanbox_f64(), true));
    let function = scope.root_nanbox_f64(rest_closure_value_with_id(
        crate::fn_info!(mock_function_invoke, 1; with_rest(0)),
        0,
        id,
    ));
    let closure_ptr = raw_ptr_from_value(function.get_nanbox_f64());
    if closure_ptr != 0 {
        crate::object::set_bound_native_closure_name(closure_ptr as *mut ClosureHeader, &name);
        let closure_ptr = raw_ptr_from_value(function.get_nanbox_f64());
        crate::object::set_builtin_closure_length(closure_ptr, length);
        crate::object::set_builtin_property_attrs(
            closure_ptr,
            "length".to_string(),
            crate::object::PropertyAttrs::new(false, false, true),
        );
        crate::closure::closure_set_dynamic_prop(closure_ptr, "mock", context.get_nanbox_f64());
    }

    MOCK_STATES.with(|states| {
        states.borrow_mut().push(MockState {
            id,
            tracked: true,
            original: original.get_nanbox_f64(),
            implementation: implementation.get_nanbox_f64(),
            implementation_limit,
            once: Vec::new(),
            calls: calls.get_nanbox_f64(),
            context: context.get_nanbox_f64(),
            function: function.get_nanbox_f64(),
            restore,
        });
    });
    function.get_nanbox_f64()
}

/// Makes `calls` the call list of a mock. The caller made it, and the context gets it after the
/// borrow: an allocation can collect, and the root scan borrows the same table.
fn set_mock_calls(id: i64, calls: f64) {
    let context = MOCK_STATES.with(|states| {
        let mut states = states.borrow_mut();
        let state = states.iter_mut().find(|state| state.id == id)?;
        state.calls = calls;
        Some(state.context)
    });
    if let Some(context) = context {
        update_mock_context_calls(context, calls);
    }
}

fn mock_state_call_count(state: &MockState) -> usize {
    if !is_array_value(state.calls) {
        return 0;
    }
    crate::array::js_array_length(
        raw_ptr_from_value(state.calls) as *const crate::array::ArrayHeader
    ) as usize
}

fn schedule_mock_implementation_once(state: &mut MockState, call: usize, implementation: f64) {
    if let Some((_, existing)) = state.once.iter_mut().find(|(index, _)| *index == call) {
        *existing = implementation;
    } else {
        state.once.push((call, implementation));
    }
}

fn take_mock_implementation(state: &mut MockState) -> f64 {
    let call = mock_state_call_count(state);
    if let Some(position) = state.once.iter().position(|(index, _)| *index == call) {
        state.once.remove(position).1
    } else if state
        .implementation_limit
        .is_some_and(|limit| call as u64 >= limit)
    {
        state.original
    } else {
        state.implementation
    }
}

fn prepare_mock_state_restore(state: &mut MockState) -> MockRestoreTarget {
    // Node 26.5's restore path only recognizes string method names. A
    // Symbol-keyed method falls through to the bare-function case, so the
    // restored mock is left with no implementation and a later invocation
    // throws instead of reaching the original method.
    state.implementation = if matches!(state.restore, MockRestoreTarget::ObjectSymbolMethod) {
        undefined_value()
    } else {
        state.original
    };
    state.restore.clone()
}

fn restore_mock_state(id: i64) {
    let restore = MOCK_STATES.with(|states| {
        let mut states = states.borrow_mut();
        let state = states.iter_mut().find(|state| state.id == id)?;
        Some(prepare_mock_state_restore(state))
    });
    match restore {
        Some(MockRestoreTarget::ObjectProperty {
            target,
            property,
            original,
        }) => set_method_property_value(target, &property, original),
        Some(MockRestoreTarget::ObjectAccessor {
            target,
            property,
            original_accessor,
            original_attrs,
            original_value,
        }) => restore_accessor_mock(
            target,
            &property,
            original_accessor,
            original_attrs,
            original_value,
        ),
        _ => {}
    }
}

fn record_mock_call(id: i64, args_value: f64, this_value: f64, result: f64, error: f64) {
    let calls_value = MOCK_STATES.with(|states| {
        states
            .borrow()
            .iter()
            .find(|state| state.id == id)
            .map(|state| state.calls)
            .unwrap_or_else(undefined_value)
    });
    if !is_array_value(calls_value) {
        return;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let args_handle = scope.root_nanbox_f64(args_value);
    let this_handle = scope.root_nanbox_f64(this_value);
    let result_handle = scope.root_nanbox_f64(result);
    let error_handle = scope.root_nanbox_f64(error);
    let calls_handle = scope.root_nanbox_f64(calls_value);
    let stack_message = string_value("Error");
    let stack = crate::error::js_error_new_with_message(
        raw_ptr_from_value(stack_message) as *mut crate::StringHeader
    );
    let stack_handle = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(stack as i64));

    let call = js_object_alloc(0, 6);
    set_field(call, "arguments", args_handle.get_nanbox_f64());
    set_field(call, "this", this_handle.get_nanbox_f64());
    set_field(call, "target", undefined_value());
    set_field(call, "result", result_handle.get_nanbox_f64());
    set_field(call, "error", error_handle.get_nanbox_f64());
    set_field(call, "stack", stack_handle.get_nanbox_f64());
    let call_handle = scope.root_nanbox_f64(boxed_ptr(call));

    let calls_ptr =
        raw_ptr_from_value(calls_handle.get_nanbox_f64()) as *mut crate::array::ArrayHeader;
    let new_calls = crate::array::js_array_push_f64(calls_ptr, call_handle.get_nanbox_f64());
    let new_calls_value = boxed_ptr(new_calls);
    set_mock_calls(id, new_calls_value);
}

#[cfg(test)]
#[path = "test_metadata_unit_tests.rs"]
mod metadata_tests;

extern "C" fn mock_function_invoke(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    let id = closure_id(closure);
    let args = array_values(rest).unwrap_or_default();
    let (implementation, is_symbol_method) = MOCK_STATES.with(|states| {
        let mut states = states.borrow_mut();
        let Some(state) = states.iter_mut().find(|state| state.id == id) else {
            return (undefined_value(), false);
        };
        (
            take_mock_implementation(state),
            matches!(state.restore, MockRestoreTarget::ObjectSymbolMethod),
        )
    });

    let this_value = this.as_f64();
    if JSValue::from_bits(implementation.to_bits()).is_undefined() {
        if is_symbol_method {
            let scope = crate::gc::RuntimeHandleScope::new();
            let rest_handle = scope.root_nanbox_f64(rest);
            let this_handle = scope.root_nanbox_f64(this_value);
            let message_handle = scope.root_nanbox_f64(string_value("undefined is not a function"));
            let error = crate::error::CoreError::type_error(raw_ptr_from_value(
                message_handle.get_nanbox_f64(),
            )
                as *mut crate::StringHeader);
            let error_handle = error.root(&scope);
            record_mock_call(
                id,
                rest_handle.get_nanbox_f64(),
                this_handle.get_nanbox_f64(),
                undefined_value(),
                error_handle.value(),
            );
            crate::exception::throw_core(error_handle.error());
        }
        record_mock_call(id, rest, this_value, undefined_value(), undefined_value());
        return undefined_value();
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let implementation_handle = scope.root_nanbox_f64(implementation);
    let rest_handle = scope.root_nanbox_f64(rest);
    let arg_handles = scope.root_nanbox_f64_slice(&args);
    let call_args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arg_handles);
    let this_handle = scope.root_nanbox_f64(this_value);
    let call_result = crate::exception::catch_thrown(|| unsafe {
        crate::closure::native_call_value_this(
            implementation_handle.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(this_handle.get_nanbox_f64()),
            call_args.as_ptr(),
            call_args.len(),
        )
    });

    match call_result {
        Ok(result) => {
            let result_handle = scope.root_nanbox_f64(result);
            record_mock_call(
                id,
                rest_handle.get_nanbox_f64(),
                this_value,
                result_handle.get_nanbox_f64(),
                undefined_value(),
            );
            result_handle.get_nanbox_f64()
        }
        Err(err) => {
            let err_handle = err.root(&scope);
            record_mock_call(
                id,
                rest_handle.get_nanbox_f64(),
                this_value,
                undefined_value(),
                err_handle.value(),
            );
            crate::exception::rethrow_caught(err_handle.caught())
        }
    }
}

extern "C" fn mock_context_call_count(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = closure_id(closure);
    MOCK_STATES.with(|states| {
        states
            .borrow()
            .iter()
            .find(|state| state.id == id)
            .and_then(|state| {
                is_array_value(state.calls).then(|| {
                    crate::array::js_array_length(
                        raw_ptr_from_value(state.calls) as *const crate::array::ArrayHeader
                    ) as f64
                })
            })
            .unwrap_or(0.0)
    })
}

extern "C" fn mock_context_reset_calls(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = closure_id(closure);
    set_mock_calls(id, boxed_ptr(crate::array::js_array_alloc(0)));
    undefined_value()
}

extern "C" fn mock_context_mock_implementation(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    implementation: f64,
) -> f64 {
    assert_callable_arg("implementation", implementation);
    let id = closure_id(closure);
    MOCK_STATES.with(|states| {
        if let Some(state) = states.borrow_mut().iter_mut().find(|state| state.id == id) {
            state.implementation = implementation;
        }
    });
    undefined_value()
}

extern "C" fn mock_context_mock_implementation_once(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    implementation: f64,
    on_call: f64,
) -> f64 {
    assert_callable_arg("implementation", implementation);
    let id = closure_id(closure);
    let next_call = MOCK_STATES.with(|states| {
        states
            .borrow()
            .iter()
            .find(|state| state.id == id)
            .map(mock_state_call_count)
            .unwrap_or(0)
    });
    let call = if is_undefined_value(on_call) {
        next_call
    } else {
        crate::validators::validate_integer(
            on_call,
            "onCall",
            next_call as f64,
            crate::validators::MAX_SAFE_INTEGER,
        ) as usize
    };
    MOCK_STATES.with(|states| {
        if let Some(state) = states.borrow_mut().iter_mut().find(|state| state.id == id) {
            schedule_mock_implementation_once(state, call, implementation);
        }
    });
    undefined_value()
}

extern "C" fn mock_context_restore(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    restore_mock_state(closure_id(closure));
    undefined_value()
}

extern "C" fn mock_fn_thunk(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    original: f64,
    implementation_or_options: f64,
    options: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let original = scope.root_nanbox_f64(original);
    let implementation_or_options = scope.root_nanbox_f64(implementation_or_options);
    let options = scope.root_nanbox_f64(options);
    let (implementation, options) =
        if is_non_null_object(implementation_or_options.get_nanbox_f64()) {
            (
                original.get_nanbox_f64(),
                implementation_or_options.get_nanbox_f64(),
            )
        } else if is_undefined_value(implementation_or_options.get_nanbox_f64()) {
            (original.get_nanbox_f64(), options.get_nanbox_f64())
        } else {
            assert_callable_arg("implementation", implementation_or_options.get_nanbox_f64());
            (
                implementation_or_options.get_nanbox_f64(),
                options.get_nanbox_f64(),
            )
        };
    let times = parse_mock_fn_options(options);
    create_mock_function(
        original.get_nanbox_f64(),
        implementation,
        times,
        MockRestoreTarget::None,
    )
}

extern "C" fn mock_method_thunk(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    property: f64,
    implementation: f64,
    options: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let property = scope.root_nanbox_f64(property);
    let implementation = scope.root_nanbox_f64(implementation);
    let options = scope.root_nanbox_f64(options);
    object_target_addr(target.get_nanbox_f64());
    let (implementation, options) =
        normalize_mock_method_args(implementation.get_nanbox_f64(), options.get_nanbox_f64());
    let implementation = scope.root_nanbox_f64(implementation);
    let options = parse_mock_method_options(options, false, false);
    validate_mock_accessor_options(options, "method");
    if options.getter {
        return create_getter_mock(
            target.get_nanbox_f64(),
            property.get_nanbox_f64(),
            implementation.get_nanbox_f64(),
            options.times,
        );
    }
    if options.setter {
        return create_setter_mock(
            target.get_nanbox_f64(),
            property.get_nanbox_f64(),
            implementation.get_nanbox_f64(),
            options.times,
        );
    }
    if unsafe { crate::symbol::js_is_symbol(property.get_nanbox_f64()) } != 0 {
        object_target_addr(target.get_nanbox_f64());
        let original = unsafe {
            crate::symbol::js_object_get_symbol_property(
                target.get_nanbox_f64(),
                property.get_nanbox_f64(),
            )
        };
        assert_mock_target_method(original);
        let implementation = if is_undefined_value(implementation.get_nanbox_f64()) {
            original
        } else {
            implementation.get_nanbox_f64()
        };
        assert_callable_arg("implementation", implementation);
        let function = scope.root_nanbox_f64(create_mock_function(
            original,
            implementation,
            options.times,
            MockRestoreTarget::ObjectSymbolMethod,
        ));
        unsafe {
            crate::symbol::js_object_set_symbol_property(
                target.get_nanbox_f64(),
                property.get_nanbox_f64(),
                function.get_nanbox_f64(),
            );
        }
        return function.get_nanbox_f64();
    }

    let property_name = property_name(property.get_nanbox_f64());
    let original = get_property_value(target.get_nanbox_f64(), &property_name);
    assert_mock_target_method(original);
    let implementation = if is_undefined_value(implementation.get_nanbox_f64()) {
        original
    } else {
        implementation.get_nanbox_f64()
    };
    assert_callable_arg("implementation", implementation);
    let function = create_mock_function(
        original,
        implementation,
        options.times,
        MockRestoreTarget::ObjectProperty {
            target: target.get_nanbox_f64(),
            property: property_name.clone(),
            original,
        },
    );
    set_method_property_value(target.get_nanbox_f64(), &property_name, function);
    function
}

fn create_getter_mock(target: f64, property: f64, implementation: f64, times: Option<u64>) -> f64 {
    let property = property_name(property);
    let raw = object_target_addr(target);
    let original_accessor = crate::object::get_accessor_descriptor(raw, &property);
    let original_attrs = crate::object::get_property_attrs(raw, &property);
    let original_value = if original_accessor.is_none() {
        get_property_value(target, &property)
    } else {
        undefined_value()
    };
    let existing = original_accessor.unwrap_or_default();
    let original = accessor_function_value(existing.get);
    assert_mock_target_method(original);
    let implementation = if is_undefined_value(implementation) {
        original
    } else {
        implementation
    };
    assert_callable_arg("implementation", implementation);
    let function = create_mock_function(
        original,
        implementation,
        times,
        MockRestoreTarget::ObjectAccessor {
            target,
            property: property.clone(),
            original_accessor,
            original_attrs,
            original_value,
        },
    );
    install_accessor_mock(
        target,
        &property,
        crate::object::AccessorDescriptor {
            get: function.to_bits(),
            set: existing.set,
        },
    );
    function
}

extern "C" fn mock_getter_thunk(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    property: f64,
    implementation: f64,
    options: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let property = scope.root_nanbox_f64(property);
    let implementation = scope.root_nanbox_f64(implementation);
    let options = scope.root_nanbox_f64(options);
    let (implementation, options) =
        normalize_mock_method_args(implementation.get_nanbox_f64(), options.get_nanbox_f64());
    let implementation = scope.root_nanbox_f64(implementation);
    let options = parse_mock_method_options(options, true, false);
    validate_mock_accessor_options(options, "getter");
    create_getter_mock(
        target.get_nanbox_f64(),
        property.get_nanbox_f64(),
        implementation.get_nanbox_f64(),
        options.times,
    )
}

fn create_setter_mock(target: f64, property: f64, implementation: f64, times: Option<u64>) -> f64 {
    let property = property_name(property);
    let raw = object_target_addr(target);
    let original_accessor = crate::object::get_accessor_descriptor(raw, &property);
    let original_attrs = crate::object::get_property_attrs(raw, &property);
    let original_value = if original_accessor.is_none() {
        get_property_value(target, &property)
    } else {
        undefined_value()
    };
    let existing = original_accessor.unwrap_or_default();
    let original = accessor_function_value(existing.set);
    assert_mock_target_method(original);
    let implementation = if is_undefined_value(implementation) {
        original
    } else {
        implementation
    };
    assert_callable_arg("implementation", implementation);
    let function = create_mock_function(
        original,
        implementation,
        times,
        MockRestoreTarget::ObjectAccessor {
            target,
            property: property.clone(),
            original_accessor,
            original_attrs,
            original_value,
        },
    );
    install_accessor_mock(
        target,
        &property,
        crate::object::AccessorDescriptor {
            get: existing.get,
            set: function.to_bits(),
        },
    );
    function
}

extern "C" fn mock_setter_thunk(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    property: f64,
    implementation: f64,
    options: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let property = scope.root_nanbox_f64(property);
    let implementation = scope.root_nanbox_f64(implementation);
    let options = scope.root_nanbox_f64(options);
    let (implementation, options) =
        normalize_mock_method_args(implementation.get_nanbox_f64(), options.get_nanbox_f64());
    let implementation = scope.root_nanbox_f64(implementation);
    let options = parse_mock_method_options(options, false, true);
    validate_mock_accessor_options(options, "setter");
    create_setter_mock(
        target.get_nanbox_f64(),
        property.get_nanbox_f64(),
        implementation.get_nanbox_f64(),
        options.times,
    )
}

extern "C" fn mock_reset_thunk(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    restore_tracked_mocks();
    MOCK_STATES.with(|states| {
        for state in states.borrow_mut().iter_mut() {
            state.tracked = false;
        }
    });
    crate::timer::js_mock_timers_reset();
    undefined_value()
}

fn restore_tracked_mocks() {
    let ids = MOCK_STATES.with(|states| {
        states
            .borrow()
            .iter()
            .filter(|state| state.tracked)
            .map(|state| state.id)
            .collect::<Vec<_>>()
    });
    for id in ids {
        restore_mock_state(id);
    }
    property_mock::restore_all();
}

extern "C" fn mock_restore_all_thunk(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    restore_tracked_mocks();
    undefined_value()
}

fn mock_object_value() -> f64 {
    MOCK_OBJECT.with(|slot| {
        if let Some(ptr) = *slot.borrow() {
            return boxed_ptr(ptr);
        }
        let timers = crate::realm_decl! { birth js_object_alloc(0, 5); realm { "node:test.mock.timers", kind = namespace, members = { enable, attrs = writable | enumerable | configurable; tick, attrs = writable | enumerable | configurable; runAll, attrs = writable | enumerable | configurable; setTime, attrs = writable | enumerable | configurable; reset, attrs = writable | enumerable | configurable; [Symbol.dispose]; }; } };
        set_field(
            timers,
            "enable",
            closure_value(crate::fn_info!(#[realm("node:test.mock.timers.enable", provider = closure)] export crate::node_submodules::test::mock_timers_enable, 1; with_declared(1)), 1),
        );
        set_field(
            timers,
            "tick",
            closure_value(crate::fn_info!(#[realm("node:test.mock.timers.tick", provider = closure)] export crate::node_submodules::test::mock_timers_tick, 1; with_declared(1)), 1),
        );
        set_field(
            timers,
            "runAll",
            closure_value(crate::fn_info!(#[realm("node:test.mock.timers.runAll", provider = closure)] export crate::node_submodules::test::mock_timers_run_all, 0; with_declared(0)), 0),
        );
        set_field(
            timers,
            "setTime",
            closure_value(
                crate::fn_info!(#[realm("node:test.mock.timers.setTime", provider = closure)] export crate::node_submodules::test::mock_timers_set_time, 1; with_declared(1)),
                1,
            ),
        );
        let reset = closure_value(crate::fn_info!(#[realm(realm_decl! { "node:test.mock.timers[\"@@dispose\"]", constructible = true; "node:test.mock.timers.reset", provider = closure; })] export crate::node_submodules::test::mock_timers_reset, 0; with_declared(0)), 0);
        set_field(timers, "reset", reset);
        let dispose = crate::symbol::well_known_symbol("dispose");
        if !dispose.is_null() {
            let dispose_closure = make_closure(
                crate::fn_info!(mock_timers_reset, 0; with_declared(0)),
                0,
                0,
            );
            crate::object::set_bound_native_closure_name(dispose_closure, "[Symbol.dispose]");
            unsafe {
                crate::symbol::js_object_set_symbol_property(
                    boxed_ptr(timers),
                    boxed_ptr(dispose),
                    boxed_ptr(dispose_closure),
                );
            }
            crate::symbol::set_symbol_property_attrs(
                timers as usize,
                dispose as usize,
                crate::object::PropertyAttrs::new(true, false, true),
            );
        }

        let mock = crate::realm_decl! { birth js_object_alloc(0, 8); realm { "node:test.mock", kind = namespace, members = { fn, attrs = writable | enumerable | configurable; method, attrs = writable | enumerable | configurable; getter, attrs = writable | enumerable | configurable; setter, attrs = writable | enumerable | configurable; property, attrs = writable | enumerable | configurable; reset, attrs = writable | enumerable | configurable; restoreAll, attrs = writable | enumerable | configurable; timers, attrs = writable | enumerable | configurable; }; } };
        set_field(
            mock,
            "fn",
            closure_value(crate::fn_info!(#[realm("node:test.mock.fn", provider = closure)] export crate::node_submodules::test::mock_fn_thunk, 3; with_declared(3)), 3),
        );
        set_field(
            mock,
            "method",
            closure_value(crate::fn_info!(#[realm("node:test.mock.method", provider = closure)] export crate::node_submodules::test::mock_method_thunk, 4; with_declared(4)), 4),
        );
        set_field(
            mock,
            "getter",
            closure_value(crate::fn_info!(#[realm("node:test.mock.getter", provider = closure)] export crate::node_submodules::test::mock_getter_thunk, 4; with_declared(4)), 4),
        );
        set_field(
            mock,
            "setter",
            closure_value(crate::fn_info!(#[realm("node:test.mock.setter", provider = closure)] export crate::node_submodules::test::mock_setter_thunk, 4; with_declared(4)), 4),
        );
        set_field(mock, "property", property_mock::tracker_property_value());
        set_field(
            mock,
            "reset",
            closure_value(crate::fn_info!(#[realm("node:test.mock.reset", provider = closure)] export crate::node_submodules::test::mock_reset_thunk, 0; with_declared(0)), 0),
        );
        set_field(
            mock,
            "restoreAll",
            closure_value(
                crate::fn_info!(#[realm("node:test.mock.restoreAll", provider = closure)] export crate::node_submodules::test::mock_restore_all_thunk, 0; with_declared(0)),
                0,
            ),
        );
        set_field(mock, "timers", boxed_ptr(timers));
        *slot.borrow_mut() = Some(mock);
        boxed_ptr(mock)
    })
}

extern "C" fn test_context_diagnostic(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
) -> f64 {
    let message =
        value_to_string(message).unwrap_or_else(|| crate::builtins::format_jsvalue(message, 0));
    CURRENT_DIAGNOSTICS.with(|diagnostics| diagnostics.borrow_mut().push(message));
    undefined_value()
}

extern "C" fn test_context_plan(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    expected: f64,
) -> f64 {
    let n = crate::builtins::js_number_coerce(expected);
    if !n.is_finite() || n < 0.0 {
        let message = format!(
            "The \"count\" argument must be a non-negative finite number. Received {}",
            crate::fs::validate::describe_received(expected)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
    }
    CURRENT_PLAN.with(|slot| slot.set(Some(n as u32)));
    undefined_value()
}

extern "C" fn test_context_skip(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    CURRENT_TEST_OVERRIDE.with(|slot| slot.set(TEST_OVERRIDE_SKIP));
    if let Some(reason) = value_to_string(reason) {
        CURRENT_DIAGNOSTICS
            .with(|diagnostics| diagnostics.borrow_mut().push(format!("# SKIP {reason}")));
    }
    undefined_value()
}

extern "C" fn test_context_todo(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    CURRENT_TEST_OVERRIDE.with(|slot| slot.set(TEST_OVERRIDE_TODO));
    if let Some(reason) = value_to_string(reason) {
        CURRENT_DIAGNOSTICS
            .with(|diagnostics| diagnostics.borrow_mut().push(format!("# TODO {reason}")));
    }
    undefined_value()
}

fn record_test_context_assertion() {
    CURRENT_ASSERT_COUNT.with(|count| count.set(count.get() + 1));
}

/// The message of a comparison: a missing argument arrives as `undefined` here.
fn comparison_message(message: f64) -> f64 {
    if message.to_bits() == crate::value::TAG_UNDEFINED {
        f64::from_bits(crate::value::TAG_HOLE)
    } else {
        message
    }
}

macro_rules! test_context_assertion3 {
    ($name:ident, $assertion:path) => {
        test_context_assertion3!($name, $assertion, comparison_message);
    };
    ($name:ident, $assertion:path, $message:path) => {
        extern "C" fn $name(
            _closure: *const ClosureHeader,
            _this: crate::closure::JsThis,
            actual: f64,
            expected: f64,
            message: f64,
        ) -> f64 {
            record_test_context_assertion();
            $assertion(actual, expected, $message(message))
        }
    };
}

test_context_assertion3!(
    test_context_assert_deep_equal,
    crate::object::js_assert_deep_equal
);
test_context_assertion3!(
    test_context_assert_deep_strict_equal,
    crate::object::js_assert_deep_strict_equal
);
test_context_assertion3!(
    test_context_assert_does_not_match,
    crate::object::js_assert_does_not_match
);
test_context_assertion3!(
    test_context_assert_does_not_reject,
    crate::object::js_assert_does_not_reject,
    std::convert::identity
);
test_context_assertion3!(
    test_context_assert_does_not_throw,
    crate::object::js_assert_does_not_throw,
    std::convert::identity
);
test_context_assertion3!(test_context_assert_equal, crate::object::js_assert_equal);
test_context_assertion3!(test_context_assert_match, crate::object::js_assert_match);
test_context_assertion3!(
    test_context_assert_not_deep_equal,
    crate::object::js_assert_not_deep_equal
);
test_context_assertion3!(
    test_context_assert_not_strict_equal,
    crate::object::js_assert_not_strict_equal
);
test_context_assertion3!(
    test_context_assert_rejects,
    crate::object::js_assert_rejects,
    std::convert::identity
);
test_context_assertion3!(
    test_context_assert_strict_equal,
    crate::object::js_assert_strict_equal
);
test_context_assertion3!(
    test_context_assert_throws,
    crate::object::js_assert_throws,
    std::convert::identity
);

crate::fn_info!(#[realm(throws = passes(3))] declare
extern "C" fn test_context_assert_ok(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    message: f64,
) -> f64 {
    record_test_context_assertion();
    crate::object::js_assert_ok(value, message)
}
);

extern "C" fn test_context_assert_fail(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
) -> f64 {
    record_test_context_assertion();
    crate::object::js_assert_fail(message)
}

extern "C" fn test_context_assert_if_error(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    record_test_context_assertion();
    crate::object::js_assert_if_error(value)
}

fn test_context_value(name: &str) -> f64 {
    let assert = js_object_alloc(0, 17);
    for (name, func, arity) in [
        (
            "deepEqual",
            crate::fn_info!(test_context_assert_deep_equal, 3; with_declared(3)),
            3,
        ),
        (
            "deepStrictEqual",
            crate::fn_info!(test_context_assert_deep_strict_equal, 3; with_declared(3)),
            3,
        ),
        (
            "doesNotMatch",
            crate::fn_info!(test_context_assert_does_not_match, 3; with_declared(3)),
            3,
        ),
        (
            "doesNotReject",
            crate::fn_info!(test_context_assert_does_not_reject, 3; with_declared(3)),
            3,
        ),
        (
            "doesNotThrow",
            crate::fn_info!(test_context_assert_does_not_throw, 3; with_declared(3)),
            3,
        ),
        (
            "equal",
            crate::fn_info!(test_context_assert_equal, 3; with_declared(3)),
            3,
        ),
        (
            "fail",
            crate::fn_info!(test_context_assert_fail, 1; with_declared(1)),
            1,
        ),
        (
            "ifError",
            crate::fn_info!(test_context_assert_if_error, 1; with_declared(1)),
            1,
        ),
        (
            "match",
            crate::fn_info!(test_context_assert_match, 3; with_declared(3)),
            3,
        ),
        (
            "notDeepEqual",
            crate::fn_info!(test_context_assert_not_deep_equal, 3; with_declared(3)),
            3,
        ),
        (
            "notStrictEqual",
            crate::fn_info!(test_context_assert_not_strict_equal, 3; with_declared(3)),
            3,
        ),
        (
            "ok",
            crate::fn_info!(test_context_assert_ok, 2; with_declared(2)),
            2,
        ),
        (
            "rejects",
            crate::fn_info!(test_context_assert_rejects, 3; with_declared(3)),
            3,
        ),
        (
            "strictEqual",
            crate::fn_info!(test_context_assert_strict_equal, 3; with_declared(3)),
            3,
        ),
        (
            "throws",
            crate::fn_info!(test_context_assert_throws, 3; with_declared(3)),
            3,
        ),
    ] {
        set_field(assert, name, closure_value(func, arity));
    }
    set_field(
        assert,
        "snapshot",
        closure_value(crate::fn_info!(assert_snapshot, 2; with_declared(2)), 2),
    );
    set_field(
        assert,
        "fileSnapshot",
        closure_value(
            crate::fn_info!(assert_file_snapshot, 3; with_declared(3)),
            3,
        ),
    );
    let ctx = js_object_alloc(0, 8);
    let test_fn = closure_value(crate::fn_info!(#[realm("node:test.default", provider = closure, members = { test = ref("node:test.default"), attrs = writable | enumerable | configurable; skip, attrs = writable | enumerable | configurable; todo, attrs = writable | enumerable | configurable; only, attrs = writable | enumerable | configurable; })] export crate::node_submodules::test::runner::thunk_test, 3; with_declared(3)), 3);
    let test_fn_ptr = raw_ptr_from_value(test_fn);
    let test_fn = if crate::value::addr_class::is_plausible_heap_addr(test_fn_ptr) {
        boxed_ptr(decorate_test_export(
            test_fn_ptr as *mut ClosureHeader,
            false,
            false,
        ))
    } else {
        test_fn
    };
    set_field(ctx, "name", string_value(name));
    set_field(ctx, "assert", boxed_ptr(assert));
    set_field(ctx, "mock", mock_object_value());
    set_field(ctx, "test", test_fn);
    set_field(
        ctx,
        "diagnostic",
        closure_value(
            crate::fn_info!(test_context_diagnostic, 1; with_declared(1)),
            1,
        ),
    );
    set_field(
        ctx,
        "plan",
        closure_value(crate::fn_info!(test_context_plan, 1; with_declared(1)), 1),
    );
    set_field(
        ctx,
        "skip",
        closure_value(crate::fn_info!(test_context_skip, 1; with_declared(1)), 1),
    );
    set_field(
        ctx,
        "todo",
        closure_value(crate::fn_info!(test_context_todo, 1; with_declared(1)), 1),
    );
    boxed_ptr(ctx)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TestMode {
    Normal,
    Skip,
    Todo,
    Only,
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_fn(
    original: f64,
    implementation_or_options: f64,
    options: f64,
) -> f64 {
    mock_fn_thunk(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        original,
        implementation_or_options,
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_method(
    target: f64,
    property: f64,
    implementation: f64,
    options: f64,
) -> f64 {
    mock_method_thunk(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        target,
        property,
        implementation,
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_getter(
    target: f64,
    property: f64,
    implementation: f64,
    options: f64,
) -> f64 {
    mock_getter_thunk(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        target,
        property,
        implementation,
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_setter(
    target: f64,
    property: f64,
    implementation: f64,
    options: f64,
) -> f64 {
    mock_setter_thunk(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        target,
        property,
        implementation,
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_property(target: f64, property: f64, value: f64) -> f64 {
    property_mock::create(target, property, true, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_property_with_presence(
    target: f64,
    property: f64,
    value: f64,
    value_present: i32,
) -> f64 {
    property_mock::create(target, property, value_present != 0, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_reset() -> f64 {
    mock_reset_thunk(std::ptr::null(), crate::closure::plain_call_receiver())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_restore_all() -> f64 {
    mock_restore_all_thunk(std::ptr::null(), crate::closure::plain_call_receiver())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_snapshot_set_default_serializers(serializers: f64) -> f64 {
    snapshot_set_default_serializers(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        serializers,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_snapshot_set_resolve_snapshot_path(resolver: f64) -> f64 {
    snapshot_set_resolve_snapshot_path(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        resolver,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_timers_enable(options: f64) -> f64 {
    mock_timers_enable(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_timers_tick(ms: f64) -> f64 {
    mock_timers_tick(std::ptr::null(), crate::closure::plain_call_receiver(), ms)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_timers_run_all() -> f64 {
    mock_timers_run_all(std::ptr::null(), crate::closure::plain_call_receiver())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_timers_set_time(ms: f64) -> f64 {
    mock_timers_set_time(std::ptr::null(), crate::closure::plain_call_receiver(), ms)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_test_mock_timers_reset() -> f64 {
    mock_timers_reset(std::ptr::null(), crate::closure::plain_call_receiver())
}

pub(crate) fn decorate_test_export(
    closure: *mut ClosureHeader,
    include_test_alias: bool,
    suite: bool,
) -> *mut ClosureHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_handle = scope.root_raw_mut_ptr(closure);
    if include_test_alias {
        crate::closure::closure_set_dynamic_prop(
            closure_handle.get_raw_mut_ptr::<ClosureHeader>() as usize,
            "test",
            boxed_ptr(closure_handle.get_raw_mut_ptr::<ClosureHeader>()),
        );
    }
    let decorators = if suite {
        [
            (
                "skip",
                crate::fn_info!(#[realm("node:test.describe.skip", provider = closure)] export crate::node_submodules::test::runner::thunk_test_suite_skip, 3; with_declared(3)),
            ),
            (
                "todo",
                crate::fn_info!(#[realm("node:test.describe.todo", provider = closure)] export crate::node_submodules::test::runner::thunk_test_suite_todo, 3; with_declared(3)),
            ),
            (
                "only",
                crate::fn_info!(#[realm("node:test.describe.only", provider = closure)] export crate::node_submodules::test::runner::thunk_test_suite_only, 3; with_declared(3)),
            ),
        ]
    } else {
        [
            (
                "skip",
                crate::fn_info!(#[realm(realm_decl! { "node:test.default.skip", provider = closure; "node:test.skip", provider = closure_alloc; })] export crate::node_submodules::test::runner::thunk_test_skip, 3; with_declared(3)),
            ),
            (
                "todo",
                crate::fn_info!(#[realm(realm_decl! { "node:test.default.todo", provider = closure; "node:test.todo", provider = closure_alloc; })] export crate::node_submodules::test::runner::thunk_test_todo, 3; with_declared(3)),
            ),
            (
                "only",
                crate::fn_info!(#[realm(realm_decl! { "node:test.default.only", provider = closure; "node:test.only", provider = closure_alloc; })] export crate::node_submodules::test::runner::thunk_test_only, 3; with_declared(3)),
            ),
        ]
    };
    for (name, func) in decorators {
        let method = scope.root_nanbox_f64(closure_value(func, 3));
        crate::closure::closure_set_dynamic_prop(
            closure_handle.get_raw_mut_ptr::<ClosureHeader>() as usize,
            name,
            method.get_nanbox_f64(),
        );
    }
    closure_handle.get_raw_mut_ptr()
}

pub(crate) fn test_special_export_value(name: &str) -> Option<f64> {
    match name {
        "mock" => Some(mock_object_value()),
        "snapshot" => Some(snapshot_object_value()),
        _ => None,
    }
}

pub(crate) fn scan_test_module_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    MOCK_OBJECT.with(|slot| {
        if let Some(ptr) = slot.borrow_mut().as_mut() {
            visitor.visit_raw_mut_ptr_slot(ptr);
        }
    });
    SNAPSHOT_OBJECT.with(|slot| {
        if let Some(ptr) = slot.borrow_mut().as_mut() {
            visitor.visit_raw_mut_ptr_slot(ptr);
        }
    });
    SNAPSHOT_RESOLVER.with(|slot| {
        let mut value = slot.get();
        visitor.visit_nanbox_f64_slot(&mut value);
        slot.set(value);
    });
    MOCK_STATES.with(|states| {
        for state in states.borrow_mut().iter_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.original);
            visitor.visit_nanbox_f64_slot(&mut state.implementation);
            visitor.visit_nanbox_f64_slot(&mut state.calls);
            visitor.visit_nanbox_f64_slot(&mut state.context);
            visitor.visit_nanbox_f64_slot(&mut state.function);
            for (_, implementation) in state.once.iter_mut() {
                visitor.visit_nanbox_f64_slot(implementation);
            }
            if let MockRestoreTarget::ObjectProperty {
                target, original, ..
            } = &mut state.restore
            {
                visitor.visit_nanbox_f64_slot(target);
                visitor.visit_nanbox_f64_slot(original);
            }
            if let MockRestoreTarget::ObjectAccessor {
                target,
                original_accessor,
                original_value,
                ..
            } = &mut state.restore
            {
                visitor.visit_nanbox_f64_slot(target);
                visitor.visit_nanbox_f64_slot(original_value);
                if let Some(accessor) = original_accessor {
                    for bits in [&mut accessor.get, &mut accessor.set] {
                        if *bits != 0 {
                            visitor.visit_nanbox_u64_slot(bits);
                        }
                    }
                }
            }
        }
    });
    property_mock::scan_roots_mut(visitor);
}

#[cfg(test)]
#[path = "test_unit_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "test_once_unit_tests.rs"]
mod once_tests;

#[cfg(test)]
#[path = "test_root_unit_tests.rs"]
mod root_tests;
