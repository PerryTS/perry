//! Realm-owned native intrinsics share main's immutable constructor facts.
use crate::object::{
    global_this_tables::{self, BuiltinConstructorIdentity as Identity},
    host_objects::HostObjectResult,
};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo},
    gc::RuntimeHandleScope,
    value::JSValue,
};
use std::sync::atomic::{AtomicPtr, Ordering};
type PrototypeProvider = extern "C" fn(u64, u32) -> HostObjectResult;
type ConstructorProvider = extern "C" fn(u64, u64, *const u64, u32) -> HostObjectResult;
static PROTOTYPE_PROVIDER: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static CONSTRUCTOR_PROVIDER: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
fn install(slot: &AtomicPtr<()>, pointer: *mut ()) -> bool {
    slot.compare_exchange(
        std::ptr::null_mut(),
        pointer,
        Ordering::AcqRel,
        Ordering::Acquire,
    )
    .is_ok()
        || slot.load(Ordering::Acquire) == pointer
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_default_prototype_install_v1(provider: PrototypeProvider) -> bool {
    install(&PROTOTYPE_PROVIDER, provider as *mut ())
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_intrinsic_constructor_install_v1(
    provider: ConstructorProvider,
) -> bool {
    install(&CONSTRUCTOR_PROVIDER, provider as *mut ())
}
pub(crate) fn protected(body: impl FnOnce() -> f64) -> Result<f64, f64> {
    crate::exception::js_call_catching(body)
}

pub(crate) fn completion(result: Result<f64, f64>) -> HostObjectResult {
    match result {
        Ok(value) => HostObjectResult {
            status: 0,
            reserved: 0,
            bits: value.to_bits(),
        },
        Err(value) => HostObjectResult {
            status: 1,
            reserved: 0,
            bits: value.to_bits(),
        },
    }
}
fn consume(result: HostObjectResult) -> f64 {
    assert_eq!(result.reserved, 0);
    match result.status {
        0 => f64::from_bits(result.bits),
        1 => crate::exception::throw_open(f64::from_bits(result.bits)),
        _ => panic!("Invalid native intrinsic provider completion"),
    }
}
pub(crate) fn intrinsic_default_prototype(owner: f64, kind: u32) -> Option<f64> {
    let bits = owner.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG
        || !crate::gc::host_owns_payload((bits & crate::value::POINTER_MASK) as usize)
    {
        return None;
    }
    let pointer = PROTOTYPE_PROVIDER.load(Ordering::Acquire);
    if pointer.is_null() {
        return None;
    }
    let provider: PrototypeProvider = unsafe { std::mem::transmute(pointer) };
    let value = consume(provider(bits & crate::value::POINTER_MASK, kind));
    if value.to_bits() == crate::value::TAG_UNDEFINED {
        return None;
    }
    assert!(
        crate::builtins::arithmetic::js_value_is_object(value)
            || crate::object::class_ref_id(value).is_some(),
        "Native intrinsic default prototype is not an object"
    );
    Some(value)
}
pub(crate) fn get_prototype_from_constructor(new_target: f64, kind: u32) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(new_target);
    let key = crate::string::static_key_atom(b"prototype");
    let value = crate::value::js_dyn_index_get(
        target.get_nanbox_f64(),
        f64::from_bits(JSValue::string_ptr(key).bits()),
    );
    if crate::builtins::arithmetic::js_value_is_object(value)
        || crate::object::class_ref_id(value).is_some()
    {
        return value;
    }
    intrinsic_default_prototype(target.get_nanbox_f64(), kind).unwrap_or_else(|| {
        crate::object::throw_object_type_error(
            b"Constructor lacks native creation-realm intrinsic prototype",
        )
    })
}
/// NaN-boxed bits of a rooted object, read at the call so a collection that
/// moved the object since the handle was made is observed.
pub(crate) fn object_bits(handle: &crate::gc::RuntimeHandle<'_>) -> u64 {
    handle.with_mut_ptr(|raw: *mut crate::ObjectHeader| {
        crate::value::js_nanbox_pointer(raw as i64).to_bits()
    })
}
/// `a + b` for two rooted strings. `js_string_concat` roots both operands
/// before it allocates.
pub(crate) fn concat_strings(
    a: &crate::gc::RuntimeHandle<'_>,
    b: &crate::gc::RuntimeHandle<'_>,
) -> *mut crate::string::StringHeader {
    a.with_const_ptr(|left| b.with_const_ptr(|right| crate::string::js_string_concat(left, right)))
}
pub(crate) fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ) as i64)
}
pub(crate) fn define_data(
    target: u64,
    name: &'static str,
    value: u64,
    writable: bool,
    enumerable: bool,
    configurable: bool,
) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let value = scope.root_nanbox_u64(value);
    let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
    for (field, bits) in [
        ("value", value.get_nanbox_u64()),
        ("writable", JSValue::bool(writable).bits()),
        ("enumerable", JSValue::bool(enumerable).bits()),
        ("configurable", JSValue::bool(configurable).bits()),
    ] {
        let key = crate::string::static_key_atom(field.as_bytes());
        descriptor.with_mut_ptr(|raw| {
            crate::object::js_object_set_field_by_name(raw, key, f64::from_bits(bits))
        });
    }
    let key = crate::string::static_key_atom(name.as_bytes());
    let result = crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        crate::value::js_nanbox_string(key as i64),
        f64::from_bits(object_bits(&descriptor)),
    );
    assert_eq!(
        result.to_bits(),
        target.get_nanbox_u64(),
        "Intrinsic data property definition failed"
    );
}
pub(crate) fn factory_function(
    name: &str,
    info: &'static JsFunctionInfo,
    length: u32,
    constructable: bool,
    function_proto: u64,
) -> f64 {
    factory_function_with_capture(name, info, length, constructable, function_proto, None)
}

