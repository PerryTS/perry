use super::*;

// The realm image and worker population name the same owning function-info
// static. Its export is derived by fn_info! and the manifest producer.
pub(crate) const ARRAY_CONSTRUCTOR_INFO: *const crate::closure::JsFunctionInfo = crate::fn_info!(
    #[realm(Array, kind = constructor, provider = builtin_constructor, members = { isArray; from; fromAsync; of; prototype; [Symbol.species] = accessor(get = "Array[\"@@species\"].<get>"); }, spec = {length = 1}, emit = metadata(realm_function_metadata), births = ["%ArrayIteratorPrototype%"])]
    export crate::object::global_this::builtin_thunks::global_this_array_thunk, 1; with_rest(0)
);

pub(crate) extern "C" fn global_this_array_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() && !_closure.is_null() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let function = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(_closure as i64));
        let rest = scope.root_nanbox_f64(rest);
        let args = super::global_this_rest_array_values(rest.get_nanbox_f64());
        let function = function.get_nanbox_f64();
        if let Some(result) =
            unsafe { super::host_core_intrinsics::construct_direct(function, &args, function) }
        {
            return result;
        }
    }
    let rest_value = crate::value::JSValue::from_bits(rest.to_bits());
    let args_arr = if rest_value.is_pointer() {
        rest_value.as_pointer::<crate::array::ArrayHeader>()
    } else {
        std::ptr::null()
    };
    let argc = crate::array::js_array_length(args_arr);
    if argc == 1 {
        let first = crate::array::js_array_get_f64(args_arr, 0);
        let arr = crate::array::js_array_constructor_single(first);
        return crate::value::js_nanbox_pointer(arr as i64);
    }
    let arr = crate::array::js_array_alloc(argc);
    unsafe {
        (*arr).length = argc;
        for i in 0..argc {
            let value = crate::array::js_array_get_f64(args_arr, i);
            crate::array::js_array_set_f64(arr, i, value);
        }
    }
    crate::value::js_nanbox_pointer(arr as i64)
}

/// `String` as a value. `String()` is `""` and `String(undefined)` is
/// `"undefined"`, so the body takes its arguments in place.
pub(crate) unsafe extern "C" fn global_this_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let string_ptr = match unsafe { super::array_error::native_args(args, len) }.first() {
        Some(&value) => crate::builtins::js_string_coerce(value),
        None => crate::string::js_string_from_bytes(b"".as_ptr(), 0),
    };
    crate::value::js_nanbox_string(string_ptr as i64)
}

pub(crate) extern "C" fn global_this_object_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() && !_closure.is_null() {
        let function = crate::value::js_nanbox_pointer(_closure as i64);
        if let Some(result) =
            unsafe { super::host_core_intrinsics::construct_direct(function, &[value], function) }
        {
            return result;
        }
    }
    crate::object::js_object_coerce(value)
}

/// The first argument, which Node requires: an explicit `undefined` is one,
/// an absent one throws.
fn required_argument(args: &[f64], name: &str) -> f64 {
    let Some(&value) = args.first() else {
        crate::fs::validate::throw_type_error_with_code(
            &format!("The \"{name}\" argument must be specified"),
            "ERR_MISSING_ARGS",
        )
    };
    value
}

pub(crate) extern "C" fn global_this_structured_clone_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let args = unsafe { super::array_error::native_args(args, argc) };
    // Node passes the whole sentence as the name, so its message holds it twice.
    let value = required_argument(args, "The value argument must be specified");
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    // The direct call's body (`js_structured_clone_with_options`): a value
    // call honours `{ transfer }` exactly as `structuredClone(v, o)` does.
    crate::thread_hook_slots::structured_clone(value, args.get(1).copied().unwrap_or(undefined))
}

pub(crate) extern "C" fn global_this_atob_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let value = required_argument(
        unsafe { super::array_error::native_args(args, argc) },
        "input",
    );
    let decoded = crate::string::js_atob(value);
    crate::value::js_nanbox_string(decoded as i64)
}

