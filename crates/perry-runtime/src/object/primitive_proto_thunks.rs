//! Primitive wrapper prototype-method thunks.
//!
//! These methods are observable as function values
//! (`Number.prototype.valueOf.call(x)`, `Symbol.prototype.toString.call(x)`)
//! and must brand-check their `this` receiver instead of falling through to
//! Object defaults.

use super::*;

const CLASS_ID_BOXED_NUMBER: u32 = 0xFFFF_00D0;
const CLASS_ID_BOXED_STRING: u32 = 0xFFFF_00D1;
const CLASS_ID_BOXED_BOOLEAN: u32 = 0xFFFF_00D2;
const CLASS_ID_BOXED_BIGINT: u32 = 0xFFFF_00D3;
const CLASS_ID_BOXED_SYMBOL: u32 = 0xFFFF_00D4;

pub(super) fn install_primitive_proto_methods(
    builtin_name: &str,
    proto_obj: *mut ObjectHeader,
) -> bool {
    use super::global_this::install_proto_method as ipm;

    match builtin_name {
        "Number" => {
            ipm(
                proto_obj,
                "toExponential",
                crate::fn_info!(#[realm(Number.prototype.toExponential)] export crate::object::primitive_proto_thunks::number_proto_to_exponential_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            ipm(
                proto_obj,
                "toFixed",
                crate::fn_info!(#[realm(Number.prototype.toFixed)] export crate::object::primitive_proto_thunks::number_proto_to_fixed_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            // `.length` is 0 (both params are optional), but the thunk needs
            // `(locales, options)` to reach it — install it rest-based like
            // `BigInt.prototype.toLocaleString` below, so the fixed call arity
            // stays 0 while the arguments still arrive in `rest` (#9414).
            super::global_this::install_proto_method_rest_with_length(
                proto_obj,
                "toLocaleString",
                crate::fn_info!(#[realm(Number.prototype.toLocaleString)] export crate::object::primitive_proto_thunks::number_proto_to_locale_string_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            ipm(
                proto_obj,
                "toPrecision",
                crate::fn_info!(#[realm(Number.prototype.toPrecision)] export crate::object::primitive_proto_thunks::number_proto_to_precision_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            ipm(
                proto_obj,
                "toString",
                crate::fn_info!(#[realm(Number.prototype.toString, effects = { coerce(arg(0), ToPrimitive); returns(prim(str)) })] export crate::object::primitive_proto_thunks::number_proto_to_string_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            ipm(
                proto_obj,
                "valueOf",
                crate::fn_info!(#[realm(Number.prototype.valueOf, effects = { returns(prim(num)) })] export crate::object::primitive_proto_thunks::number_proto_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
        }
        "Boolean" => {
            ipm(
                proto_obj,
                "toString",
                crate::fn_info!(#[realm(Boolean.prototype.toString, effects = { returns(prim(str)) })] export crate::object::primitive_proto_thunks::boolean_proto_to_string_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            ipm(
                proto_obj,
                "valueOf",
                crate::fn_info!(#[realm(Boolean.prototype.valueOf, effects = { returns(prim(bool)) })] export crate::object::primitive_proto_thunks::boolean_proto_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
        }
        "Symbol" => {
            ipm(
                proto_obj,
                "toString",
                crate::fn_info!(#[realm(Symbol.prototype.toString, effects = { throws(fresh(TypeError.prototype)); returns(prim(str)) })] export crate::object::primitive_proto_thunks::symbol_proto_to_string_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            ipm(
                proto_obj,
                "valueOf",
                crate::fn_info!(#[realm(Symbol.prototype.valueOf, effects = { throws(fresh(TypeError.prototype)); returns(prim(symbol)) })] export crate::object::primitive_proto_thunks::symbol_proto_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            let getter = crate::closure::js_closure_alloc(
                crate::fn_info!(#[realm("Symbol.prototype.description.<get>", effects = { returns(prim(str | undefined)) })] export crate::object::primitive_proto_thunks::symbol_proto_description_getter_thunk, 0; with_name("get description"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            if !getter.is_null() {
                unsafe {
                    super::object_ops::install_builtin_getter(
                        proto_obj,
                        "description",
                        crate::value::js_nanbox_pointer(getter as i64).to_bits(),
                    );
                }
            }
            super::global_this::set_intrinsic_to_string_tag(proto_obj, "Symbol");
            let to_primitive = crate::closure::js_closure_alloc(
                crate::fn_info!(#[realm("Symbol.prototype[\"@@toPrimitive\"]", effects = { returns(prim(symbol)) })] export crate::object::primitive_proto_thunks::symbol_proto_to_primitive_thunk, 1; with_name("[Symbol.toPrimitive]"), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)),
                0,
            );
            if !to_primitive.is_null() {
                super::global_this::install_builtin_well_known_symbol_value(
                    proto_obj,
                    "toPrimitive",
                    crate::value::js_nanbox_pointer(to_primitive as i64),
                    super::PropertyAttrs::new(false, false, true),
                );
            }
        }
        "BigInt" => {
            super::global_this::set_intrinsic_to_string_tag(proto_obj, builtin_name);
            let to_string = ipm(
                proto_obj,
                "toString",
                crate::fn_info!(#[realm(BigInt.prototype.toString, spec = {length = 0}, effects = { coerce(arg(0), ToPrimitive); throws(fresh(TypeError.prototype) | fresh(RangeError.prototype)); returns(prim(str)) }, emit = metadata(realm_bigint_to_string_public))] export crate::object::primitive_proto_thunks::bigint_proto_to_string_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
                1,
            );
            // The optional radix does not contribute to the observable
            // function length, but the native thunk still needs one ABI slot
            // so a missing argument arrives as undefined rather than garbage.
            super::native_module::set_builtin_closure_length(
                crate::value::js_nanbox_get_pointer(to_string) as usize,
                realm_bigint_to_string_public!(length),
            );
            ipm(
                proto_obj,
                "valueOf",
                crate::fn_info!(#[realm(BigInt.prototype.valueOf, effects = { throws(fresh(TypeError.prototype)); returns(prim(bigint)) })] export crate::object::primitive_proto_thunks::bigint_proto_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            // `.length` is 0 despite the optional `(locales?, options?)`
            // params (both are optional, so neither counts per the built-in
            // function `.length` rule) — installed rest-based like
            // `Date.prototype.toLocaleString` so the fixed call arity stays 0
            // while `locales`/`options` still arrive via `rest`.
            super::global_this::install_proto_method_rest_with_length(
                proto_obj,
                "toLocaleString",
                crate::fn_info!(#[realm(BigInt.prototype.toLocaleString)] export crate::object::primitive_proto_thunks::bigint_proto_to_locale_string_thunk, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
        }
        _ => return false,
    }
    true
}

pub(crate) fn primitive_proto_method_value(builtin_name: &str, method_name: &str) -> Option<f64> {
    let (info, arity) = match (builtin_name, method_name) {
        ("Number", "toExponential") => (
            crate::fn_info!(number_proto_to_exponential_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        ("Number", "toFixed") => (
            crate::fn_info!(number_proto_to_fixed_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        // #9414: rest-based (see `install_primitive_proto_methods`), so the
        // reified `Number.prototype.toLocaleString` function value must be
        // registered the same way or its `(locales, options)` never arrive.
        ("Number", "toLocaleString") => (
            crate::fn_info!(number_proto_to_locale_string_thunk, 1; with_declared(0), with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        ),
        ("Number", "toPrecision") => (
            crate::fn_info!(number_proto_to_precision_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        ("Number", "toString") => (
            crate::fn_info!(number_proto_to_string_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        ("Number", "valueOf") => (
            crate::fn_info!(number_proto_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        ),
        ("Boolean", "toString") => (
            crate::fn_info!(boolean_proto_to_string_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        ),
        ("Boolean", "valueOf") => (
            crate::fn_info!(boolean_proto_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        ),
        ("Symbol", "toString") => (
            crate::fn_info!(symbol_proto_to_string_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        ),
        ("Symbol", "valueOf") => (
            crate::fn_info!(symbol_proto_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        ),
        ("BigInt", "toString") => (
            crate::fn_info!(bigint_proto_to_string_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
            1,
        ),
        ("BigInt", "valueOf") => (
            crate::fn_info!(bigint_proto_value_of_thunk, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        ),
        _ => return None,
    };
    let value = primitive_proto_method_closure_value(method_name, info, arity);
    if builtin_name == "BigInt" && method_name == "toString" {
        super::native_module::set_builtin_closure_length(
            crate::value::js_nanbox_get_pointer(value) as usize,
            0,
        );
    }
    Some(value)
}

fn primitive_proto_method_closure_value(
    method_name: &str,
    info: *const crate::closure::JsFunctionInfo,
    arity: u32,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 0);
    if closure.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    super::native_module::set_bound_native_closure_name(closure, method_name);
    super::native_module::set_builtin_closure_length(closure as usize, arity);
    super::native_module::set_builtin_closure_non_constructable(closure as usize);
    super::set_builtin_property_attrs(
        closure as usize,
        "name".to_string(),
        super::PropertyAttrs::new(false, false, true),
    );
    super::set_builtin_property_attrs(
        closure as usize,
        "length".to_string(),
        super::PropertyAttrs::new(false, false, true),
    );
    crate::value::js_nanbox_pointer(closure as i64)
}

fn receiver_value(this: crate::closure::JsThis) -> f64 {
    f64::from_bits(this.bits())
}

/// ECMA-262 thisNumberValue / thisBooleanValue / thisSymbolValue /
/// thisBigIntValue / thisStringValue failure: a TypeError, with Node's
/// (V8's) text `<Type>.prototype.<method> requires that 'this' be a <Type>`
/// (`Symbol.prototype [ @@toPrimitive ] ...` for the symbol-keyed method).
fn throw_incompatible_receiver(proto: &str, method: &str) -> ! {
    let ty = proto.strip_suffix(".prototype").unwrap_or(proto);
    let sep = if method.starts_with('[') { " " } else { "." };
    let msg = format!("{proto}{sep}{method} requires that 'this' be a {ty}");
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

fn boxed_payload(receiver: f64, expected_class_id: u32) -> Option<f64> {
    let (class_id, payload) = crate::builtins::boxed_primitive_payload(receiver)?;
    (class_id == expected_class_id).then_some(payload)
}

fn number_receiver_or_throw(this: crate::closure::JsThis, method: &str) -> f64 {
    let receiver = receiver_value(this);
    if let Some(payload) = boxed_payload(receiver, CLASS_ID_BOXED_NUMBER) {
        return payload;
    }
    let jv = crate::value::JSValue::from_bits(receiver.to_bits());
    if jv.is_number() {
        return receiver;
    }
    // ECMA-262 21.1.3: `Number.prototype` is itself a Number object whose
    // [[NumberData]] is +0. A method invoked with `this === Number.prototype`
    // (e.g. `Number.prototype == 0` coercing via `valueOf`, or
    // `Number.prototype.toString()`) must therefore see +0, not throw an
    // incompatible-receiver TypeError (test262 prototype/S15.7.3.1_A3.js,
    // S15.7.4_A1.js).
    if receiver.to_bits() == super::global_this::builtin_prototype_value("Number").to_bits() {
        return 0.0;
    }
    throw_incompatible_receiver("Number.prototype", method)
}

fn boolean_receiver_or_throw(this: crate::closure::JsThis, method: &str) -> f64 {
    let receiver = receiver_value(this);
    if let Some(payload) = boxed_payload(receiver, CLASS_ID_BOXED_BOOLEAN) {
        return payload;
    }
    let jv = crate::value::JSValue::from_bits(receiver.to_bits());
    if jv.is_bool() {
        return receiver;
    }
    // ECMA-262 20.3.3: `Boolean.prototype` is itself a Boolean object whose
    // [[BooleanData]] is `false`. A method invoked with `this === Boolean.prototype`
    // (`Boolean.prototype.valueOf()`, or `Boolean.prototype == false` coercing via
    // valueOf) sees `false` rather than throwing (test262 prototype/valueOf/A1, S15.6.3.1_A1).
    if receiver.to_bits() == super::global_this::builtin_prototype_value("Boolean").to_bits() {
        return f64::from_bits(crate::value::TAG_FALSE);
    }
    throw_incompatible_receiver("Boolean.prototype", method)
}

fn symbol_receiver_or_throw(this: crate::closure::JsThis, method: &str) -> f64 {
    let receiver = receiver_value(this);
    if let Some(payload) = boxed_payload(receiver, CLASS_ID_BOXED_SYMBOL) {
        return payload;
    }
    if unsafe { crate::symbol::js_is_symbol(receiver) } != 0 {
        return receiver;
    }
    throw_incompatible_receiver("Symbol.prototype", method)
}

fn bigint_receiver_or_throw(this: crate::closure::JsThis, method: &str) -> f64 {
    let receiver = receiver_value(this);
    if let Some(payload) = boxed_payload(receiver, CLASS_ID_BOXED_BIGINT) {
        return payload;
    }
    if crate::value::JSValue::from_bits(receiver.to_bits()).is_bigint() {
        return receiver;
    }
    throw_incompatible_receiver("BigInt.prototype", method)
}

/// ECMA-262 `thisStringValue(value)`: accept a String primitive or a boxed
/// `String` object; throw `TypeError` for anything else, including `null`,
/// `undefined`, numbers, booleans, symbols, and plain objects.
fn string_receiver_or_throw(this: crate::closure::JsThis, method: &str) -> f64 {
    let receiver = receiver_value(this);
    let jv = crate::value::JSValue::from_bits(receiver.to_bits());
    // String primitive (heap or SSO inline).
    if jv.is_string() || jv.is_short_string() {
        return receiver;
    }
    // Boxed String wrapper (`new String("x")`): return the underlying string.
    if let Some(payload) = boxed_payload(receiver, CLASS_ID_BOXED_STRING) {
        return payload;
    }
    // `String.prototype` itself is a String exotic object with [[StringData]] = "".
    if receiver.to_bits() == super::global_this::builtin_prototype_value("String").to_bits() {
        let empty = crate::string::js_string_from_bytes(std::ptr::null(), 0);
        return f64::from_bits(crate::value::JSValue::string_ptr(empty).bits());
    }
    throw_incompatible_receiver("String.prototype", method)
}

fn string_value(ptr: *mut crate::string::StringHeader) -> f64 {
    f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
}

pub(super) extern "C" fn number_proto_value_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    number_receiver_or_throw(this, "valueOf")
}

pub(super) extern "C" fn number_proto_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    radix: f64,
) -> f64 {
    string_value(crate::value::js_jsvalue_to_string_radix(
        number_receiver_or_throw(this, "toString"),
        radix,
    ))
}

pub(super) extern "C" fn number_proto_to_fixed_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    decimals: f64,
) -> f64 {
    string_value(crate::string::js_number_to_fixed(
        number_receiver_or_throw(this, "toFixed"),
        decimals,
    ))
}

pub(super) extern "C" fn number_proto_to_precision_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    precision: f64,
) -> f64 {
    string_value(crate::string::js_number_to_precision(
        number_receiver_or_throw(this, "toPrecision"),
        precision,
    ))
}

pub(super) extern "C" fn number_proto_to_exponential_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    decimals: f64,
) -> f64 {
    string_value(crate::string::js_number_to_exponential(
        number_receiver_or_throw(this, "toExponential"),
        decimals,
    ))
}

/// `Number.prototype.toLocaleString(locales?, options?)` (#9414).
///
/// ECMA-402 defines this as "construct an `Intl.NumberFormat` with exactly
/// these arguments and FormatNumeric the receiver with it", so a call that
/// actually carries a locale or an options bag delegates to the real formatter.
/// Before this the thunk took NO arguments at all and always ran the
/// hand-rolled en-US grouping helper, which is why `(1234.5)
/// .toLocaleString("de-DE")` printed `1,234.5` and `{style:"percent"}` was
/// dropped on the floor.
///
/// The DEFAULT call keeps that helper. `(1234.5).toLocaleString()` never
/// reaches this thunk at all — codegen folds the zero-arg form to an inline
/// `js_number_to_locale_string` call — and the explicit
/// `toLocaleString(undefined, undefined)` spelling is the same request, so it
/// takes the same path rather than paying for a NumberFormat construction
/// (Intl builds a fresh instance per call; there is no formatter cache).
pub(super) extern "C" fn number_proto_to_locale_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    let n = number_receiver_or_throw(this, "toLocaleString");
    {
        let args = super::global_this::global_this_rest_array_values(rest);
        let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
        let locales = args.first().copied().unwrap_or(undef);
        let options = args.get(1).copied().unwrap_or(undef);
        let defaulted = crate::value::JSValue::from_bits(locales.to_bits()).is_undefined()
            && crate::value::JSValue::from_bits(options.to_bits()).is_undefined();
        // The ECMA-402 formatter is reached through the `intl-namespace`
        // install (see `crate::intl::hooked`); without it this keeps the
        // plain grouping helper, as a build without the feature does.
        if !defaulted {
            if let Some(s) = crate::intl::hooked::number_to_locale_string(n, locales, options) {
                return string_value(s);
            }
        }
    }
    string_value(crate::date::js_number_to_locale_string(n))
}

pub(super) extern "C" fn boolean_proto_value_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    boolean_receiver_or_throw(this, "valueOf")
}

pub(super) extern "C" fn boolean_proto_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let value = boolean_receiver_or_throw(this, "toString");
    let bytes = if crate::value::JSValue::from_bits(value.to_bits()).as_bool() {
        b"true".as_slice()
    } else {
        b"false".as_slice()
    };
    let s = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    string_value(s)
}

pub(super) extern "C" fn symbol_proto_value_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    symbol_receiver_or_throw(this, "valueOf")
}

pub(super) extern "C" fn symbol_proto_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let symbol = symbol_receiver_or_throw(this, "toString");
    let s =
        unsafe { crate::symbol::js_symbol_to_string(symbol) } as *mut crate::string::StringHeader;
    string_value(s)
}

/// `Symbol.prototype [ @@toPrimitive ] ( hint )` (ECMA-262 20.4.3.5): the hint
/// is not read.
pub(super) extern "C" fn symbol_proto_to_primitive_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _hint: f64,
) -> f64 {
    symbol_receiver_or_throw(this, "[ @@toPrimitive ]")
}

pub(super) extern "C" fn symbol_proto_description_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let symbol = symbol_receiver_or_throw(this, "description");
    unsafe { crate::symbol::js_symbol_description(symbol) }
}

pub(super) extern "C" fn bigint_proto_value_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    bigint_receiver_or_throw(this, "valueOf")
}

pub(super) extern "C" fn bigint_proto_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    radix: f64,
) -> f64 {
    string_value(crate::value::js_jsvalue_to_string_radix(
        bigint_receiver_or_throw(this, "toString"),
        radix,
    ))
}

pub(super) extern "C" fn bigint_proto_to_locale_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    let value = bigint_receiver_or_throw(this, "toLocaleString");
    let args = super::global_this::global_this_rest_array_values(rest);
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let _locales = args.first().copied().unwrap_or(undef);
    let _options = args.get(1).copied().unwrap_or(undef);
    if let Some(s) = crate::intl::hooked::bigint_to_locale_string(value, _locales, _options) {
        return string_value(s);
    }
    // Binary size: this thunk is the ONLY retainer of the ECMA-402
    // number-formatting machinery in a program that never mentions
    // `toLocale*` (measured with `-why_live`: everything reachable under
    // `intl::number_format*` hangs off this one call). The compiler turns
    // `intl-namespace` on for any source containing the substring `toLocale`
    // — including inside a string literal, so `x["toLocaleString"]()` and
    // `x[m]()` with `m = "toLocaleString"` are both covered — so reaching
    // this arm means the program cannot name the method, and cannot have
    // supplied `locales`/`options` either. ECMA-262 leaves the result
    // implementation-defined when ECMA-402 is absent, so render plain
    // decimal digits.
    string_value(crate::value::js_jsvalue_to_string_radix(value, 10.0))
}

/// `String.prototype.toString()` — brand-checked: returns the underlying string
/// primitive for String primitives and boxed `String` objects; throws a
/// `TypeError` for any other receiver.
pub(super) extern "C" fn string_proto_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    string_receiver_or_throw(this, "toString")
}

/// `String.prototype.valueOf()` — brand-checked, identical semantics to
/// `toString()`: returns the [[StringData]] of the receiver.
pub(super) extern "C" fn string_proto_value_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    string_receiver_or_throw(this, "valueOf")
}