pub(crate) fn factory_function_with_capture(
    name: &str,
    info: &'static JsFunctionInfo,
    length: u32,
    constructable: bool,
    function_proto: u64,
    capture: Option<u64>,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let proto = scope.root_nanbox_u64(function_proto);
    let capture = capture.map(|v| scope.root_nanbox_u64(v));
    let function = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        info,
        u32::from(capture.is_some()),
    ));
    if let Some(value) = capture {
        function.with_mut_ptr(|raw| {
            crate::closure::js_closure_set_capture_bits(raw, 0, value.get_nanbox_u64())
        });
    }
    function.with_mut_ptr(|raw: *mut ClosureHeader| {
        crate::closure::closure_set_static_prototype(raw as usize, proto.get_nanbox_u64())
    });
    // Roots its closure argument before allocating the name string.
    function.with_mut_ptr(|raw| {
        crate::object::native_module::set_bound_native_closure_metadata(raw, name, length)
    });
    if !constructable {
        function.with_mut_ptr(|raw: *mut ClosureHeader| {
            crate::object::native_module::set_builtin_closure_non_constructable(raw as usize)
        });
    }
    let result = || {
        function.with_mut_ptr(|raw: *mut ClosureHeader| crate::value::js_nanbox_pointer(raw as i64))
    };
    let text = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    define_data(
        result().to_bits(),
        "name",
        crate::value::js_nanbox_string(text as i64).to_bits(),
        false,
        false,
        true,
    );
    define_data(
        result().to_bits(),
        "length",
        (length as f64).to_bits(),
        false,
        false,
        true,
    );
    result()
}
fn native_regexp_identity(id: Identity) -> bool {
    #[cfg(feature = "regex-engine")]
    {
        super::host_regexp_intrinsics::is_constructor_identity(id)
    }
    #[cfg(not(feature = "regex-engine"))]
    {
        let _ = id;
        false
    }
}
fn identity(value: f64) -> Option<Identity> {
    if !is_host_payload(value) {
        return None;
    }
    owned_identity(value)
}

fn is_host_payload(value: f64) -> bool {
    let bits = value.to_bits();
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    bits & crate::value::TAG_MASK == crate::value::POINTER_TAG && crate::gc::host_owns_payload(raw)
}