pub(crate) extern "C" fn global_this_btoa_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let value = required_argument(
        unsafe { super::array_error::native_args(args, argc) },
        "input",
    );
    let encoded = crate::string::js_btoa(value);
    crate::value::js_nanbox_string(encoded as i64)
}

pub(crate) extern "C" fn math_f16round_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::math::js_math_f16round(value)
}

pub(crate) extern "C" fn math_random_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::math::js_math_random()
}

fn math_number_arg(value: f64) -> f64 {
    crate::builtins::js_number_coerce(value)
}

fn math_to_int32(value: f64) -> i32 {
    let n = math_number_arg(value);
    // ES ToInt32 without a floating-point remainder (#10511): one
    // truncating conversion for |n| < 2^63, the exponent rule beyond.
    crate::value::dyn_to_int32(n)
}

fn math_to_uint32(value: f64) -> u32 {
    math_to_int32(value) as u32
}

macro_rules! math_unary_thunk {
    ($name:ident, $body:expr_2021) => {
        pub(crate) extern "C" fn $name(
            _closure: *const crate::closure::ClosureHeader,
            _this: crate::closure::JsThis,
            value: f64,
        ) -> f64 {
            let x = math_number_arg(value);
            ($body)(x)
        }
    };
}

math_unary_thunk!(math_abs_thunk, |x: f64| x.abs());
math_unary_thunk!(math_acos_thunk, |x: f64| crate::math::js_math_acos(x));
math_unary_thunk!(math_acosh_thunk, |x: f64| crate::math::js_math_acosh(x));
math_unary_thunk!(math_asin_thunk, |x: f64| crate::math::js_math_asin(x));
math_unary_thunk!(math_asinh_thunk, |x: f64| crate::math::js_math_asinh(x));
math_unary_thunk!(math_atan_thunk, |x: f64| crate::math::js_math_atan(x));
math_unary_thunk!(math_atanh_thunk, |x: f64| crate::math::js_math_atanh(x));
math_unary_thunk!(math_cbrt_thunk, |x: f64| crate::math::js_math_cbrt(x));
math_unary_thunk!(math_ceil_thunk, |x: f64| x.ceil());
math_unary_thunk!(math_cos_thunk, |x: f64| crate::math::js_math_cos(x));
math_unary_thunk!(math_cosh_thunk, |x: f64| crate::math::js_math_cosh(x));
math_unary_thunk!(math_exp_thunk, |x: f64| crate::math::js_math_exp(x));
math_unary_thunk!(math_expm1_thunk, |x: f64| crate::math::js_math_expm1(x));
math_unary_thunk!(math_floor_thunk, |x: f64| x.floor());
math_unary_thunk!(math_fround_thunk, |x: f64| crate::math::js_math_fround(x));
math_unary_thunk!(math_log_thunk, |x: f64| crate::math::js_math_log(x));
math_unary_thunk!(math_log10_thunk, |x: f64| crate::math::js_math_log10(x));
math_unary_thunk!(math_log1p_thunk, |x: f64| crate::math::js_math_log1p(x));
math_unary_thunk!(math_log2_thunk, |x: f64| crate::math::js_math_log2(x));
math_unary_thunk!(math_sin_thunk, |x: f64| crate::math::js_math_sin(x));
math_unary_thunk!(math_sinh_thunk, |x: f64| crate::math::js_math_sinh(x));
math_unary_thunk!(math_sqrt_thunk, |x: f64| x.sqrt());
math_unary_thunk!(math_tan_thunk, |x: f64| crate::math::js_math_tan(x));
math_unary_thunk!(math_tanh_thunk, |x: f64| crate::math::js_math_tanh(x));
math_unary_thunk!(math_trunc_thunk, |x: f64| x.trunc());

pub(crate) extern "C" fn math_round_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let x = math_number_arg(value);
    js_math_round_value(x)
}

