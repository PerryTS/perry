//! Realm-owned language intrinsics using current declaration facts and bodies.
use super::host_core_intrinsics::{
    completion, define_data, factory_function, get_prototype_from_constructor, protected,
};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
    object::{
        global_this_tables::{self, BuiltinConstructorIdentity as Identity},
        host_objects::HostObjectResult,
    },
    value::JSValue,
};

mod kinds;
pub(crate) use kinds::{BIGINT_FAMILY, BOOLEAN_FAMILY};

type Spec = (&'static str, &'static JsFunctionInfo, u32);
const METHOD: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
fn boxed<T>(pointer: *const T) -> f64 {
    crate::value::js_nanbox_pointer(pointer as i64)
}
fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ) as i64)
}
fn fail(message: &[u8]) -> ! {
    crate::object::throw_object_type_error(message)
}
fn is_object(value: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(value)
        || crate::object::class_ref_id(value).is_some()
}
fn invoke(function: f64, receiver: f64, args: &[f64]) -> f64 {
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    crate::object::host_global::call_function(function, receiver, args)
}
fn get(target: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(text(name));
    crate::proxy::js_reflect_get_with_explicit_receiver(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        target.get_nanbox_f64(),
    )
}

/// Same method-selection algorithm as main, with the real native callee entry.
pub(crate) unsafe fn ordinary_to_primitive(value: f64, string_first: bool) -> f64 {
    crate::value::to_string_primitive::ordinary_to_primitive_with_invoker(
        value,
        string_first,
        |method, receiver| invoke(method, receiver, &[]),
    )
}
pub(crate) fn to_primitive(value: f64, hint: &str) -> f64 {
    if !is_object(value) {
        return value;
    }
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_nanbox_f64(boxed(crate::symbol::well_known_symbol("toPrimitive")));
    let method = scope.root_nanbox_f64(crate::proxy::js_reflect_get_with_explicit_receiver(
        value.get_nanbox_f64(),
        key.get_nanbox_f64(),
        value.get_nanbox_f64(),
    ));
    if !matches!(
        method.get_nanbox_u64(),
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
    ) {
        if !crate::collection_iter::is_callable(method.get_nanbox_f64()) {
            fail(b"Symbol.toPrimitive is not callable");
        }
        let hint = scope.root_nanbox_f64(text(hint));
        let result = invoke(
            method.get_nanbox_f64(),
            value.get_nanbox_f64(),
            &[hint.get_nanbox_f64()],
        );
        if !crate::value::to_string_primitive::is_primitive_value(result) {
            fail(b"Cannot convert object to primitive value");
        }
        return result;
    }
    unsafe { ordinary_to_primitive(value.get_nanbox_f64(), hint == "string") }
}
pub(crate) fn to_number(value: f64, allow_bigint: bool) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let primitive = scope.root_nanbox_f64(to_primitive(value.get_nanbox_f64(), "number"));
    if !allow_bigint && JSValue::from_bits(primitive.get_nanbox_u64()).is_bigint() {
        fail(b"Cannot convert a BigInt value to a number");
    }
    if unsafe { crate::symbol::js_is_symbol(primitive.get_nanbox_f64()) } != 0 {
        fail(b"Cannot convert a Symbol value to a number");
    }
    crate::builtins::js_number_coerce(primitive.get_nanbox_f64())
}
fn to_string(value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let primitive = scope.root_nanbox_f64(to_primitive(value.get_nanbox_f64(), "string"));
    crate::builtins::reject_symbol_to_string(primitive.get_nanbox_f64());
    crate::value::js_nanbox_string(
        crate::builtins::js_string_coerce(primitive.get_nanbox_f64()) as i64,
    )
}
fn ordinary(parent: u64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let parent = scope.root_nanbox_u64(parent);
    let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    object.with_mut_ptr(|raw: *mut crate::ObjectHeader| {
        crate::object::prototype_chain::object_set_static_prototype(
            raw as usize,
            parent.get_nanbox_u64(),
        )
    });
    object.with_mut_ptr(|raw: *mut crate::ObjectHeader| boxed(raw))
}
fn method(target: u64, prototype: u64, spec: Spec) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let prototype = scope.root_nanbox_u64(prototype);
    let value = scope.root_nanbox_f64(factory_function(
        spec.0,
        spec.1,
        spec.2,
        false,
        prototype.get_nanbox_u64(),
    ));
    define_data(
        target.get_nanbox_u64(),
        spec.0,
        value.get_nanbox_u64(),
        true,
        false,
        true,
    );
    value.get_nanbox_f64()
}
fn symbol_data(target: u64, name: &str, value: u64, writable: bool) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let value = scope.root_nanbox_u64(value);
    let symbol = scope.root_nanbox_f64(boxed(crate::symbol::well_known_symbol(name)));
    let descriptor = scope.root_nanbox_f64(ordinary(crate::value::TAG_NULL));
    define_data(
        descriptor.get_nanbox_u64(),
        "value",
        value.get_nanbox_u64(),
        true,
        true,
        true,
    );
    for (key, enabled) in [
        ("writable", writable),
        ("enumerable", false),
        ("configurable", true),
    ] {
        define_data(
            descriptor.get_nanbox_u64(),
            key,
            if enabled {
                crate::value::TAG_TRUE
            } else {
                crate::value::TAG_FALSE
            },
            true,
            true,
            true,
        );
    }
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        symbol.get_nanbox_f64(),
        descriptor.get_nanbox_f64(),
    );
}
pub(crate) fn is_constructor_identity(identity: Identity) -> bool {
    matches!(
        identity,
        Identity::Number | Identity::Date | Identity::Proxy | Identity::Boolean | Identity::WeakRef
    )
}
pub(crate) fn is_callable_identity(identity: Identity) -> bool {
    is_constructor_identity(identity) || matches!(identity, Identity::Symbol | Identity::BigInt)
}