fn owned_identity(value: f64) -> Option<Identity> {
    let id = global_this_tables::constructor_identity(value)?;
    #[cfg(feature = "native-host-wasm")]
    if crate::native_wasm_v2::constructors::is_constructor_identity(id) {
        let closure = crate::JSValue::from_bits(value.to_bits()).as_pointer::<ClosureHeader>();
        return crate::native_wasm_v2::constructor_facts::is_intrinsic_code(closure).then_some(id);
    }
    (matches!(id, Identity::Object | Identity::Array)
        || super::host_error_intrinsics::is_constructor_identity(id)
        || super::host_language_intrinsics::is_constructor_identity(id)
        || super::host_collection_intrinsics::is_constructor_identity(id)
        || super::host_string_intrinsics::is_constructor_identity(id)
        || native_regexp_identity(id)
        || super::host_binary_intrinsics::is_constructor_identity(id)
        || (cfg!(feature = "native-host-jobs")
            && super::host_promise_intrinsics::is_constructor_identity(id)))
    .then_some(id)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_intrinsic_is_constructor_v1(bits: u64) -> bool {
    identity(f64::from_bits(bits)).is_some()
}
pub(crate) unsafe fn try_construct(
    function: f64,
    args: *const f64,
    len: usize,
    new_target: f64,
) -> Option<f64> {
    if !is_host_payload(function) {
        return None;
    }
    if owned_identity(function).is_none() {
        return super::browser_constructor::try_construct(function, args, len, new_target);
    }
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let target = scope.root_nanbox_f64(new_target);
    assert!(len == 0 || !args.is_null());
    let input = if len == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(args, len)
    };
    let roots: crate::gc::RootedSlice<'_> =
        input.iter().map(|v| scope.root_nanbox_f64(*v)).collect();
    let values = RuntimeHandleScope::refreshed_nanbox_f64_slice(&roots);
    let pointer = CONSTRUCTOR_PROVIDER.load(Ordering::Acquire);
    if pointer.is_null() {
        return construct_direct(function.get_nanbox_f64(), &values, target.get_nanbox_f64());
    }
    let provider: ConstructorProvider = std::mem::transmute(pointer);
    Some(consume(provider(
        function.get_nanbox_u64(),
        target.get_nanbox_u64(),
        values.as_ptr().cast(),
        u32::try_from(len).expect("constructor argument count"),
    )))
}
pub(crate) unsafe fn construct_direct(function: f64, args: &[f64], new_target: f64) -> Option<f64> {
    let id = identity(function)?;
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let target = scope.root_nanbox_f64(new_target);
    let args: crate::gc::RootedSlice<'_> = args.iter().map(|v| scope.root_nanbox_f64(*v)).collect();
    if !crate::object::class_registry::js_value_is_constructor(target.get_nanbox_f64()) {
        crate::object::throw_object_type_error(b"Native intrinsic newTarget is not a constructor");
    }
    match id {
        Identity::Object => {
            if function.get_nanbox_u64() == target.get_nanbox_u64() {
                let value = args
                    .first()
                    .map_or(f64::from_bits(crate::value::TAG_UNDEFINED), |v| {
                        v.get_nanbox_f64()
                    });
                if !matches!(
                    value.to_bits(),
                    crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
                ) {
                    return Some(crate::object::js_object_coerce(value));
                }
            }
            let proto =
                scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 0));
            let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            object.with_mut_ptr(|raw: *mut crate::ObjectHeader| {
                crate::object::prototype_chain::object_set_static_prototype(
                    raw as usize,
                    proto.get_nanbox_u64(),
                )
            });
            Some(f64::from_bits(object_bits(&object)))
        }
        Identity::Array => {
            let proto =
                scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 2));
            let array = scope.root_raw_mut_ptr(if args.len() == 1 {
                crate::array::js_array_constructor_single(args[0].get_nanbox_f64())
            } else {
                crate::array::js_array_alloc(args.len() as u32)
            });
            if args.len() != 1 {
                for arg in &args {
                    let next = array.with_mut_ptr(|raw| {
                        crate::array::js_array_push_f64(raw, arg.get_nanbox_f64())
                    });
                    array.set_raw_mut_ptr(next);
                }
            }
            array.with_mut_ptr(|raw: *mut crate::array::ArrayHeader| {
                crate::object::prototype_chain::object_set_static_prototype(
                    raw as usize,
                    proto.get_nanbox_u64(),
                )
            });
            Some(array.with_mut_ptr(|raw: *mut crate::array::ArrayHeader| {
                crate::value::js_nanbox_pointer(raw as i64)
            }))
        }
        _ if super::host_collection_intrinsics::is_constructor_identity(id) => {
            super::host_collection_intrinsics::construct_direct(
                id,
                &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
                target.get_nanbox_f64(),
            )
        }
        _ if super::host_binary_intrinsics::is_constructor_identity(id) => {
            super::host_binary_intrinsics::construct_direct(
                id,
                &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
                target.get_nanbox_f64(),
            )
        }
        #[cfg(feature = "regex-engine")]
        Identity::RegExp => super::host_regexp_intrinsics::construct_direct(
            function.get_nanbox_f64(),
            &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
            target.get_nanbox_f64(),
        ),
        _ if super::host_string_intrinsics::is_constructor_identity(id) => {
            super::host_string_intrinsics::construct_direct(
                id,
                &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
                target.get_nanbox_f64(),
            )
        }
        _ if super::host_language_intrinsics::is_constructor_identity(id) => {
            super::host_language_intrinsics::construct_direct(
                function.get_nanbox_f64(),
                &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
                target.get_nanbox_f64(),
            )
        }
        #[cfg(feature = "native-host-wasm")]
        _ if crate::native_wasm_v2::constructors::is_constructor_identity(id) => {
            crate::native_wasm_v2::constructors::construct_direct(
                function.get_nanbox_f64(),
                &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
                target.get_nanbox_f64(),
            )
        }
        _ if super::host_error_intrinsics::is_constructor_identity(id) => {
            super::host_error_intrinsics::construct_direct(
                function.get_nanbox_f64(),
                &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
                target.get_nanbox_f64(),
            )
        }
        _ => super::host_promise_intrinsics::construct_direct(
            function.get_nanbox_f64(),
            &RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
            target.get_nanbox_f64(),
        ),
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_host_intrinsic_construct_direct_v1(
    function: u64,
    new_target: u64,
    args: *const u64,
    count: u32,
) -> HostObjectResult {
    if identity(f64::from_bits(function)).is_none() || (count != 0 && args.is_null()) {
        return HostObjectResult {
            status: 2,
            reserved: 0,
            bits: crate::value::TAG_UNDEFINED,
        };
    }
    completion(protected(|| {
        let input = if count == 0 {
            &[][..]
        } else {
            std::slice::from_raw_parts(args.cast::<f64>(), count as usize)
        };
        construct_direct(f64::from_bits(function), input, f64::from_bits(new_target))
            .expect("Authenticated native intrinsic lost algorithm")
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_function_intrinsic_new_v1(
    kind: u32,
    function_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        let (name, info, length) = match kind {
            0 => (
                "call",
                unsafe {
                    &*crate::fn_info!(native_args super::array_error::js_function_prototype_call_body,1; with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_NON_CONSTRUCTOR))
                },
                1,
            ),
            1 => (
                "apply",
                unsafe {
                    &*crate::fn_info!(super::array_error::function_prototype_apply_thunk,2; with_declared(2), with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_NON_CONSTRUCTOR))
                },
                2,
            ),
            2 => (
                "bind",
                unsafe {
                    &*crate::fn_info!(native_args super::array_error::function_prototype_bind_thunk,1; with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_NON_CONSTRUCTOR))
                },
                1,
            ),
            3 => ("toString", super::host_function_source::TO_STRING, 0),
            _ => crate::object::throw_object_type_error(b"Unknown native Function intrinsic"),
        };
        factory_function(name, info, length, false, function_proto)
    }))
}