/// ECMA-262 21.3.2.28 `Math.round`. The naive `floor(x + 0.5)` is wrong for
/// two families the spec calls out (test262 Math/round/S15.8.2.15_A7):
///   * `x = 0.5 - ε/4` (just under a half): `x + 0.5` rounds *up* to exactly
///     `1.0` in f64, so `floor` yields 1 — but the true value is < 0.5 and must
///     round to +0.
///   * large odd integers where `x + 0.5 == x` loses the `.5`.
///     Rounding via `r = floor(x)` then comparing the *exact* fractional part
///     `x - r` against 0.5 avoids the pre-rounding of the `+ 0.5` add. Half rounds
///     toward +∞ (the larger integer), and the `[-0.5, -0)` band returns -0.
pub(crate) fn js_math_round_value(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() || x.is_infinite() {
        return x;
    }
    let r = x.floor();
    let rounded = if x - r >= 0.5 { r + 1.0 } else { r };
    if rounded == 0.0 && x.is_sign_negative() {
        -0.0
    } else {
        rounded
    }
}

pub(crate) extern "C" fn math_sign_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::math::js_math_sign(value)
}

pub(crate) extern "C" fn math_clz32_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    math_to_uint32(value).leading_zeros() as f64
}

pub(crate) extern "C" fn math_atan2_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    y: f64,
    x: f64,
) -> f64 {
    crate::math::js_math_atan2(math_number_arg(y), math_number_arg(x))
}

pub(crate) extern "C" fn math_imul_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    crate::math::js_math_imul(a, b)
}

pub(crate) extern "C" fn math_pow_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    base: f64,
    exp: f64,
) -> f64 {
    crate::math::js_math_pow(math_number_arg(base), math_number_arg(exp))
}

/// `Math.min` / `Math.max` over a native-arguments call: ToNumber of every
/// argument in order (a NaN does not stop the coercions), then the extremum,
/// `-0` below `+0`. Number arguments convert without running code, so a call
/// of numbers only reads the caller's values in place; any other argument may
/// run `valueOf` and collect, so the values are rooted first and read from
/// their handles.
fn math_extremum(args: &[f64], max: bool) -> f64 {
    if args
        .iter()
        .all(|value| crate::value::JSValue::from_bits(value.to_bits()).is_number())
    {
        return math_extremum_of(args.len(), |index| args[index], max);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let roots = scope.root_nanbox_f64_slice(args);
    math_extremum_of(roots.len(), |index| roots[index].get_nanbox_f64(), max)
}

fn math_extremum_of(len: usize, value: impl Fn(usize) -> f64, max: bool) -> f64 {
    let mut result = if max {
        f64::NEG_INFINITY
    } else {
        f64::INFINITY
    };
    let mut saw_nan = false;
    for index in 0..len {
        let n = math_number_arg(value(index));
        if n.is_nan() {
            saw_nan = true;
        } else if max {
            if n > result || (n == 0.0 && result == 0.0 && n.is_sign_positive()) {
                result = n;
            }
        } else if n < result || (n == 0.0 && result == 0.0 && n.is_sign_negative()) {
            result = n;
        }
    }
    if saw_nan { f64::NAN } else { result }
}

/// `Math.min`: takes its arguments in place (`FN_REST_NATIVE_ARGS`).
pub(crate) unsafe extern "C" fn math_min_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    math_extremum(unsafe { super::array_error::native_args(args, len) }, false)
}

/// `Math.max`: takes its arguments in place (`FN_REST_NATIVE_ARGS`).
pub(crate) unsafe extern "C" fn math_max_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    math_extremum(unsafe { super::array_error::native_args(args, len) }, true)
}

pub(crate) extern "C" fn math_hypot_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    // ToNumber every argument in order, then V8's algorithm over all of them.
    let values: Vec<f64> = global_this_rest_array_values(rest)
        .into_iter()
        .map(math_number_arg)
        .collect();
    perry_math::hypot_n(&values)
}

