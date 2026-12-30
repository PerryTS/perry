//! Built-in thunks with a variable argument list (Math.max/min,
//! Object.assign, String.fromCharCode/fromCodePoint, the generic
//! String.prototype methods, the host Reflect methods) and host native
//! functions take the call's arguments in place (`FN_REST_NATIVE_ARGS`): a
//! runtime-dispatched call of them builds no rest array.

struct Scope {
    _suppress: crate::gc::GcSuppressScope,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Scope {
    fn new() -> Self {
        Self {
            _lock: crate::gc::global_side_table_test_lock(),
            _suppress: crate::gc::GcSuppressScope::new(),
        }
    }
}

fn closure_value(info: *const crate::closure::JsFunctionInfo) -> f64 {
    crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(info, 0) as i64)
}

fn arena_bytes_during<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = crate::arena::arena_in_use_bytes();
    let result = f();
    (result, crate::arena::arena_in_use_bytes() - before)
}

fn math_max_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(native_args super::builtin_thunks::math_max_thunk, 0; with_flags(crate::closure::FN_BUILTIN))
}

fn math_min_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(native_args super::builtin_thunks::math_min_thunk, 0; with_flags(crate::closure::FN_BUILTIN))
}

unsafe fn call(function: f64, args: &[f64]) -> f64 {
    unsafe {
        crate::closure::native_call_value_this(
            function,
            crate::closure::JsThis::UNDEFINED,
            args.as_ptr(),
            args.len(),
        )
    }
}

#[test]
fn math_max_and_min_values() {
    let _scope = Scope::new();
    unsafe {
        let max = closure_value(math_max_info());
        let min = closure_value(math_min_info());
        assert_eq!(call(max, &[]), f64::NEG_INFINITY);
        assert_eq!(call(min, &[]), f64::INFINITY);
        assert_eq!(call(max, &[3.0]), 3.0);
        assert_eq!(call(max, &[1.0, 7.0, -2.0, 4.0, 6.5]), 7.0);
        assert_eq!(call(min, &[1.0, 7.0, -2.0, 4.0, 6.5]), -2.0);
        assert!(call(max, &[1.0, f64::NAN, 9.0]).is_nan());
        assert!(call(min, &[f64::NAN]).is_nan());
        assert!(call(max, &[-0.0, 0.0]).is_sign_positive());
        assert!(call(max, &[0.0, -0.0]).is_sign_positive());
        assert!(call(min, &[0.0, -0.0]).is_sign_negative());
        assert!(call(min, &[-0.0, 0.0]).is_sign_negative());
        // A string argument takes the rooted ToNumber path.
        let s = crate::string::js_string_from_bytes(b"12".as_ptr(), 2);
        assert_eq!(
            call(max, &[3.0, crate::value::js_nanbox_string(s as i64)]),
            12.0
        );
    }
}

#[test]
fn runtime_dispatched_math_max_builds_no_array() {
    let _scope = Scope::new();
    unsafe {
        let max = closure_value(math_max_info());
        let ptr = crate::value::js_nanbox_get_pointer(max) as *const crate::closure::ClosureHeader;
        let args = [2.0, 5.0, 3.0];
        call(max, &args);
        let (results, bytes) = arena_bytes_during(|| {
            let mut results = Vec::new();
            for _ in 0..64 {
                results.push(call(max, &args));
                results.push(crate::closure::js_closure_call2(
                    ptr,
                    crate::closure::JsThis::UNDEFINED,
                    2.0,
                    5.0,
                ));
                results.push(crate::closure::js_closure_call_array(
                    ptr as i64,
                    crate::closure::JsThis::UNDEFINED,
                    args.as_ptr(),
                    args.len() as i64,
                ));
            }
            results
        });
        assert!(results.iter().all(|r| *r == 5.0));
        assert_eq!(
            bytes, 0,
            "a dispatched Math.max call must not build a rest array"
        );
    }
}

#[test]
fn string_from_char_code_takes_its_arguments_in_place() {
    let _scope = Scope::new();
    unsafe {
        let info =
            crate::fn_info!(native_args super::bigint_promise::string_from_char_code_static, 1);
        let f = closure_value(info);
        let units: Vec<f64> = (0..40).map(|i| f64::from(65 + i % 26)).collect();
        let out = call(f, &units);
        let s = crate::builtins::js_string_coerce(out);
        let text = crate::object::has_own_helpers::str_from_string_header(s).unwrap();
        assert_eq!(text, "ABCDEFGHIJKLMNOPQRSTUVWXYZABCDEFGHIJKLMN");
        let code =
            crate::fn_info!(native_args super::bigint_promise::string_from_code_point_static, 1);
        let g = closure_value(code);
        let out = call(g, &[128512.0, 97.0]);
        let s = crate::builtins::js_string_coerce(out);
        assert_eq!(
            crate::object::has_own_helpers::str_from_string_header(s).unwrap(),
            "\u{1F600}a"
        );
    }
}