extern "C" fn number_call(
    _closure: *const ClosureHeader,
    _this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    if len == 0 {
        return 0.0;
    }
    assert!(!args.is_null());
    let value = unsafe { *args };
    if !crate::gc::host_active() {
        return if value.to_bits() == crate::value::TAG_UNDEFINED {
            0.0
        } else {
            crate::builtins::js_number_coerce(value)
        };
    }
    to_number(value, true)
}
extern "C" fn symbol_call(_closure: *const ClosureHeader, _this: JsThis, description: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let description = scope.root_nanbox_f64(description);
    if crate::gc::host_active() && description.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
        description.set_nanbox_f64(to_string(description.get_nanbox_f64()));
    }
    unsafe { crate::symbol::js_symbol_new(description.get_nanbox_f64()) }
}
extern "C" fn date_call(_closure: *const ClosureHeader, _this: JsThis, _ignored: f64) -> f64 {
    crate::value::js_nanbox_string(crate::date::js_date_to_string(crate::date::js_date_now()) as i64)
}
extern "C" fn proxy_call(_closure: *const ClosureHeader, _this: JsThis) -> f64 {
    fail(b"Constructor Proxy requires 'new'")
}
pub(crate) const fn proxy_call_info() -> *const JsFunctionInfo {
    crate::fn_info!(proxy_call, 0; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
}
pub(crate) const fn number_call_info() -> *const JsFunctionInfo {
    crate::fn_info!(native_args number_call, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
}
pub(crate) const fn symbol_call_info() -> *const JsFunctionInfo {
    crate::fn_info!(symbol_call, 1; with_declared(0), with_flags(METHOD))
}
pub(crate) const fn date_call_info() -> *const JsFunctionInfo {
    crate::fn_info!(date_call, 1; with_declared(7), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
}

pub(crate) unsafe fn construct_direct(function: f64, args: &[f64], new_target: f64) -> Option<f64> {
    let identity = global_this_tables::constructor_identity(function)?;
    if !is_constructor_identity(identity) {
        return None;
    }
    if matches!(identity, Identity::Boolean | Identity::WeakRef) {
        return kinds::construct(identity, new_target, args);
    }
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(new_target);
    let args = scope.root_nanbox_f64_slice(args);
    if identity == Identity::Proxy {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        return Some(crate::proxy::js_proxy_new(
            args.first().map_or(undefined, |arg| arg.get_nanbox_f64()),
            args.get(1).map_or(undefined, |arg| arg.get_nanbox_f64()),
        ));
    }
    if identity == Identity::Number {
        let number = if args.is_empty() {
            0.0
        } else {
            to_number(args[0].get_nanbox_f64(), true)
        };
        let prototype =
            scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 29));
        return Some(crate::builtins::native_number_object(
            number,
            prototype.get_nanbox_f64(),
        ));
    }
    let date = if args.is_empty() {
        crate::date::js_date_new()
    } else if args.len() == 1 {
        let value = args[0].get_nanbox_f64();
        if crate::date::is_date_value(value) {
            crate::date::js_date_new_from_timestamp(crate::date::date_cell_timestamp(value))
        } else {
            let primitive = scope.root_nanbox_f64(to_primitive(value, "default"));
            crate::date::js_date_new_from_value(primitive.get_nanbox_f64())
        }
    } else {
        let mut values = [0.0; 7];
        values[2] = 1.0;
        for (index, arg) in args.iter().take(7).enumerate() {
            values[index] = to_number(arg.get_nanbox_f64(), false);
        }
        crate::date::js_date_new_local_components(
            values[0], values[1], values[2], values[3], values[4], values[5], values[6],
        )
    };
    let date = scope.root_nanbox_f64(date);
    let prototype =
        scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 3));
    crate::object::prototype_chain::object_set_static_prototype(
        (date.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
        prototype.get_nanbox_u64(),
    );
    Some(date.get_nanbox_f64())
}