// #2905: thunks for the standard global helper functions. Each coerces its
// arguments the same way the bare-call HIR lowering does and forwards to the
// shared runtime helper so a rebound / property-read reference matches Node.

pub(crate) extern "C" fn global_this_parse_int_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    radix: f64,
) -> f64 {
    let s = crate::builtins::js_string_coerce(value);
    crate::builtins::js_parse_int(s, radix)
}

pub(crate) extern "C" fn global_this_parse_float_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let s = crate::builtins::js_string_coerce(value);
    crate::builtins::js_parse_float(s)
}

pub(crate) extern "C" fn global_this_is_nan_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::builtins::js_is_nan(value)
}

/// `globalThis.gc([force])` — request a garbage collection. This is the value
/// form of the same builtin the bare `gc()` call-intrinsic routes to, so
/// `globalThis.gc()`, `global.gc?.()`, `if (globalThis.gc) gc()`, and
/// `const f = gc; f()` all run a real collection. Perry's collector treats
/// `gc()` as a full collection, so Node's optional `force` argument is accepted
/// but ignored. Returns `undefined`.
pub(crate) extern "C" fn global_this_gc_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _force: f64,
) -> f64 {
    crate::gc::js_gc_collect();
    f64::from_bits(crate::value::JSValue::undefined().bits())
}

pub(crate) extern "C" fn global_this_is_finite_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::builtins::js_is_finite(value)
}

pub(crate) extern "C" fn global_this_encode_uri_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::value::js_nanbox_string(crate::builtins::js_encode_uri(value))
}

pub(crate) extern "C" fn global_this_decode_uri_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::value::js_nanbox_string(crate::builtins::js_decode_uri(value))
}

pub(crate) extern "C" fn global_this_encode_uri_component_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::value::js_nanbox_string(crate::builtins::js_encode_uri_component(value))
}

pub(crate) extern "C" fn global_this_decode_uri_component_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::value::js_nanbox_string(crate::builtins::js_decode_uri_component(value))
}

// #4511: legacy `escape()` / `unescape()` (ES Annex B). Used in the wild by
// `qs` for `%uXXXX` decoding, so any app pulling in `qs` (e.g. via `stripe`)
// needs them as real callable globalThis function values.
pub(crate) extern "C" fn global_this_escape_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::value::js_nanbox_string(crate::builtins::js_escape(value))
}

pub(crate) extern "C" fn global_this_unescape_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::value::js_nanbox_string(crate::builtins::js_unescape(value))
}

// #2889: call-form thunks for `Number`/`Boolean` global constructor values.
// `Object`/`String` already have dedicated thunks above; these mirror the
// bare-call HIR lowering (`Expr::NumberCoerce` / `Expr::BooleanCoerce`) so
// `const N = Number; N("42")` and `const B = Boolean; B(0)` match Node.
/// `Number()` is 0 and `Number(undefined)` is NaN, so the body takes its
/// arguments in place.
pub(crate) unsafe extern "C" fn global_this_number_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    match unsafe { super::array_error::native_args(args, len) }.first() {
        Some(&value) => crate::builtins::js_number_from_value(value),
        None => 0.0,
    }
}

pub(crate) extern "C" fn global_this_boolean_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let b = crate::value::js_is_truthy(value) != 0;
    f64::from_bits(crate::value::JSValue::bool(b).bits())
}

/// `BigInt` as a value (`const B = BigInt; B(3)`, `[1, 2].map(BigInt)`,
/// `Reflect.apply(BigInt, …)`): the call form is the same coercion the bare
/// `BigInt(x)` lowering (`Expr::BigIntCoerce`) runs. A missing argument arrives
/// as `undefined`, which the coercion rejects with the spec's TypeError.
pub(crate) extern "C" fn global_this_bigint_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let ptr = crate::bigint_hooks::js_bigint_from_f64(value);
    crate::value::js_nanbox_bigint(ptr as i64)
}