// A host native function made the way an embedder makes one: its own static
// record from `JsFunctionInfo::of_native_args`, a closure with captures. The
// runtime hands it the caller's argument slice on every dispatch path.
crate::perry_thread_local! {
    static HOST_SEEN: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe extern "C" fn host_body(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let args = if len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(args, len) }
    };
    let capture = crate::closure::js_closure_get_capture_bits(closure, 0);
    HOST_SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        seen.clear();
        seen.push(capture);
        seen.push(this.bits());
        seen.extend(args.iter().map(|value| value.to_bits()));
    });
    len as f64
}

static HOST_INFO: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of_native_args(
    host_body as crate::codegen_abi::JsNativeArgsBody<crate::closure::ClosureHeader>,
    0,
)
.with_flags(
    crate::closure::FN_STRICT | crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR,
);

#[test]
fn host_native_args_function_gets_the_callers_slice() {
    let _scope = Scope::new();
    unsafe {
        let closure = crate::closure::js_closure_alloc(&HOST_INFO, 1);
        crate::closure::js_closure_set_capture_bits(closure, 0, 0x1234);
        let value = crate::value::js_nanbox_pointer(closure as i64);
        let receiver = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
        let this = crate::closure::JsThis::from_f64(receiver);
        let take = || HOST_SEEN.with(|seen| std::mem::take(&mut *seen.borrow_mut()));
        crate::closure::js_closure_call3(closure, this, 1.0, 2.0, 3.0);
        assert_eq!(
            take(),
            vec![
                0x1234,
                receiver.to_bits(),
                1.0f64.to_bits(),
                2.0f64.to_bits(),
                3.0f64.to_bits()
            ]
        );
        let (_, bytes) = arena_bytes_during(|| {
            for _ in 0..64 {
                crate::closure::js_closure_call0(closure, this);
                crate::closure::js_closure_call2(closure, this, 1.0, 2.0);
                crate::closure::js_closure_call_array(closure as i64, this, [4.0, 5.0].as_ptr(), 2);
                crate::closure::native_call_value_this(value, this, [6.0].as_ptr(), 1);
            }
        });
        assert_eq!(take(), vec![0x1234, receiver.to_bits(), 6.0f64.to_bits()]);
        assert_eq!(
            bytes, 0,
            "a host native-args function call must not build a rest array"
        );
    }
}

/// `Number()` is 0 and `Number(undefined)` is NaN; `String()` is "" and
/// `String(undefined)` is "undefined": the bodies see how many arguments the
/// call passed, on every way into them.
#[test]
fn number_and_string_tell_no_argument_from_undefined() {
    use crate::closure::{JsThis, js_closure_call0, js_closure_call1};
    let _scope = Scope::new();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let pointer =
        |f: f64| crate::value::js_nanbox_get_pointer(f) as *const crate::closure::ClosureHeader;
    let text = |value: f64| {
        let s = crate::builtins::js_string_coerce(value);
        unsafe { crate::object::has_own_helpers::str_from_string_header(s) }
            .unwrap()
            .to_string()
    };
    unsafe {
        let number = closure_value(
            crate::fn_info!(native_args super::builtin_thunks::global_this_number_thunk, 1),
        );
        assert_eq!(call(number, &[]).to_bits(), 0.0f64.to_bits());
        assert!(call(number, &[undefined]).is_nan());
        assert_eq!(call(number, &[7.0, undefined]), 7.0);
        assert_eq!(js_closure_call0(pointer(number), JsThis::UNDEFINED), 0.0);
        assert!(js_closure_call1(pointer(number), JsThis::UNDEFINED, undefined).is_nan());

        let string = closure_value(
            crate::fn_info!(native_args super::builtin_thunks::global_this_string_thunk, 1),
        );
        assert_eq!(text(call(string, &[])), "");
        assert_eq!(text(call(string, &[undefined])), "undefined");
        assert_eq!(text(call(string, &[7.0, undefined])), "7");
        assert_eq!(
            text(js_closure_call0(pointer(string), JsThis::UNDEFINED)),
            ""
        );
    }
}

/// A callback loop resolves such a body once and builds no array for a call.
#[test]
fn a_callback_loop_resolves_a_native_arguments_body() {
    let _scope = Scope::new();
    let max = closure_value(math_max_info());
    let ptr = crate::value::js_nanbox_get_pointer(max) as *const crate::closure::ClosureHeader;
    let site = crate::closure::DirectCall3::resolve(ptr);
    assert!(site.is_direct());
    let (result, bytes) =
        arena_bytes_during(|| site.call(ptr, crate::closure::JsThis::UNDEFINED, 2.0, 5.0, 3.0));
    assert_eq!((result, bytes), (5.0, 0));
}
