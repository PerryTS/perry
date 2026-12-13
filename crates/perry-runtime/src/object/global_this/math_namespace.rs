//! Math's ordered birth declaration, carried only by its feature hook.
use super::builtin_namespace::{self, Member};
use crate::object::ObjectHeader;

// Preserve the existing own-key order, including f16round after the constants.
//
// `this = ignored` on every function member: ECMA-262 21.3.2 (Function
// Properties of the Math Object, 21.3.2.1 Math.abs through 21.3.2.36
// Math.trunc, ES2025 numbering with 21.3.2.17 Math.f16round): each reads only its
// arguments (ToNumber of each, in order) and never its `this` value.
const MEMBERS: &[Member] = &[
    Member::method(
        "abs",
        crate::fn_info!(#[realm(Math.abs, this = ignored)] export crate::object::global_this::builtin_thunks::math_abs_thunk, 1; with_name("abs"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "acos",
        crate::fn_info!(#[realm(Math.acos, this = ignored)] export crate::object::global_this::builtin_thunks::math_acos_thunk, 1; with_name("acos"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "acosh",
        crate::fn_info!(#[realm(Math.acosh, this = ignored)] export crate::object::global_this::builtin_thunks::math_acosh_thunk, 1; with_name("acosh"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "asin",
        crate::fn_info!(#[realm(Math.asin, this = ignored)] export crate::object::global_this::builtin_thunks::math_asin_thunk, 1; with_name("asin"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "asinh",
        crate::fn_info!(#[realm(Math.asinh, this = ignored)] export crate::object::global_this::builtin_thunks::math_asinh_thunk, 1; with_name("asinh"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "atan",
        crate::fn_info!(#[realm(Math.atan, this = ignored)] export crate::object::global_this::builtin_thunks::math_atan_thunk, 1; with_name("atan"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "atanh",
        crate::fn_info!(#[realm(Math.atanh, this = ignored)] export crate::object::global_this::builtin_thunks::math_atanh_thunk, 1; with_name("atanh"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "atan2",
        crate::fn_info!(#[realm(Math.atan2, this = ignored)] export crate::object::global_this::builtin_thunks::math_atan2_thunk, 2; with_name("atan2"), with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
        2,
    ),
    Member::method(
        "ceil",
        crate::fn_info!(#[realm(Math.ceil, this = ignored)] export crate::object::global_this::builtin_thunks::math_ceil_thunk, 1; with_name("ceil"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "cbrt",
        crate::fn_info!(#[realm(Math.cbrt, this = ignored)] export crate::object::global_this::builtin_thunks::math_cbrt_thunk, 1; with_name("cbrt"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "expm1",
        crate::fn_info!(#[realm(Math.expm1, this = ignored)] export crate::object::global_this::builtin_thunks::math_expm1_thunk, 1; with_name("expm1"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "clz32",
        crate::fn_info!(#[realm(Math.clz32, this = ignored)] export crate::object::global_this::builtin_thunks::math_clz32_thunk, 1; with_name("clz32"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "cos",
        crate::fn_info!(#[realm(Math.cos, this = ignored)] export crate::object::global_this::builtin_thunks::math_cos_thunk, 1; with_name("cos"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "cosh",
        crate::fn_info!(#[realm(Math.cosh, this = ignored)] export crate::object::global_this::builtin_thunks::math_cosh_thunk, 1; with_name("cosh"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "exp",
        crate::fn_info!(#[realm(Math.exp, this = ignored)] export crate::object::global_this::builtin_thunks::math_exp_thunk, 1; with_name("exp"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "floor",
        crate::fn_info!(#[realm(Math.floor, this = ignored)] export crate::object::global_this::builtin_thunks::math_floor_thunk, 1; with_name("floor"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "fround",
        crate::fn_info!(#[realm(Math.fround, this = ignored)] export crate::object::global_this::builtin_thunks::math_fround_thunk, 1; with_name("fround"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "hypot",
        crate::fn_info!(#[realm(Math.hypot, this = ignored)] export crate::object::global_this::builtin_thunks::math_hypot_thunk, 1; with_name("hypot"), with_length(2), with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
        2,
    ),
    Member::method(
        "imul",
        crate::fn_info!(#[realm(Math.imul, this = ignored)] export crate::object::global_this::builtin_thunks::math_imul_thunk, 2; with_name("imul"), with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
        2,
    ),
    Member::method(
        "log",
        crate::fn_info!(#[realm(Math.log, this = ignored)] export crate::object::global_this::builtin_thunks::math_log_thunk, 1; with_name("log"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "log1p",
        crate::fn_info!(#[realm(Math.log1p, this = ignored)] export crate::object::global_this::builtin_thunks::math_log1p_thunk, 1; with_name("log1p"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "log2",
        crate::fn_info!(#[realm(Math.log2, this = ignored)] export crate::object::global_this::builtin_thunks::math_log2_thunk, 1; with_name("log2"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "log10",
        crate::fn_info!(#[realm(Math.log10, this = ignored)] export crate::object::global_this::builtin_thunks::math_log10_thunk, 1; with_name("log10"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "max",
        crate::fn_info!(#[realm(Math.max, this = ignored)] export native_args crate::object::global_this::builtin_thunks::math_max_thunk, 0; with_name("max"), with_length(2), with_flags(crate::closure::FN_BUILTIN)),
        2,
    ),
    Member::method(
        "min",
        crate::fn_info!(#[realm(Math.min, this = ignored)] export native_args crate::object::global_this::builtin_thunks::math_min_thunk, 0; with_name("min"), with_length(2), with_flags(crate::closure::FN_BUILTIN)),
        2,
    ),
    Member::method(
        "pow",
        crate::fn_info!(#[realm(Math.pow, this = ignored)] export crate::object::global_this::builtin_thunks::math_pow_thunk, 2; with_name("pow"), with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
        2,
    ),
    Member::method(
        "random",
        crate::fn_info!(#[realm(Math.random, this = ignored)] export crate::object::global_this::builtin_thunks::math_random_thunk, 0; with_name("random"), with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    ),
    Member::method(
        "round",
        crate::fn_info!(#[realm(Math.round, this = ignored)] export crate::object::global_this::builtin_thunks::math_round_thunk, 1; with_name("round"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "sign",
        crate::fn_info!(#[realm(Math.sign, this = ignored)] export crate::object::global_this::builtin_thunks::math_sign_thunk, 1; with_name("sign"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "sin",
        crate::fn_info!(#[realm(Math.sin, this = ignored)] export crate::object::global_this::builtin_thunks::math_sin_thunk, 1; with_name("sin"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "sinh",
        crate::fn_info!(#[realm(Math.sinh, this = ignored)] export crate::object::global_this::builtin_thunks::math_sinh_thunk, 1; with_name("sinh"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "sqrt",
        crate::fn_info!(#[realm(Math.sqrt, this = ignored)] export crate::object::global_this::builtin_thunks::math_sqrt_thunk, 1; with_name("sqrt"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "tan",
        crate::fn_info!(#[realm(Math.tan, this = ignored)] export crate::object::global_this::builtin_thunks::math_tan_thunk, 1; with_name("tan"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "tanh",
        crate::fn_info!(#[realm(Math.tanh, this = ignored)] export crate::object::global_this::builtin_thunks::math_tanh_thunk, 1; with_name("tanh"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::method(
        "trunc",
        crate::fn_info!(#[realm(Math.trunc, this = ignored)] export crate::object::global_this::builtin_thunks::math_trunc_thunk, 1; with_name("trunc"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::constant("E", std::f64::consts::E),
    Member::constant("LN10", std::f64::consts::LN_10),
    Member::constant("LN2", std::f64::consts::LN_2),
    Member::constant("LOG10E", std::f64::consts::LOG10_E),
    Member::constant("LOG2E", std::f64::consts::LOG2_E),
    Member::constant("PI", std::f64::consts::PI),
    Member::constant("SQRT1_2", std::f64::consts::FRAC_1_SQRT_2),
    Member::constant("SQRT2", std::f64::consts::SQRT_2),
    Member::method(
        "f16round",
        crate::fn_info!(#[realm(Math.f16round, this = ignored)] export crate::object::global_this::builtin_thunks::math_f16round_thunk, 1; with_name("f16round"), with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    ),
    Member::tag("Math"),
];
crate::realm_decl! { Math, provider = namespace(MEMBERS); }
#[cold]
#[inline(never)]
pub(crate) fn create_math_namespace() -> *mut ObjectHeader {
    builtin_namespace::create(MEMBERS)
}