/// `Symbol` as a value (`const S = Symbol; S("x")`): the same fresh-symbol
/// allocation the bare `Symbol(x)` lowering (`Expr::SymbolNew`) runs.
/// `undefined` (absent or explicit) means no description.
pub(crate) extern "C" fn global_this_symbol_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    description: f64,
) -> f64 {
    unsafe { crate::symbol::js_symbol_new(description) }
}

pub(crate) extern "C" fn global_this_error_capture_stack_trace_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    constructor_opt: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, target),
        || crate::error::js_error_capture_stack_trace(target, constructor_opt),
    )
}

/// #2904: `Error.isError(value)` thunk — delegates to the runtime duck-check.
pub(crate) extern "C" fn global_this_error_is_error_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::error::js_error_is_error(value)
}

/// `new Function(...)` with a RUNTIME-constructed body. Static/const bodies are
/// AOT-compiled in HIR; only dynamic ones reach here. Perry has no JS
/// interpreter, but it CAN recognize the fixed templates a few popular codegen
/// libraries emit and return a real native function. Currently: `depd`'s
/// deprecation wrapper (used eagerly by `send` → Next.js). depd's wrapper just
/// logs a deprecation then forwards to the wrapped fn, so the "wrapper" can
/// simply BE that fn — `new Function(...)(fn,log,deprecate,msg,site)` returns
/// `fn`. Unrecognized templates fall back to a non-callable placeholder object
/// (prior behavior); there is no general eval.
#[unsafe(no_mangle)]
// This generated-code boundary needs different ABI spellings for Perry's two
// panic strategies. Test/debug runtimes use panic=unwind, where plain `C`
// installs an RFC-2945 abort guard; `C-unwind` keeps the dyn-eval-off refusal
// catchable (#8958). Shipping runtimes use panic=abort, where the inverse is
// true for a raw Perry exception passing through this frame (#8479): marking
// the frame `C-unwind` installs the guard that aborts an unsupported dyn-eval
// construct before the generated catch landing pad can receive it (#9207).
#[cfg(not(panic = "abort"))]
pub extern "C-unwind" fn js_function_ctor_from_strings(
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    direct_function(args_ptr, args_len)
}

#[unsafe(no_mangle)]
#[cfg(panic = "abort")]
pub extern "C" fn js_function_ctor_from_strings(args_ptr: *const f64, args_len: usize) -> f64 {
    direct_function(args_ptr, args_len)
}

/// A call that names `Function`: the build judged its text, so a mark on it
/// (`crate::text_rule`) has done its work.
fn direct_function(args_ptr: *const f64, args_len: usize) -> f64 {
    let _ = crate::text_rule::enter();
    js_function_ctor_from_strings_impl(args_ptr, args_len, None)
}

/// `Function(...)` or `new Function(...)` through the value, where the text
/// passes the rule of `perry.permissions`. `args` is a plain copy, and is read
/// before anything can allocate.
pub(crate) fn function_from_value(args: &[f64]) -> f64 {
    let entered = crate::text_rule::enter();
    js_function_ctor_from_strings_impl(args.as_ptr(), args.len(), Some(entered))
}