/// Link freshly installed own method/accessor cells without evaluating getters.
/// Reflection here reads only runtime-owned unpublished intrinsic descriptors.
pub(crate) fn link_own_methods(owner: f64, function_proto: u64) {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let proto = scope.root_nanbox_u64(function_proto);
    for symbols in [false, true] {
        let keys = scope.root_nanbox_f64(if symbols {
            crate::value::js_nanbox_pointer(unsafe {
                crate::symbol::js_object_get_own_property_symbols(owner.get_nanbox_f64())
            })
        } else {
            crate::object::js_object_get_own_property_names(owner.get_nanbox_f64())
        });
        let array = (keys.get_nanbox_u64() & crate::value::POINTER_MASK)
            as *const crate::array::ArrayHeader;
        let count = crate::array::js_array_length(array);
        for index in 0..count {
            let key = scope.root_nanbox_f64(crate::array::js_array_get_f64(array, index));
            let desc = scope.root_nanbox_f64(crate::object::js_object_get_own_property_descriptor(
                owner.get_nanbox_f64(),
                key.get_nanbox_f64(),
            ));
            if desc.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
                continue;
            }
            for field in ["value", "get", "set"] {
                let text = crate::string::js_string_from_bytes(field.as_ptr(), field.len() as u32);
                let value = crate::object::js_object_get_field_by_name_f64(
                    (desc.get_nanbox_u64() & crate::value::POINTER_MASK)
                        as *const crate::ObjectHeader,
                    text,
                );
                let raw = (value.to_bits() & crate::value::POINTER_MASK) as usize;
                if value.to_bits() & crate::value::TAG_MASK == crate::value::POINTER_TAG
                    && crate::gc::host_owns_payload(raw)
                    && crate::closure::is_closure_ptr(raw)
                    && crate::closure::closure_static_prototype(raw).is_none()
                {
                    crate::closure::closure_set_static_prototype(raw, proto.get_nanbox_u64());
                }
            }
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_core_constructor_new_v1(
    kind: u32,
    object_proto: u64,
    function_proto: u64,
    array_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let object = scope.root_nanbox_u64(object_proto);
        let function = scope.root_nanbox_u64(function_proto);
        let array = scope.root_nanbox_u64(array_proto);
        let id = match kind {
            0 => Identity::Object,
            1 => Identity::Array,
            _ => crate::object::throw_object_type_error(b"Unknown native core constructor"),
        };
        let prototype = scope.root_nanbox_u64(if kind == 0 {
            object.get_nanbox_u64()
        } else {
            array.get_nanbox_u64()
        });
        let constructor = scope.root_raw_mut_ptr(global_this_tables::alloc_builtin_constructor(id));
        constructor.with_mut_ptr(|raw: *mut ClosureHeader| {
            crate::closure::closure_set_static_prototype(raw as usize, function.get_nanbox_u64())
        });
        constructor.with_mut_ptr(|raw| {
            super::install_builtin_constructor_statics(
                id.name(),
                raw,
                Some(prototype.get_nanbox_f64()),
            )
        });
        let value =
            scope.root_nanbox_f64(constructor.with_mut_ptr(|raw: *mut ClosureHeader| {
                crate::value::js_nanbox_pointer(raw as i64)
            }));
        define_data(
            value.get_nanbox_u64(),
            "prototype",
            prototype.get_nanbox_u64(),
            false,
            false,
            false,
        );
        define_data(
            prototype.get_nanbox_u64(),
            "constructor",
            value.get_nanbox_u64(),
            true,
            false,
            true,
        );
        if kind == 0 {
            super::populate_builtin_prototype_methods(
                "Object",
                (prototype.get_nanbox_u64() & crate::value::POINTER_MASK)
                    as *mut crate::ObjectHeader,
            );
        } else {
            let holder = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
            holder.with_mut_ptr(|raw| super::proto_methods::populate_native_array_methods(raw));
            let holder = f64::from_bits(object_bits(&holder));
            publish_own_descriptors(holder, prototype.get_nanbox_f64());
            for (name, info) in [
                ("keys", unsafe {
                    &*crate::fn_info!(array_keys,0; with_declared(0), with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_NON_CONSTRUCTOR))
                }),
                ("entries", unsafe {
                    &*crate::fn_info!(array_entries,0; with_declared(0), with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_NON_CONSTRUCTOR))
                }),
            ] {
                let method = factory_function(name, info, 0, false, function.get_nanbox_u64());
                define_data(
                    prototype.get_nanbox_u64(),
                    name,
                    method.to_bits(),
                    true,
                    false,
                    true,
                );
            }
        }
        if kind == 1 {
            constructor.with_mut_ptr(|raw| super::install_builtin_species_accessor(raw));
        }
        if kind == 1 {
            super::host_array_intrinsics::install(
                prototype.get_nanbox_u64(),
                function.get_nanbox_u64(),
            );
        }
        link_own_methods(prototype.get_nanbox_f64(), function.get_nanbox_u64());
        link_own_methods(value.get_nanbox_f64(), function.get_nanbox_u64());
        value.get_nanbox_f64()
    }))
}