extern "C" fn symbol_description(closure: *const ClosureHeader, this: JsThis) -> f64 {
    let value = crate::object::primitive_proto_thunks::symbol_proto_value_of_thunk(closure, this);
    unsafe { crate::symbol::js_symbol_description(value) }
}
extern "C" fn symbol_to_primitive(closure: *const ClosureHeader, this: JsThis, _hint: f64) -> f64 {
    crate::object::primitive_proto_thunks::symbol_proto_value_of_thunk(closure, this)
}
extern "C" fn symbol_for(_closure: *const ClosureHeader, _this: JsThis, key: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(to_string(key));
    unsafe { crate::symbol::js_symbol_for(key.get_nanbox_f64()) }
}
extern "C" fn number_parse_float(_closure: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(to_string(value));
    crate::builtins::js_parse_float(JSValue::from_bits(value.get_nanbox_u64()).as_string_ptr())
}
extern "C" fn number_parse_int(
    _closure: *const ClosureHeader,
    _this: JsThis,
    value: f64,
    radix: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let radix = scope.root_nanbox_f64(radix);
    let string = scope.root_nanbox_f64(to_string(value.get_nanbox_f64()));
    let radix = to_number(radix.get_nanbox_f64(), false);
    crate::builtins::js_parse_int(
        JSValue::from_bits(string.get_nanbox_u64()).as_string_ptr(),
        radix,
    )
}
extern "C" fn date_parse(_closure: *const ClosureHeader, _this: JsThis, value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(to_string(value));
    crate::date::js_date_parse(JSValue::from_bits(value.get_nanbox_u64()).as_string_ptr())
}
extern "C" fn date_utc(
    _closure: *const ClosureHeader,
    _this: JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    assert!(len == 0 || !args.is_null());
    let scope = RuntimeHandleScope::new();
    let input = if len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(args, len) }
    };
    let roots = scope.root_nanbox_f64_slice(input);
    let values: Vec<_> = roots
        .iter()
        .take(7)
        .map(|arg| to_number(arg.get_nanbox_f64(), false))
        .collect();
    crate::date::js_date_utc(values.as_ptr(), values.len() as i32)
}
macro_rules! date_formatter {
    ($name:ident, $formatter:path) => {
        extern "C" fn $name(_closure: *const ClosureHeader, this: JsThis) -> f64 {
            let value = this.as_f64();
            if !crate::date::is_date_value(value) {
                fail(b"this is not a Date object.");
            }
            crate::value::js_nanbox_string($formatter(value) as i64)
        }
    };
}
date_formatter!(date_to_string, crate::date::js_date_to_string);
date_formatter!(date_to_date_string, crate::date::js_date_to_date_string);
date_formatter!(date_to_time_string, crate::date::js_date_to_time_string);