/// #10424: CreateDynamicFunction applies ToString to every argument, left to
/// right, before it assembles the source. A non-string must not read as `""`: that would
/// drop the parameters of `new Function(['a', 'b'], body)` (lodash `_.template` passes its
/// import names as an array) and of an object with a `toString`.
///
/// All-string argument lists (the common case) read the bytes directly. Any
/// other argument can run user code (`toString` / `valueOf` /
/// `Symbol.toPrimitive`), which can collect, so every argument is rooted
/// before the first conversion and re-read from its handle.
fn function_ctor_arg_strings(args_ptr: *const f64, args_len: usize) -> Vec<String> {
    if args_ptr.is_null() || args_len == 0 {
        return Vec::new();
    }
    let string_of = |v: f64| -> String {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        match crate::string::str_bytes_from_jsvalue(v, &mut scratch) {
            Some((p, n)) if !p.is_null() => {
                let bytes = unsafe { std::slice::from_raw_parts(p, n as usize) };
                std::str::from_utf8(bytes).unwrap_or("").to_string()
            }
            _ => String::new(),
        }
    };
    let args = unsafe { std::slice::from_raw_parts(args_ptr, args_len) };
    if args
        .iter()
        .all(|v| crate::value::JSValue::from_bits(v.to_bits()).is_any_string())
    {
        return args.iter().map(|v| string_of(*v)).collect();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let handles = scope.root_nanbox_f64_slice(args);
    handles
        .iter()
        .map(|handle| {
            let v = handle.get_nanbox_f64();
            if crate::value::JSValue::from_bits(v.to_bits()).is_any_string() {
                return string_of(v);
            }
            if unsafe { crate::symbol::js_is_symbol(v) != 0 } {
                super::super::object_ops::throw_object_type_error(
                    b"Cannot convert a Symbol value to a string",
                );
            }
            let s = crate::builtins::js_string_coerce(v);
            string_of(crate::value::js_nanbox_string(s as i64))
        })
        .collect()
}

fn js_function_ctor_from_strings_impl(
    args_ptr: *const f64,
    args_len: usize,
    entered: Option<crate::text_rule::Entered>,
) -> f64 {
    let args_vec = function_ctor_arg_strings(args_ptr, args_len);
    let arg_str = |i: usize| -> &str { args_vec.get(i).map(String::as_str).unwrap_or("") };
    // depd `wrapfunction`: `new Function("fn","log","deprecate","message",
    // "site", '…return function (…) { log.call(deprecate, message, site)\n
    // return fn.apply(this, arguments)\n}')`. The outer, called with
    // (fn,log,deprecate,message,site), returns that wrapper. Match the FULL
    // shape — exactly six args, the five parameter names verbatim, AND the
    // body substrings — so an unrelated dynamic Function body that happens to
    // contain the substrings isn't misclassified as depd's wrapper.
    if args_len == 6
        && arg_str(0) == "fn"
        && arg_str(1) == "log"
        && arg_str(2) == "deprecate"
        && arg_str(3) == "message"
        && arg_str(4) == "site"
    {
        let body = arg_str(5);
        if body.contains("return function (")
            && body.contains("log.call(deprecate, message, site)")
            && body.contains("return fn.apply(this, arguments)")
        {
            let fp = crate::fn_info!(depd_wrapfunction_outer_thunk, 5; with_declared(5));
            let closure = crate::closure::js_closure_alloc_singleton(fp);
            if !closure.is_null() {
                return crate::value::js_nanbox_pointer(closure as i64);
            }
        }
    }
    if let Some(entered) = entered {
        entered.check_function(&args_vec);
    }
    // #6559: unrecognized dynamic-Function shape → the scoped interpreter.
    // The generated source is parsed with perry-parser (the compiler's own
    // SWC front end) and evaluated by the tree-walking interpreter in
    // `crate::dyn_eval`; the returned value is a first-class runtime closure.
    // This is what ajv / fast-json-stringify / find-my-way (fastify) need —
    // their codegen has NO non-`Function` fallback. Constructs outside the
    // interpreter subset throw a diagnostic TypeError naming the construct;
    // sources that don't parse throw a SyntaxError (matching Node) — so
    // feature-probing libraries (zod's JIT probe, #6031) still get an honest
    // signal: the probe now SUCCEEDS and their generated code runs
    // interpreted.
    // The interpreter is reached through the slot the `dyn-eval` install
    // fills (see `crate::dyn_eval_hooks`), so this always-live constructor does
    // not keep it in programs that never build a function from source.
    if let Some(function) = crate::dyn_eval_hooks::function_from_strings(&args_vec) {
        return function;
    }
    // Without the evaluator (a size-optimized build with no dynamic-eval site,
    // or a prebuilt runtime whose program did not install it), keep the
    // historical clean throw: it lets feature-detecting libraries take their
    // non-`Function` fallback. The eprintln names the offending library for
    // diagnostics.
    let body = args_vec.last().map(String::as_str).unwrap_or("");
    refuse_dynamic_function(args_len, body)
}

/// #10423: the `Function` constructor called WITHOUT `new` through a value —
/// `const F = Function; F(p, body)`, lodash's `var Function = context.Function`,
/// `Function.bind(null, p)(body)`, `module.exports = Function`. `Function(…)`
/// is spec-identical to `new Function(…)`, so this is the same entry the
/// construct paths reach (`lower_call/new.rs` and `construct.rs`). The value
/// used to carry the shared no-op thunk, so every such call returned
/// `undefined`. Its info records a rest parameter (`populate.rs`), so `rest` holds
/// every argument.
#[cfg(not(panic = "abort"))]
pub(crate) extern "C-unwind" fn global_this_function_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    function_call_thunk_impl(rest)
}

