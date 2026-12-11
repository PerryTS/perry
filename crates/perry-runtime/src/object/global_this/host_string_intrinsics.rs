//! Realm-owned String intrinsics over main's boxed payload and iterator layout.
use super::host_core_intrinsics::{
    completion, define_data, factory_function, get_prototype_from_constructor,
    intrinsic_default_prototype, protected,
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
use std::sync::atomic::{AtomicPtr, Ordering};

const STRING: u32 = 25;
const NUMBER: u32 = 29;
const STRING_ITERATOR: u32 = 26;
const METHOD: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
type CurrentIntrinsic = extern "C" fn(u32) -> HostObjectResult;
static CURRENT_INTRINSIC: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

fn fail(message: &[u8]) -> ! {
    crate::object::throw_object_type_error(message)
}
fn is_object(value: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(value)
        || crate::object::class_ref_id(value).is_some()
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
fn symbol(name: &str) -> f64 {
    boxed(crate::symbol::well_known_symbol(name))
}
fn invoke(function: f64, receiver: f64, args: &[f64]) -> f64 {
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    crate::object::host_global::call_function(function, receiver, args)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_current_string_intrinsic_install_v1(
    provider: CurrentIntrinsic,
) -> bool {
    let pointer = provider as *mut ();
    CURRENT_INTRINSIC
        .compare_exchange(
            std::ptr::null_mut(),
            pointer,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
        || CURRENT_INTRINSIC.load(Ordering::Acquire) == pointer
}
fn current(family: u32) -> f64 {
    let pointer = CURRENT_INTRINSIC.load(Ordering::Acquire);
    if pointer.is_null() {
        fail(b"Native current String realm provider is not installed");
    }
    let provider: CurrentIntrinsic = unsafe { std::mem::transmute(pointer) };
    let result = provider(family);
    assert_eq!(result.reserved, 0);
    match result.status {
        1 => crate::exception::throw_open(f64::from_bits(result.bits)),
        0 if is_object(f64::from_bits(result.bits)) => f64::from_bits(result.bits),
        0 => fail(b"String property access requires a live native realm"),
        _ => panic!("Invalid current String realm completion"),
    }
}
pub(crate) fn primitive_prototype(receiver: f64) -> Option<f64> {
    if !crate::gc::host_active() {
        return None;
    }
    let family = primitive_family(receiver)?;
    let scope = RuntimeHandleScope::new();
    let _receiver = scope.root_nanbox_f64(receiver);
    Some(current(family))
}
/// The family of the wrapper ToObject gives a String, Number, Boolean or
/// BigInt primitive; `None` for any other value.
fn primitive_family(value: f64) -> Option<u32> {
    if JSValue::from_bits(value.to_bits()).is_any_string() {
        return Some(STRING);
    }
    let bits = value.to_bits();
    let top = bits >> 48;
    if bits == crate::value::TAG_TRUE || bits == crate::value::TAG_FALSE {
        Some(super::host_language_intrinsics::BOOLEAN_FAMILY)
    } else if top == 0x7FFA {
        Some(super::host_language_intrinsics::BIGINT_FAMILY)
    } else if top == 0x7FFE || !(0x7FF9..=0x7FFF).contains(&top) {
        Some(NUMBER)
    } else {
        None
    }
}
/// [[Get]] with a Number, Boolean or BigInt primitive base (ECMA-262
/// GetValue: ToObject's wrapper inherits from the current realm's
/// Number/Boolean/BigInt prototype, and the primitive stays the receiver).
/// `(0.5).toString` and `true.valueOf` reached through a generic Get, e.g.
/// `Math.random().toString(36)`, resolve here.
pub(crate) fn primitive_value_get(target: f64, key: f64) -> Option<f64> {
    if !crate::gc::host_active() {
        return None;
    }
    let family = match primitive_family(target)? {
        STRING => return None,
        family => family,
    };
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let key =
        scope.root_nanbox_f64(unsafe { crate::object::js_to_property_key(key.get_nanbox_f64()) });
    let prototype = scope.root_nanbox_f64(current(family));
    Some(crate::proxy::js_reflect_get_with_explicit_receiver(
        prototype.get_nanbox_f64(),
        key.get_nanbox_f64(),
        target.get_nanbox_f64(),
    ))
}
/// Complete a primitive Get after own UTF16 indices and length were checked.
pub(crate) fn primitive_get_with_receiver(target: f64, key: f64, receiver: f64) -> Option<f64> {
    if !crate::gc::host_active() || !JSValue::from_bits(target.to_bits()).is_any_string() {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let _target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let receiver = scope.root_nanbox_f64(receiver);
    let prototype = scope.root_nanbox_f64(current(STRING));
    Some(crate::proxy::js_reflect_get_with_explicit_receiver(
        prototype.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    ))
}
pub(crate) fn primitive_symbol_get(receiver: f64, key: f64) -> Option<f64> {
    primitive_get_with_receiver(receiver, key, receiver)
}
pub(crate) unsafe fn try_call_key(
    receiver: f64,
    key: f64,
    args: *const f64,
    count: usize,
) -> Option<f64> {
    if !crate::gc::host_active() || !JSValue::from_bits(receiver.to_bits()).is_any_string() {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    let args = if count == 0 {
        &[]
    } else {
        assert!(!args.is_null());
        std::slice::from_raw_parts(args, count)
    };
    let args = scope.root_nanbox_f64_slice(args);
    let method = scope.root_nanbox_f64(crate::value::js_dyn_index_get(
        receiver.get_nanbox_f64(),
        key.get_nanbox_f64(),
    ));
    if !crate::collection_iter::is_callable(method.get_nanbox_f64()) {
        crate::closure::throw_not_callable();
    }
    let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    Some(invoke(
        method.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
        &args,
    ))
}
pub(crate) fn get_iterator(receiver: f64) -> Option<f64> {
    if !crate::gc::host_active() || !JSValue::from_bits(receiver.to_bits()).is_any_string() {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(symbol("iterator"));
    let method = scope.root_nanbox_f64(
        primitive_get_with_receiver(
            receiver.get_nanbox_f64(),
            key.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
        )
        .expect("String receiver"),
    );
    if !crate::collection_iter::is_callable(method.get_nanbox_f64()) {
        fail(b"String is not iterable");
    }
    let value = invoke(method.get_nanbox_f64(), receiver.get_nanbox_f64(), &[]);
    if !is_object(value) {
        fail(b"Iterator method did not return an object");
    }
    Some(value)
}

/// Abstract ToString uses current main's native ToPrimitive/invocation path.
pub(crate) fn to_string(value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let primitive = if is_object(value.get_nanbox_f64()) {
        super::host_language_intrinsics::to_primitive(value.get_nanbox_f64(), "string")
    } else {
        value.get_nanbox_f64()
    };
    let primitive = scope.root_nanbox_f64(primitive);
    crate::builtins::reject_symbol_to_string(primitive.get_nanbox_f64());
    crate::value::js_nanbox_string(
        crate::builtins::js_string_coerce(primitive.get_nanbox_f64()) as i64,
    )
}
fn converted(args: &[f64], plain_call: bool) -> f64 {
    let Some(value) = args.first().copied() else {
        return text("");
    };
    if plain_call && unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        return crate::value::js_nanbox_string(
            unsafe { crate::symbol::js_symbol_to_string(value) } as i64,
        );
    }
    to_string(value)
}
extern "C" fn string_call(_closure: *const ClosureHeader, _this: JsThis, rest: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let rest = scope.root_nanbox_f64(rest);
    let args = super::global_this_rest_array_values(rest.get_nanbox_f64());
    let args = scope.root_nanbox_f64_slice(&args);
    let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    if !crate::gc::host_active() {
        return super::builtin_thunks::global_this_string_thunk(
            _closure,
            _this,
            args.first()
                .copied()
                .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED)),
        );
    }
    converted(&args, true)
}
pub(crate) const fn call_info() -> *const JsFunctionInfo {
    crate::fn_info!(string_call, 1; with_rest(0), with_length(1), with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT))
}
pub(crate) fn constructor_info() -> &'static JsFunctionInfo {
    unsafe { &*call_info() }
}
pub(crate) fn is_constructor_identity(identity: Identity) -> bool {
    identity == Identity::String
}
pub(crate) unsafe fn construct_direct(
    identity: Identity,
    args: &[f64],
    new_target: f64,
) -> Option<f64> {
    if identity != Identity::String {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(new_target);
    let args = scope.root_nanbox_f64_slice(args);
    let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    let payload = scope.root_nanbox_f64(converted(&args, false));
    let prototype = scope.root_nanbox_f64(get_prototype_from_constructor(
        target.get_nanbox_f64(),
        STRING,
    ));
    Some(crate::builtins::native_string_object(
        payload.get_nanbox_f64(),
        prototype.get_nanbox_f64(),
    ))
}

extern "C" fn string_iterator(closure: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(boxed(closure));
    let receiver = scope.root_nanbox_f64(this.as_f64());
    if matches!(
        receiver.get_nanbox_u64(),
        crate::value::TAG_NULL | crate::value::TAG_UNDEFINED
    ) {
        fail(b"String iterator called on null or undefined");
    }
    let source = scope.root_nanbox_f64(to_string(receiver.get_nanbox_f64()));
    let prototype = scope.root_nanbox_f64(
        intrinsic_default_prototype(function.get_nanbox_f64(), STRING_ITERATOR)
            .unwrap_or_else(|| fail(b"String iterator lacks its creation-realm prototype")),
    );
    let source = crate::value::js_get_string_pointer_unified(source.get_nanbox_f64())
        as *const crate::StringHeader;
    crate::string::string_values_iter_with_prototype(source, prototype.get_nanbox_f64())
}
fn iterator_info() -> &'static JsFunctionInfo {
    unsafe { &*crate::fn_info!(string_iterator, 0; with_declared(0), with_flags(METHOD)) }
}
fn branded_specs() -> [(&'static str, &'static JsFunctionInfo, u32); 2] {
    use crate::object::primitive_proto_thunks::{
        string_proto_to_string_thunk, string_proto_value_of_thunk,
    };
    [
        (
            "toString",
            unsafe {
                &*crate::fn_info!(string_proto_to_string_thunk, 0; with_declared(0), with_flags(METHOD))
            },
            0,
        ),
        (
            "valueOf",
            unsafe {
                &*crate::fn_info!(string_proto_value_of_thunk, 0; with_declared(0), with_flags(METHOD))
            },
            0,
        ),
    ]
}
fn static_specs() -> [(&'static str, &'static JsFunctionInfo, u32); 3] {
    [
        (
            "fromCharCode",
            unsafe {
                &*crate::fn_info!(export native_args super::bigint_promise::string_from_char_code_static, 0; with_flags(METHOD))
            },
            1,
        ),
        (
            "fromCodePoint",
            unsafe {
                &*crate::fn_info!(export native_args super::bigint_promise::string_from_code_point_static, 0; with_flags(METHOD))
            },
            1,
        ),
        (
            "raw",
            unsafe {
                &*crate::fn_info!(super::bigint_promise::string_raw_static, 2; with_rest(1), with_flags(METHOD))
            },
            1,
        ),
    ]
}
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    crate::object::string_proto_thunks::native_specs()
        .iter()
        .chain(branded_specs().iter())
        .chain(static_specs().iter())
        .any(|(_, candidate, _)| std::ptr::eq(*candidate, info))
        || std::ptr::eq(iterator_info(), info)
        || std::ptr::eq(
            crate::object::iterator_prototypes::native_iterator_method_info(4),
            info,
        )
}
fn install_method(
    target: u64,
    function_proto: u64,
    spec: (&'static str, &'static JsFunctionInfo, u32),
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let function_proto = scope.root_nanbox_u64(function_proto);
    let value = scope.root_nanbox_f64(factory_function(
        spec.0,
        spec.1,
        spec.2,
        false,
        function_proto.get_nanbox_u64(),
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
// Publication order and Annex-B aliases match the pinned Node26.5.1 surface.
fn install_prototype_methods(target: u64, function_proto: u64) {
    const ORDER: &[&str] = &[
        "anchor",
        "at",
        "big",
        "blink",
        "bold",
        "charAt",
        "charCodeAt",
        "codePointAt",
        "concat",
        "endsWith",
        "fontcolor",
        "fontsize",
        "fixed",
        "includes",
        "indexOf",
        "isWellFormed",
        "italics",
        "lastIndexOf",
        "link",
        "localeCompare",
        "match",
        "matchAll",
        "normalize",
        "padEnd",
        "padStart",
        "repeat",
        "replace",
        "replaceAll",
        "search",
        "slice",
        "small",
        "split",
        "strike",
        "sub",
        "substr",
        "substring",
        "sup",
        "startsWith",
        "toString",
        "toWellFormed",
        "trim",
        "trimStart",
        "trimLeft",
        "trimEnd",
        "trimRight",
        "toLocaleLowerCase",
        "toLocaleUpperCase",
        "toLowerCase",
        "toUpperCase",
        "valueOf",
    ];
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let function_proto = scope.root_nanbox_u64(function_proto);
    let specs: Vec<_> = crate::object::string_proto_thunks::native_specs()
        .into_iter()
        .chain(branded_specs())
        .collect();
    for name in ORDER {
        let alias = match *name {
            "trimLeft" => Some("trimStart"),
            "trimRight" => Some("trimEnd"),
            _ => None,
        };
        if let Some(canonical) = alias {
            let key = scope.root_nanbox_f64(text(canonical));
            let value = scope.root_nanbox_f64(crate::proxy::js_reflect_get_with_explicit_receiver(
                target.get_nanbox_f64(),
                key.get_nanbox_f64(),
                target.get_nanbox_f64(),
            ));
            define_data(
                target.get_nanbox_u64(),
                name,
                value.get_nanbox_u64(),
                true,
                false,
                true,
            );
        } else {
            let spec = specs
                .iter()
                .find(|entry| entry.0 == *name)
                .copied()
                .unwrap_or_else(|| fail(b"Missing String prototype method declaration"));
            install_method(
                target.get_nanbox_u64(),
                function_proto.get_nanbox_u64(),
                spec,
            );
        }
    }
}

fn symbol_data(target: u64, name: &str, value: f64, writable: bool) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_nanbox_f64(symbol(name));
    let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
    for (name, bits) in [
        ("value", value.get_nanbox_u64()),
        ("writable", JSValue::bool(writable).bits()),
        ("enumerable", crate::value::TAG_FALSE),
        ("configurable", crate::value::TAG_TRUE),
    ] {
        define_data(
            descriptor
                .with_mut_ptr(|raw: *mut crate::ObjectHeader| boxed(raw))
                .to_bits(),
            name,
            bits,
            true,
            true,
            true,
        );
    }
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor.with_mut_ptr(|raw: *mut crate::ObjectHeader| boxed(raw)),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_string_iteration_prototype_new_v1(
    kind: u32,
    parent: u64,
    function_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(crate::gc::host_active() && kind < 2);
        let scope = RuntimeHandleScope::new();
        let parent = scope.root_nanbox_u64(parent);
        let function = scope.root_nanbox_u64(function_proto);
        let prototype = if kind == 0 {
            let source = scope.root_nanbox_f64(text(""));
            crate::builtins::native_string_object(source.get_nanbox_f64(), parent.get_nanbox_f64())
        } else {
            let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
            object.with_mut_ptr(|raw: *mut crate::ObjectHeader| {
                crate::object::prototype_chain::object_set_static_prototype(
                    raw as usize,
                    parent.get_nanbox_u64(),
                )
            });
            object.with_mut_ptr(|raw: *mut crate::ObjectHeader| boxed(raw))
        };
        let prototype = scope.root_nanbox_f64(prototype);
        if kind == 0 {
            assert!(
                cfg!(feature = "regex-engine"),
                "Complete native String requires regex-engine"
            );
            // Preserve the constructor's insertion position before methods.
            define_data(
                prototype.get_nanbox_u64(),
                "constructor",
                crate::value::TAG_UNDEFINED,
                true,
                false,
                true,
            );
            install_prototype_methods(prototype.get_nanbox_u64(), function.get_nanbox_u64());
            let method = scope.root_nanbox_f64(factory_function(
                "[Symbol.iterator]",
                iterator_info(),
                0,
                false,
                function.get_nanbox_u64(),
            ));
            symbol_data(
                prototype.get_nanbox_u64(),
                "iterator",
                method.get_nanbox_f64(),
                true,
            );
        } else {
            install_method(
                prototype.get_nanbox_u64(),
                function.get_nanbox_u64(),
                (
                    "next",
                    crate::object::iterator_prototypes::native_iterator_method_info(4),
                    0,
                ),
            );
            let tag = scope.root_nanbox_f64(text("String Iterator"));
            symbol_data(
                prototype.get_nanbox_u64(),
                "toStringTag",
                tag.get_nanbox_f64(),
                false,
            );
        }
        prototype.get_nanbox_f64()
    }))
}
pub(crate) fn constructor_new(function_proto: u64, string_proto: u64) -> f64 {
    assert!(crate::gc::host_active());
    let scope = RuntimeHandleScope::new();
    let function_proto = scope.root_nanbox_u64(function_proto);
    let prototype = scope.root_nanbox_u64(string_proto);
    let constructor = scope.root_raw_mut_ptr(global_this_tables::alloc_builtin_constructor(
        Identity::String,
    ));
    constructor.with_mut_ptr(|raw: *mut ClosureHeader| {
        crate::closure::closure_set_static_prototype(raw as usize, function_proto.get_nanbox_u64())
    });
    // Roots its closure argument before allocating the name string.
    constructor.with_mut_ptr(|raw| {
        crate::object::native_module::set_bound_native_closure_metadata(raw, "String", 1)
    });
    let constructor =
        scope.root_nanbox_f64(constructor.with_mut_ptr(|raw: *mut ClosureHeader| boxed(raw)));
    let name = scope.root_nanbox_f64(text("String"));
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
        1.0f64.to_bits(),
        false,
        false,
        true,
    );
    define_data(
        constructor.get_nanbox_u64(),
        "prototype",
        prototype.get_nanbox_u64(),
        false,
        false,
        false,
    );
    define_data(
        prototype.get_nanbox_u64(),
        "constructor",
        constructor.get_nanbox_u64(),
        true,
        false,
        true,
    );
    for spec in static_specs() {
        install_method(
            constructor.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
            spec,
        );
    }
    constructor.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_string_constructor_new_v1(
    function_proto: u64,
    string_proto: u64,
) -> HostObjectResult {
    completion(protected(|| constructor_new(function_proto, string_proto)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_string_inventory_authenticates_records_not_copied_code() {
        let specs = crate::object::string_proto_thunks::native_specs();
        let expected = if cfg!(feature = "regex-engine") {
            46
        } else {
            40
        };
        assert_eq!(specs.len(), expected);
        let names: std::collections::HashSet<_> = specs.iter().map(|spec| spec.0).collect();
        assert_eq!(names.len(), specs.len());
        for (_, info, _) in specs
            .iter()
            .chain(branded_specs().iter())
            .chain(static_specs().iter())
        {
            assert_eq!(info.flags & METHOD, METHOD);
            assert!(is_method_info(info));
            let copied = **info;
            assert!(
                !is_method_info(&copied),
                "body code alone is not a declaration"
            );
        }
        assert_eq!(constructor_info().params, 1);
        assert_eq!(constructor_info().rest_fixed, 0);
        assert_ne!(constructor_info().flags & crate::closure::FN_REST_MASK, 0);
    }

    #[test]
    fn string_semantic_object_checks_reject_address_shaped_numbers() {
        assert!(!is_object(1e-310));
        assert!(!is_object(f64::from_bits(0x0000_1234_5678_9000)));
        assert!(!is_object(undefined_for_test()));
    }
    fn undefined_for_test() -> f64 {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }
}