pub(crate) fn date_json(this: f64) -> f64 {
    if matches!(
        this.to_bits(),
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
    ) {
        fail(b"Cannot convert undefined or null to object");
    }
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let object = scope.root_nanbox_f64(crate::object::js_object_coerce(this.get_nanbox_f64()));
    let primitive = scope.root_nanbox_f64(to_primitive(object.get_nanbox_f64(), "number"));
    let value = JSValue::from_bits(primitive.get_nanbox_u64());
    if value.is_number() && !primitive.get_nanbox_f64().is_finite() {
        return f64::from_bits(crate::value::TAG_NULL);
    }
    let method = scope.root_nanbox_f64(get(object.get_nanbox_f64(), "toISOString"));
    invoke(method.get_nanbox_f64(), object.get_nanbox_f64(), &[])
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_language_prototype_new_v1(
    kind: u32,
    object_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(crate::gc::host_active());
        if kind == 3 {
            return crate::builtins::native_number_object(0.0, f64::from_bits(object_proto));
        }
        if let Some(prototype) = kinds::prototype_new(kind, object_proto) {
            return prototype;
        }
        assert!(matches!(kind, 1 | 2), "unknown language prototype");
        ordinary(object_proto)
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_language_intrinsic_new_v1(
    kind: u32,
    object_proto: u64,
    function_proto: u64,
    intrinsic_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let object_proto = scope.root_nanbox_u64(object_proto);
        let function_proto = scope.root_nanbox_u64(function_proto);
        let intrinsic_proto = scope.root_nanbox_u64(intrinsic_proto);
        if kind == 4 {
            return super::host_string_intrinsics::constructor_new(
                function_proto.get_nanbox_u64(),
                intrinsic_proto.get_nanbox_u64(),
            );
        }
        if kind == 0 {
            let math = scope.root_nanbox_f64(ordinary(object_proto.get_nanbox_u64()));
            for spec in math_specs() {
                method(math.get_nanbox_u64(), function_proto.get_nanbox_u64(), spec);
            }
            for (name, value) in [
                ("E", std::f64::consts::E),
                ("LN10", std::f64::consts::LN_10),
                ("LN2", std::f64::consts::LN_2),
                ("LOG10E", std::f64::consts::LOG10_E),
                ("LOG2E", std::f64::consts::LOG2_E),
                ("PI", std::f64::consts::PI),
                ("SQRT1_2", std::f64::consts::FRAC_1_SQRT_2),
                ("SQRT2", std::f64::consts::SQRT_2),
            ] {
                define_data(
                    math.get_nanbox_u64(),
                    name,
                    value.to_bits(),
                    false,
                    false,
                    false,
                );
            }
            let tag = scope.root_nanbox_f64(text("Math"));
            symbol_data(
                math.get_nanbox_u64(),
                "toStringTag",
                tag.get_nanbox_u64(),
                false,
            );
            return math.get_nanbox_f64();
        }
        let identity = match kind {
            1 => Identity::Symbol,
            2 => Identity::Date,
            3 => Identity::Number,
            5 => Identity::Proxy,
            _ => {
                kinds::identity(kind).unwrap_or_else(|| fail(b"Unknown native language intrinsic"))
            }
        };
        let constructor = scope.root_nanbox_f64(boxed(
            global_this_tables::alloc_builtin_constructor(identity),
        ));
        crate::closure::closure_set_static_prototype(
            (constructor.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
            function_proto.get_nanbox_u64(),
        );
        let name = scope.root_nanbox_f64(text(identity.name()));
        define_data(
            constructor.get_nanbox_u64(),
            "name",
            name.get_nanbox_u64(),
            false,
            false,
            true,
        );
        define_data(
            constructor.get_nanbox_u64(),
            "length",
            (match kind {
                1 => 0.0f64,
                2 => 7.0,
                5 => 2.0,
                _ => 1.0,
            })
            .to_bits(),
            false,
            false,
            true,
        );
        if kind != 5 {
            define_data(
                constructor.get_nanbox_u64(),
                "prototype",
                intrinsic_proto.get_nanbox_u64(),
                false,
                false,
                false,
            );
            define_data(
                intrinsic_proto.get_nanbox_u64(),
                "constructor",
                constructor.get_nanbox_u64(),
                true,
                false,
                true,
            );
        }
        match kind {
            5 => {
                method(
                    constructor.get_nanbox_u64(),
                    function_proto.get_nanbox_u64(),
                    (
                        "revocable",
                        unsafe {
                            &*crate::fn_info!(
                                super::builtin_thunks::proxy_revocable_thunk,
                                2; with_declared(2), with_flags(METHOD)
                            )
                        },
                        2,
                    ),
                );
            }
            1 => {
                for spec in symbol_specs() {
                    method(
                        intrinsic_proto.get_nanbox_u64(),
                        function_proto.get_nanbox_u64(),
                        spec,
                    );
                }
                method(
                    constructor.get_nanbox_u64(),
                    function_proto.get_nanbox_u64(),
                    (
                        "for",
                        unsafe { &*crate::fn_info!(symbol_for, 1; with_flags(METHOD)) },
                        1,
                    ),
                );
                method(
                    constructor.get_nanbox_u64(),
                    function_proto.get_nanbox_u64(),
                    (
                        "keyFor",
                        unsafe {
                            &*crate::fn_info!(super::bigint_promise::symbol_key_for_thunk, 1; with_flags(METHOD))
                        },
                        1,
                    ),
                );
                for name in [
                    "asyncIterator",
                    "hasInstance",
                    "isConcatSpreadable",
                    "iterator",
                    "match",
                    "matchAll",
                    "replace",
                    "search",
                    "species",
                    "split",
                    "toPrimitive",
                    "toStringTag",
                    "unscopables",
                    "dispose",
                    "asyncDispose",
                ] {
                    let symbol =
                        scope.root_nanbox_f64(boxed(crate::symbol::well_known_symbol(name)));
                    define_data(
                        constructor.get_nanbox_u64(),
                        name,
                        symbol.get_nanbox_u64(),
                        false,
                        false,
                        false,
                    );
                }
                let getter = scope.root_nanbox_f64(factory_function(
                    "get description",
                    unsafe { &*crate::fn_info!(symbol_description, 0; with_flags(METHOD)) },
                    0,
                    false,
                    function_proto.get_nanbox_u64(),
                ));
                let descriptor = scope.root_nanbox_f64(ordinary(crate::value::TAG_NULL));
                define_data(
                    descriptor.get_nanbox_u64(),
                    "get",
                    getter.get_nanbox_u64(),
                    true,
                    true,
                    true,
                );
                define_data(
                    descriptor.get_nanbox_u64(),
                    "enumerable",
                    crate::value::TAG_FALSE,
                    true,
                    true,
                    true,
                );
                define_data(
                    descriptor.get_nanbox_u64(),
                    "configurable",
                    crate::value::TAG_TRUE,
                    true,
                    true,
                    true,
                );
                let key = scope.root_nanbox_f64(text("description"));
                crate::object::js_object_define_property(
                    intrinsic_proto.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                    descriptor.get_nanbox_f64(),
                );
                let primitive = scope.root_nanbox_f64(factory_function(
                    "[Symbol.toPrimitive]",
                    unsafe { &*crate::fn_info!(symbol_to_primitive, 1; with_flags(METHOD)) },
                    1,
                    false,
                    function_proto.get_nanbox_u64(),
                ));
                symbol_data(
                    intrinsic_proto.get_nanbox_u64(),
                    "toPrimitive",
                    primitive.get_nanbox_u64(),
                    false,
                );
                let tag = scope.root_nanbox_f64(text("Symbol"));
                symbol_data(
                    intrinsic_proto.get_nanbox_u64(),
                    "toStringTag",
                    tag.get_nanbox_u64(),
                    false,
                );
            }
            2 => {
                for spec in date_specs() {
                    let value = scope.root_nanbox_f64(method(
                        intrinsic_proto.get_nanbox_u64(),
                        function_proto.get_nanbox_u64(),
                        spec,
                    ));
                    if spec.0 == "toUTCString" {
                        define_data(
                            intrinsic_proto.get_nanbox_u64(),
                            "toGMTString",
                            value.get_nanbox_u64(),
                            true,
                            false,
                            true,
                        );
                    }
                }
                for spec in date_statics() {
                    method(
                        constructor.get_nanbox_u64(),
                        function_proto.get_nanbox_u64(),
                        spec,
                    );
                }
                let info = crate::object::date_proto_thunks::native_to_primitive_info();
                let primitive = scope.root_nanbox_f64(factory_function(
                    "[Symbol.toPrimitive]",
                    info,
                    1,
                    false,
                    function_proto.get_nanbox_u64(),
                ));
                symbol_data(
                    intrinsic_proto.get_nanbox_u64(),
                    "toPrimitive",
                    primitive.get_nanbox_u64(),
                    false,
                );
            }
            3 => {
                for spec in number_statics() {
                    method(
                        constructor.get_nanbox_u64(),
                        function_proto.get_nanbox_u64(),
                        spec,
                    );
                }
                for spec in number_methods() {
                    method(
                        intrinsic_proto.get_nanbox_u64(),
                        function_proto.get_nanbox_u64(),
                        spec,
                    );
                }
                for (name, value) in [
                    ("NaN", f64::NAN),
                    ("POSITIVE_INFINITY", f64::INFINITY),
                    ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
                    ("MAX_VALUE", f64::MAX),
                    ("MIN_VALUE", f64::from_bits(1)),
                    ("EPSILON", f64::EPSILON),
                    ("MAX_SAFE_INTEGER", 9007199254740991.0),
                    ("MIN_SAFE_INTEGER", -9007199254740991.0),
                ] {
                    define_data(
                        constructor.get_nanbox_u64(),
                        name,
                        value.to_bits(),
                        false,
                        false,
                        false,
                    );
                }
            }
            _ => kinds::install(
                kind,
                constructor.get_nanbox_u64(),
                intrinsic_proto.get_nanbox_u64(),
                function_proto.get_nanbox_u64(),
            ),
        }
        constructor.get_nanbox_f64()
    }))
}