#[cfg(panic = "abort")]
pub(crate) extern "C" fn global_this_function_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    function_call_thunk_impl(rest)
}

fn function_call_thunk_impl(rest: f64) -> f64 {
    // A plain copy of the rest array's slots; the impl reads them before
    // anything can allocate, and roots them before running user code.
    function_from_value(&global_this_rest_array_values(rest))
}

fn refuse_dynamic_function(args_len: usize, body: &str) -> ! {
    let preview: String = body.chars().take(160).collect();
    eprintln!(
        "[perry] dynamic Function refused (AOT, dyn-eval feature off) — {} arg(s); body[..160]={:?}",
        args_len, preview
    );
    throw_no_dynamic_code()
}

/// The TypeError of a function constructor that has no interpreter for its
/// kind of function.
pub(crate) fn throw_no_dynamic_code() -> ! {
    super::super::object_ops::throw_object_type_error(
        b"Function: dynamic code generation from a runtime string is not supported \
          in an ahead-of-time compiled binary",
    )
}

/// depd `wrapfunction` outer `(fn, log, deprecate, message, site) => wrapper`.
/// The wrapper forwards to `fn` (deprecation logging dropped — a non-essential
/// warning), so return `fn` itself: calling the "deprecated" function calls the
/// real one with identical `this`/arguments.
extern "C" fn depd_wrapfunction_outer_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    fn_v: f64,
    _log: f64,
    _deprecate: f64,
    _message: f64,
    _site: f64,
) -> f64 {
    fn_v
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
#[cfg(not(panic = "abort"))]
static KEEP_JS_FUNCTION_CTOR_FROM_STRINGS: extern "C-unwind" fn(*const f64, usize) -> f64 =
    js_function_ctor_from_strings;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
#[cfg(panic = "abort")]
static KEEP_JS_FUNCTION_CTOR_FROM_STRINGS: extern "C" fn(*const f64, usize) -> f64 =
    js_function_ctor_from_strings;

// Keep the panic-strategy-specific ABI checked even in stripped builds that
// omit the keepalive anchor.
#[cfg(not(panic = "abort"))]
const _: extern "C-unwind" fn(*const f64, usize) -> f64 = js_function_ctor_from_strings;

#[cfg(panic = "abort")]
const _: extern "C" fn(*const f64, usize) -> f64 = js_function_ctor_from_strings;

/// #2904: `Error.prepareStackTrace` default — Node leaves a hook here that
/// formats the stack from structured frames. Perry's stack strings are
/// coarse; the installed default returns the existing `error.stack` string
/// (or empty) so `typeof Error.prepareStackTrace === "function"` holds and
/// callers that invoke it get a usable string rather than a crash.
/// It reads only the error's own stack slot and calls nothing: its realm
/// declaration is `returns(prim(str))` (install_static.rs).
pub(crate) extern "C" fn global_this_error_prepare_stack_trace_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
    _structured_stack: f64,
) -> f64 {
    let jsval = crate::value::JSValue::from_bits(error.to_bits());
    if jsval.is_pointer() {
        let ptr = crate::value::js_nanbox_get_pointer(error) as *mut crate::error::ErrorHeader;
        if !ptr.is_null() {
            let stack = crate::error::js_error_get_stack(ptr);
            if !stack.is_null() {
                return crate::value::js_nanbox_string(stack as i64);
            }
        }
    }
    let empty = crate::string::js_string_from_bytes(b"".as_ptr(), 0);
    crate::value::js_nanbox_string(empty as i64)
}