extern "C" fn array_keys(_closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    crate::array::array_keys_iter(f64::from_bits(this.bits()))
}
extern "C" fn array_entries(_closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    crate::array::array_entries_iter(f64::from_bits(this.bits()))
}
fn publish_own_descriptors(source: f64, target: f64) {
    let scope = RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let target = scope.root_nanbox_f64(target);
    for symbols in [false, true] {
        let keys = scope.root_nanbox_f64(if symbols {
            crate::value::js_nanbox_pointer(unsafe {
                crate::symbol::js_object_get_own_property_symbols(source.get_nanbox_f64())
            })
        } else {
            crate::object::js_object_get_own_property_names(source.get_nanbox_f64())
        });
        let count = crate::array::js_array_length(
            (keys.get_nanbox_u64() & crate::value::POINTER_MASK)
                as *const crate::array::ArrayHeader,
        );
        for index in 0..count {
            let key = scope.root_nanbox_f64(crate::array::js_array_get_f64(
                (keys.get_nanbox_u64() & crate::value::POINTER_MASK)
                    as *const crate::array::ArrayHeader,
                index,
            ));
            let descriptor =
                scope.root_nanbox_f64(crate::object::js_object_get_own_property_descriptor(
                    source.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                ));
            crate::object::js_object_define_property(
                target.get_nanbox_f64(),
                key.get_nanbox_f64(),
                descriptor.get_nanbox_f64(),
            );
        }
    }
}