fn math_specs() -> [Spec; 36] {
    use super::builtin_thunks::*;
    [
        (
            "abs",
            unsafe { &*crate::fn_info!(math_abs_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "acos",
            unsafe { &*crate::fn_info!(math_acos_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "acosh",
            unsafe { &*crate::fn_info!(math_acosh_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "asin",
            unsafe { &*crate::fn_info!(math_asin_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "asinh",
            unsafe { &*crate::fn_info!(math_asinh_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "atan",
            unsafe { &*crate::fn_info!(math_atan_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "atanh",
            unsafe { &*crate::fn_info!(math_atanh_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "atan2",
            unsafe { &*crate::fn_info!(math_atan2_thunk, 2; with_flags(METHOD)) },
            2,
        ),
        (
            "ceil",
            unsafe { &*crate::fn_info!(math_ceil_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "cbrt",
            unsafe { &*crate::fn_info!(math_cbrt_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "expm1",
            unsafe { &*crate::fn_info!(math_expm1_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "clz32",
            unsafe { &*crate::fn_info!(math_clz32_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "cos",
            unsafe { &*crate::fn_info!(math_cos_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "cosh",
            unsafe { &*crate::fn_info!(math_cosh_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "exp",
            unsafe { &*crate::fn_info!(math_exp_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "floor",
            unsafe { &*crate::fn_info!(math_floor_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "fround",
            unsafe { &*crate::fn_info!(math_fround_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "hypot",
            unsafe { &*crate::fn_info!(math_hypot_thunk, 1; with_rest(0), with_flags(METHOD)) },
            2,
        ),
        (
            "imul",
            unsafe { &*crate::fn_info!(math_imul_thunk, 2; with_flags(METHOD)) },
            2,
        ),
        (
            "log",
            unsafe { &*crate::fn_info!(math_log_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "log1p",
            unsafe { &*crate::fn_info!(math_log1p_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "log2",
            unsafe { &*crate::fn_info!(math_log2_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "log10",
            unsafe { &*crate::fn_info!(math_log10_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "max",
            unsafe { &*crate::fn_info!(export native_args math_max_thunk, 0; with_flags(METHOD)) },
            2,
        ),
        (
            "min",
            unsafe { &*crate::fn_info!(export native_args math_min_thunk, 0; with_flags(METHOD)) },
            2,
        ),
        (
            "pow",
            unsafe { &*crate::fn_info!(math_pow_thunk, 2; with_flags(METHOD)) },
            2,
        ),
        (
            "random",
            unsafe { &*crate::fn_info!(math_random_thunk, 0; with_flags(METHOD)) },
            0,
        ),
        (
            "round",
            unsafe { &*crate::fn_info!(math_round_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "sign",
            unsafe { &*crate::fn_info!(math_sign_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "sin",
            unsafe { &*crate::fn_info!(math_sin_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "sinh",
            unsafe { &*crate::fn_info!(math_sinh_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "sqrt",
            unsafe { &*crate::fn_info!(math_sqrt_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "tan",
            unsafe { &*crate::fn_info!(math_tan_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "tanh",
            unsafe { &*crate::fn_info!(math_tanh_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "trunc",
            unsafe { &*crate::fn_info!(math_trunc_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "f16round",
            unsafe { &*crate::fn_info!(math_f16round_thunk, 1; with_flags(METHOD)) },
            1,
        ),
    ]
}

fn number_statics() -> [Spec; 6] {
    use super::bigint_promise::*;
    [
        (
            "isFinite",
            unsafe { &*crate::fn_info!(number_is_finite_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "isNaN",
            unsafe { &*crate::fn_info!(number_is_nan_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "isInteger",
            unsafe { &*crate::fn_info!(number_is_integer_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "isSafeInteger",
            unsafe { &*crate::fn_info!(number_is_safe_integer_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "parseFloat",
            unsafe { &*crate::fn_info!(number_parse_float, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "parseInt",
            unsafe { &*crate::fn_info!(number_parse_int, 2; with_flags(METHOD)) },
            2,
        ),
    ]
}

/// The standard global function properties other than parseInt/parseFloat
/// (those are the same objects as Number.parseInt/Number.parseFloat).
fn global_function_specs() -> [Spec; 8] {
    use super::builtin_thunks::*;
    [
        (
            "isNaN",
            unsafe { &*crate::fn_info!(global_this_is_nan_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "isFinite",
            unsafe { &*crate::fn_info!(global_this_is_finite_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "encodeURI",
            unsafe { &*crate::fn_info!(global_this_encode_uri_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "decodeURI",
            unsafe { &*crate::fn_info!(global_this_decode_uri_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "encodeURIComponent",
            unsafe {
                &*crate::fn_info!(global_this_encode_uri_component_thunk, 1; with_flags(METHOD))
            },
            1,
        ),
        (
            "decodeURIComponent",
            unsafe {
                &*crate::fn_info!(global_this_decode_uri_component_thunk, 1; with_flags(METHOD))
            },
            1,
        ),
        // Annex B.
        (
            "escape",
            unsafe { &*crate::fn_info!(global_this_escape_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "unescape",
            unsafe { &*crate::fn_info!(global_this_unescape_thunk, 1; with_flags(METHOD)) },
            1,
        ),
    ]
}

/// Install the realm's global function properties on the Window inner global
/// (writable, non-enumerable, configurable). `parseInt`/`parseFloat` are the
/// exact Number.parseInt/Number.parseFloat objects of the same realm.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_global_functions_install_v1(
    global: u64,
    function_proto: u64,
    number_constructor: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let global = scope.root_nanbox_u64(global);
        let function_proto = scope.root_nanbox_u64(function_proto);
        let number = scope.root_nanbox_u64(number_constructor);
        for spec in global_function_specs() {
            method(
                global.get_nanbox_u64(),
                function_proto.get_nanbox_u64(),
                spec,
            );
        }
        kinds::install_window_globals(global.get_nanbox_u64(), function_proto.get_nanbox_u64());
        for name in ["parseFloat", "parseInt"] {
            let value = scope.root_nanbox_f64(get(number.get_nanbox_f64(), name));
            assert!(
                crate::builtins::arithmetic::js_value_is_object(value.get_nanbox_f64()),
                "Number.{name} is missing"
            );
            define_data(
                global.get_nanbox_u64(),
                name,
                value.get_nanbox_u64(),
                true,
                false,
                true,
            );
        }
        undefined()
    }))
}

fn number_methods() -> [Spec; 6] {
    use crate::object::primitive_proto_thunks::*;
    [
        (
            "valueOf",
            unsafe { &*crate::fn_info!(number_proto_value_of_thunk, 0; with_flags(METHOD)) },
            0,
        ),
        (
            "toString",
            unsafe { &*crate::fn_info!(number_proto_to_string_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "toFixed",
            unsafe { &*crate::fn_info!(number_proto_to_fixed_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "toPrecision",
            unsafe { &*crate::fn_info!(number_proto_to_precision_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "toExponential",
            unsafe { &*crate::fn_info!(number_proto_to_exponential_thunk, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "toLocaleString",
            unsafe {
                &*crate::fn_info!(number_proto_to_locale_string_thunk, 1; with_rest(0), with_flags(METHOD))
            },
            0,
        ),
    ]
}

fn symbol_specs() -> [Spec; 2] {
    use crate::object::primitive_proto_thunks::*;
    [
        (
            "toString",
            unsafe { &*crate::fn_info!(symbol_proto_to_string_thunk, 0; with_flags(METHOD)) },
            0,
        ),
        (
            "valueOf",
            unsafe { &*crate::fn_info!(symbol_proto_value_of_thunk, 0; with_flags(METHOD)) },
            0,
        ),
    ]
}
fn date_statics() -> [Spec; 3] {
    [
        (
            "now",
            crate::object::date_proto_thunks::native_now_info(),
            0,
        ),
        (
            "parse",
            unsafe { &*crate::fn_info!(date_parse, 1; with_flags(METHOD)) },
            1,
        ),
        (
            "UTC",
            unsafe { &*crate::fn_info!(native_args date_utc, 7; with_flags(METHOD)) },
            7,
        ),
    ]
}
fn date_specs() -> impl Iterator<Item = Spec> {
    crate::object::date_proto_thunks::native_prototype_specs()
        .into_iter()
        .chain([
            (
                "toString",
                unsafe { &*crate::fn_info!(date_to_string, 0; with_flags(METHOD)) },
                0,
            ),
            (
                "toDateString",
                unsafe { &*crate::fn_info!(date_to_date_string, 0; with_flags(METHOD)) },
                0,
            ),
            (
                "toTimeString",
                unsafe { &*crate::fn_info!(date_to_time_string, 0; with_flags(METHOD)) },
                0,
            ),
        ])
}
pub(crate) fn is_intrinsic_code(code: *const u8) -> bool {
    math_specs()
        .into_iter()
        .chain(number_statics())
        .chain(number_methods())
        .chain(global_function_specs())
        .chain(symbol_specs())
        .chain(date_specs())
        .chain(date_statics())
        .chain(kinds::specs())
        .any(|(_, info, _)| info.code == code)
        || code == symbol_for as *const u8
        || code == super::bigint_promise::symbol_key_for_thunk as *const u8
        || code == symbol_description as *const u8
        || code == symbol_to_primitive as *const u8
        || code == super::builtin_thunks::proxy_revocable_thunk as *const u8
        || code == crate::object::date_proto_thunks::native_to_primitive_info().code
}