/// `Proxy.revocable(target, handler)` static method thunk. Delegates to the
/// existing `js_proxy_revocable` implementation in `crate::proxy`.
pub(crate) extern "C" fn proxy_revocable_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    handler: f64,
) -> f64 {
    crate::proxy_hooks::proxy_revocable(target, handler)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_function_refusal_is_a_catchable_type_error() {
        let thrown = crate::exception::js_call_catching(|| refuse_dynamic_function(1, ""))
            .expect_err("a dyn-eval-off runtime must refuse a dynamic Function");

        let value = crate::value::JSValue::from_bits(thrown.to_bits());
        assert!(value.is_pointer(), "the refusal must throw an Error object");
        let error = crate::value::js_nanbox_get_pointer(thrown) as *mut crate::error::ErrorHeader;
        assert_eq!(
            crate::error::js_error_get_kind(error),
            crate::error::ERROR_KIND_TYPE_ERROR,
        );
    }

    fn string_value(s: &str) -> f64 {
        let header = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
        crate::value::js_nanbox_string(header as i64)
    }

    fn array_value(items: &[f64]) -> f64 {
        let mut arr = crate::array::js_array_alloc(items.len() as u32);
        for item in items {
            arr = crate::array::js_array_push_f64(arr, *item);
        }
        crate::value::js_nanbox_pointer(arr as i64)
    }

    /// #10424: every argument goes through ToString: `new Function(['a', 'b'], body)`
    /// keeps its parameters.
    #[test]
    fn function_ctor_arguments_are_converted_with_to_string() {
        let params = array_value(&[string_value("a"), string_value("b")]);
        let args = [
            params,
            f64::from_bits(crate::value::JSValue::number(1.5).bits()),
            f64::from_bits(crate::value::TAG_NULL),
            f64::from_bits(crate::value::JSValue::bool(true).bits()),
            string_value("return a"),
        ];
        assert_eq!(
            function_ctor_arg_strings(args.as_ptr(), args.len()),
            vec!["a,b", "1.5", "null", "true", "return a"],
        );
        let strings = [string_value("a"), string_value("return a")];
        assert_eq!(
            function_ctor_arg_strings(strings.as_ptr(), strings.len()),
            vec!["a", "return a"],
        );
        assert!(function_ctor_arg_strings(std::ptr::null(), 0).is_empty());
    }

    /// #10423: the `Function` value called without `new` builds a function
    /// from its (rest-bundled) arguments instead of returning `undefined`.
    #[cfg(feature = "dyn-eval")]
    #[test]
    fn function_value_call_builds_a_function() {
        let rest = array_value(&[
            array_value(&[string_value("a"), string_value("b")]),
            string_value("return a + b"),
        ]);
        let f = global_this_function_call_thunk(
            std::ptr::null(),
            crate::closure::JsThis::UNDEFINED,
            rest,
        );
        let args = [
            f64::from_bits(crate::value::JSValue::number(2.0).bits()),
            f64::from_bits(crate::value::JSValue::number(3.0).bits()),
        ];
        let result = unsafe {
            crate::closure::js_native_call_value(
                f,
                crate::closure::plain_call_receiver(),
                args.as_ptr(),
                args.len(),
            )
        };
        assert_eq!(crate::builtins::js_number_coerce(result), 5.0);
    }
}

#[cfg(test)]
mod native_args_tests;