pub(crate) fn is_intrinsic_code(code: *const u8) -> bool {
    super::host_language_intrinsics::is_intrinsic_code(code)
        || super::host_error_intrinsics::is_intrinsic_code(code)
        || super::host_array_intrinsics::is_intrinsic_code(code)
        || super::proto_methods::is_native_core_method_code(code)
        || super::install_static::is_native_core_static_code(code)
        || [
            array_keys as *const u8,
            array_entries as *const u8,
            super::builtin_species_getter_thunk as *const u8,
        ]
        .contains(&code)
}

/// `%Object.prototype%` of a host-owned object's creation realm (the host's
/// immutable allocation metadata), for a shape's `PROTO_ID_DEFAULT`. `None`
/// while the thread realm's cell names it ([`default_link_is_the_cell`]: off
/// host, and under a host while one realm is published), without a provider,
/// for a payload the host does not own, and for one born outside any realm:
/// the thread realm's cell answers those.
#[inline(always)]
pub(crate) fn creation_realm_object_prototype(owner: usize) -> Option<usize> {
    if default_link_is_the_cell() {
        return None;
    }
    creation_realm_object_prototype_called(owner)
}

#[inline(never)]
fn creation_realm_object_prototype_called(owner: usize) -> Option<usize> {
    if owner == 0 || PROTOTYPE_PROVIDER.load(Ordering::Acquire).is_null() {
        return None;
    }
    let value = intrinsic_default_prototype(crate::value::js_nanbox_pointer(owner as i64), 0)?;
    Some((value.to_bits() & crate::value::POINTER_MASK) as usize)
}

/// Whether a `PROTO_ID_DEFAULT` link is the thread realm's
/// `%Object.prototype%` cell: off host, and under a host while exactly one
/// realm is published (state 1, the cells bound to it). One per-thread byte;
/// it is also when a shape-keyed cache may pin the object a DEFAULT hop
/// reaches (every object reaching it was born in that realm).
#[inline(always)]
pub(crate) fn default_link_is_the_cell() -> bool {
    crate::object::builtin_proto_host::host_realm_cells_bound() || !crate::gc::host_active()
}

/// Host default selection reads immutable allocation creation-realm metadata.
/// Before provider installation ordinary foundation bootstrap keeps main's path.
pub(crate) fn default_prototype_for_owner(owner: usize, kind: u32) -> Option<u64> {
    if !crate::gc::host_active() || PROTOTYPE_PROVIDER.load(Ordering::Acquire).is_null() {
        return None;
    }
    let value = intrinsic_default_prototype(crate::value::js_nanbox_pointer(owner as i64), kind)
        .unwrap_or_else(|| {
            crate::object::throw_object_type_error(
                b"Owned allocation lacks native creation-realm intrinsic prototype",
            )
        });
    let bits = value.to_bits();
    if (bits & crate::value::POINTER_MASK) as usize == owner {
        return None;
    }
    Some(bits)
}
