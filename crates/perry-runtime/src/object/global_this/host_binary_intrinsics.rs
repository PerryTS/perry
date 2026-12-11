//! Realm-owned binary intrinsics over main's common sixteen-byte byte cell.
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
    value::{JSValue, POINTER_MASK, POINTER_TAG, TAG_NULL, TAG_UNDEFINED},
};
fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}
fn boxed(raw: usize) -> f64 {
    crate::value::js_nanbox_pointer(raw as i64)
}
fn fail(message: &[u8]) -> ! {
    crate::object::throw_object_type_error(message)
}
fn range(message: &[u8]) -> ! {
    let text = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let error = crate::error::js_error_new_with_name_message(b"RangeError", text);
    crate::exception::throw_open(boxed(error as usize))
}
fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ) as i64)
}
fn symbol(name: &str) -> f64 {
    boxed(crate::symbol::well_known_symbol(name) as usize)
}
fn object(value: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(value)
        || crate::object::class_ref_id(value).is_some()
}
fn get(value: f64, key: f64) -> f64 {
    crate::proxy::js_reflect_get_with_explicit_receiver(value, key, value)
}
fn named(value: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_nanbox_f64(text(name));
    get(value.get_nanbox_f64(), key.get_nanbox_f64())
}
fn invoke(function: f64, receiver: f64, args: &[f64]) -> f64 {
    match super::host_collection_intrinsics::invoke_callback(function, receiver, args) {
        Ok(v) => v,
        Err(e) => crate::exception::throw_open(e),
    }
}
/// ECMA-262 ToNumber: main's coercion (ToPrimitive hint number; BigInt and
/// Symbol throw a TypeError).
fn number(value: f64) -> f64 {
    crate::builtins::js_number_coerce(value)
}
fn index(value: f64) -> u32 {
    let value = number(value);
    let value = if value.is_nan() { 0.0 } else { value.trunc() };
    if value < 0.0 || value > i32::MAX as f64 {
        range(b"Invalid binary storage length or offset")
    }
    value as u32
}
fn length(value: f64) -> u32 {
    let value = number(value);
    if value.is_nan() || value <= 0.0 {
        0
    } else if value > i32::MAX as f64 {
        range(b"TypedArray source exceeds supported storage size")
    } else {
        value.trunc() as u32
    }
}
fn attach(value: f64, prototype: f64) {
    crate::object::prototype_chain::object_set_static_prototype(
        (value.to_bits() & POINTER_MASK) as usize,
        prototype.to_bits(),
    );
}
/// A nonallocating ownership/brand proof; no prototype provider is consulted.
pub(crate) fn family(value: f64) -> Option<u32> {
    if !crate::gc::host_active() || value.to_bits() & crate::value::TAG_MASK != POINTER_TAG {
        return None;
    }
    let raw = (value.to_bits() & POINTER_MASK) as usize;
    let header = crate::gc::host_header(raw)?;
    let header = unsafe { header.as_ref() };
    if (header.size as usize) < crate::gc::GC_HEADER_SIZE + crate::codegen_abi::BYTES_STORE
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return None;
    }
    match header.obj_type & !crate::codegen_abi::BYTES_TYPE_VIEW {
        crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER => Some(14),
        crate::gc::GC_TYPE_BUFFER_UINT8ARRAY => Some(15),
        _ => kinds::owner_family(header.obj_type),
    }
}
pub(crate) fn prototype_of(value: f64) -> Option<f64> {
    let family = family(value)?;
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    crate::object::prototype_chain::object_static_prototype(
        (value.get_nanbox_u64() & POINTER_MASK) as usize,
    )
    .map(f64::from_bits)
    .or_else(|| intrinsic_default_prototype(value.get_nanbox_f64(), family))
}
pub(crate) fn is_constructor_identity(identity: Identity) -> bool {
    matches!(
        identity,
        Identity::ArrayBuffer | Identity::Uint8Array | Identity::TypedArray
    ) || kinds::is_constructor_identity(identity)
}
extern "C" fn abstract_call(_closure: *const ClosureHeader, _this: JsThis) -> f64 {
    fail(b"Abstract TypedArray constructor cannot be invoked directly")
}
pub(crate) const fn abstract_call_info() -> *const JsFunctionInfo {
    crate::fn_info!(abstract_call,0;with_declared(0),with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_STRICT))
}
/// IteratorToList roots every original value until initialization has consumed it.
fn iterator_values<'s>(
    scope: &'s RuntimeHandleScope,
    source: f64,
    method: f64,
) -> Vec<crate::gc::RuntimeHandle<'s>> {
    let source = scope.root_nanbox_f64(source);
    let method = scope.root_nanbox_f64(method);
    let iterator = scope.root_nanbox_f64(invoke(
        method.get_nanbox_f64(),
        source.get_nanbox_f64(),
        &[],
    ));
    if !object(iterator.get_nanbox_f64()) {
        fail(b"Iterator must be an object")
    }
    let next = scope.root_nanbox_f64(named(iterator.get_nanbox_f64(), "next"));
    let mut values = Vec::new();
    loop {
        // A nested scope truncates the shared handle stack at exit. Publish
        // retained values only after it exits, otherwise that exit also removes
        // roots allocated through the outer scope while the child was alive.
        let value = {
            let iteration = RuntimeHandleScope::new();
            let step = iteration.root_nanbox_f64(invoke(
                next.get_nanbox_f64(),
                iterator.get_nanbox_f64(),
                &[],
            ));
            if !object(step.get_nanbox_f64()) {
                fail(b"Iterator result must be an object")
            }
            if crate::value::js_is_truthy(named(step.get_nanbox_f64(), "done")) != 0 {
                break;
            }
            if values.len() >= i32::MAX as usize {
                range(b"TypedArray iterator exceeds supported storage size")
            }
            named(step.get_nanbox_f64(), "value")
        };
        // No managed allocation occurs between reading this value and rooting it.
        values.push(scope.root_nanbox_f64(value));
    }
    values
}
fn fresh_u8(len: u32, prototype: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_f64(prototype);
    let result = scope.root_nanbox_f64(boxed(crate::typedarray::typed_array_alloc(
        crate::typedarray::KIND_UINT8,
        len,
    ) as usize));
    attach(result.get_nanbox_f64(), prototype.get_nanbox_f64());
    result.get_nanbox_f64()
}
fn write(owner: f64, index: usize, value: f64) {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let value = number(value);
    unsafe {
        crate::typedarray_props::species_result_store(
            (owner.get_nanbox_u64() & POINTER_MASK) as usize,
            index,
            value,
        )
    }
}
pub(crate) fn construct_direct(identity: Identity, args: &[f64], new_target: f64) -> Option<f64> {
    if !is_constructor_identity(identity) {
        return None;
    }
    if identity == Identity::TypedArray {
        fail(b"Abstract TypedArray constructor cannot be constructed")
    }
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(new_target);
    let args = scope.root_nanbox_f64_slice(args);
    let arg = |i: usize| args.get(i).map_or_else(undefined, |v| v.get_nanbox_f64());
    if !crate::object::class_registry::js_value_is_constructor(target.get_nanbox_f64()) {
        fail(b"Binary newTarget is not a constructor")
    }
    if kinds::is_constructor_identity(identity) {
        return kinds::construct(identity, target.get_nanbox_f64(), &arg);
    }
    if identity == Identity::ArrayBuffer {
        let len = index(arg(0));
        let options = scope.root_nanbox_f64(arg(1));
        let max = if object(options.get_nanbox_f64()) {
            let max = scope.root_nanbox_f64(named(options.get_nanbox_f64(), "maxByteLength"));
            if max.get_nanbox_u64() == TAG_UNDEFINED {
                None
            } else {
                Some(index(max.get_nanbox_f64()))
            }
        } else {
            None
        };
        if max.is_some_and(|m| m < len) {
            range(b"Invalid ArrayBuffer maxByteLength")
        }
        let prototype =
            scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 14));
        let raw = match max {
            Some(max) => crate::buffer::alloc_resizable_array_buffer(len as i32, max as i32),
            None => crate::buffer::js_array_buffer_new(len as i32),
        };
        let result = scope.root_nanbox_f64(boxed(raw as usize));
        attach(result.get_nanbox_f64(), prototype.get_nanbox_f64());
        return Some(result.get_nanbox_f64());
    }
    let source = scope.root_nanbox_f64(arg(0));
    if family(source.get_nanbox_f64()) == Some(14) {
        let prototype =
            scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 15));
        let offset = index(arg(1));
        let len = if arg(2).to_bits() == TAG_UNDEFINED {
            undefined()
        } else {
            index(arg(2)) as f64
        };
        let raw = crate::buffer::js_uint8array_view(source.get_nanbox_f64(), offset as f64, len);
        let result = scope.root_nanbox_f64(boxed(raw as usize));
        attach(result.get_nanbox_f64(), prototype.get_nanbox_f64());
        return Some(result.get_nanbox_f64());
    }
    if family(source.get_nanbox_f64()) == Some(15) {
        let raw = (source.get_nanbox_u64() & POINTER_MASK) as usize;
        if crate::buffer::is_detached_buffer(raw) {
            fail(b"Cannot construct from detached TypedArray")
        }
        let len = unsafe { crate::typedarray_props::owner_length(raw) };
        let prototype =
            scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 15));
        let result = scope.root_nanbox_f64(fresh_u8(len, prototype.get_nanbox_f64()));
        for i in 0..len as usize {
            let value = unsafe {
                crate::typedarray::load_at(
                    (source.get_nanbox_u64() & POINTER_MASK)
                        as *const crate::typedarray::TypedArrayHeader,
                    i,
                )
            };
            write(result.get_nanbox_f64(), i, value)
        }
        return Some(result.get_nanbox_f64());
    }
    if object(source.get_nanbox_f64()) {
        let method = scope.root_nanbox_f64(get(source.get_nanbox_f64(), symbol("iterator")));
        if !matches!(method.get_nanbox_u64(), TAG_NULL | TAG_UNDEFINED) {
            let values = iterator_values(&scope, source.get_nanbox_f64(), method.get_nanbox_f64());
            let prototype =
                scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 15));
            let result =
                scope.root_nanbox_f64(fresh_u8(values.len() as u32, prototype.get_nanbox_f64()));
            for (i, value) in values.iter().enumerate() {
                write(result.get_nanbox_f64(), i, value.get_nanbox_f64())
            }
            return Some(result.get_nanbox_f64());
        }
        let len = length(named(source.get_nanbox_f64(), "length"));
        let prototype =
            scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 15));
        let result = scope.root_nanbox_f64(fresh_u8(len, prototype.get_nanbox_f64()));
        for i in 0..len {
            let key = scope.root_nanbox_f64(text(&i.to_string()));
            let value = get(source.get_nanbox_f64(), key.get_nanbox_f64());
            write(result.get_nanbox_f64(), i as usize, value)
        }
        return Some(result.get_nanbox_f64());
    }
    let len = index(source.get_nanbox_f64());
    let prototype =
        scope.root_nanbox_f64(get_prototype_from_constructor(target.get_nanbox_f64(), 15));
    Some(fresh_u8(len, prototype.get_nanbox_f64()))
}

mod kinds;
mod protocols;
pub(crate) use kinds::is_typed_brand_family;
pub(crate) use protocols::{typed_from as host_typed_from, typed_of as host_typed_of};
fn descriptor(target: u64, key: f64, value: u64, accessor: bool, writable: bool) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_u64(value);
    let d = scope.root_nanbox_f64(boxed(
        crate::object::js_object_alloc_null_proto(0, 0) as usize
    ));
    define_data(
        d.get_nanbox_u64(),
        if accessor { "get" } else { "value" },
        value.get_nanbox_u64(),
        true,
        true,
        true,
    );
    if !accessor {
        define_data(
            d.get_nanbox_u64(),
            "writable",
            JSValue::bool(writable).bits(),
            true,
            true,
            true,
        )
    }
    define_data(
        d.get_nanbox_u64(),
        "enumerable",
        crate::value::TAG_FALSE,
        true,
        true,
        true,
    );
    define_data(
        d.get_nanbox_u64(),
        "configurable",
        crate::value::TAG_TRUE,
        true,
        true,
        true,
    );
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        d.get_nanbox_f64(),
    );
}
extern "C" fn species(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    this.as_f64()
}
fn species_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(species,0;with_declared(0),with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_NON_CONSTRUCTOR|crate::closure::FN_STRICT))
    }
}
fn binary_methods() -> [(&'static str, u32, &'static JsFunctionInfo); 5] {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    [
        ("slice", 2, unsafe {
            &*crate::fn_info!(protocols::array_buffer_slice,2;with_declared(2),with_flags(FLAGS))
        }),
        ("resize", 1, unsafe {
            &*crate::fn_info!(protocols::array_buffer_resize,1;with_declared(1),with_flags(FLAGS))
        }),
        ("transfer", 0, unsafe {
            &*crate::fn_info!(protocols::array_buffer_transfer,1;with_declared(0),with_flags(FLAGS))
        }),
        ("transferToFixedLength", 0, unsafe {
            &*crate::fn_info!(protocols::array_buffer_transfer_fixed,1;with_declared(0),with_flags(FLAGS))
        }),
        ("isView", 1, unsafe {
            &*crate::fn_info!(super::typed_array::array_buffer_is_view_thunk,1;with_declared(1),with_flags(FLAGS))
        }),
    ]
}
fn typed_statics() -> [(&'static str, u32, &'static JsFunctionInfo); 2] {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    [
        ("from", 1, unsafe {
            &*crate::fn_info!(protocols::typed_from,3;with_declared(1),with_flags(FLAGS))
        }),
        ("of", 0, unsafe {
            &*crate::fn_info!(protocols::typed_of,1;with_rest(0),with_flags(FLAGS))
        }),
    ]
}
extern "C" fn from_base64(
    _closure: *const ClosureHeader,
    _this: JsThis,
    input: f64,
    options: f64,
) -> f64 {
    if !JSValue::from_bits(input.to_bits()).is_any_string() {
        fail(b"Uint8Array base64 input must be a String")
    }
    boxed(crate::buffer::js_u8_from_base64(input.to_bits() as i64, options) as usize)
}
extern "C" fn from_hex(_closure: *const ClosureHeader, _this: JsThis, input: f64) -> f64 {
    if !JSValue::from_bits(input.to_bits()).is_any_string() {
        fail(b"Uint8Array hex input must be a String")
    }
    boxed(crate::buffer::js_u8_from_hex(input.to_bits() as i64) as usize)
}
fn codec_statics() -> [(&'static str, u32, &'static JsFunctionInfo); 2] {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT;
    [
        ("fromBase64", 1, unsafe {
            &*crate::fn_info!(from_base64,2;with_declared(1),with_flags(FLAGS))
        }),
        ("fromHex", 1, unsafe {
            &*crate::fn_info!(from_hex,1;with_declared(1),with_flags(FLAGS))
        }),
    ]
}
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    binary_methods()
        .iter()
        .chain(typed_statics().iter())
        .chain(codec_statics().iter())
        .any(|(_, _, x)| std::ptr::eq(*x, info))
        || crate::object::typed_array_proto_thunks::native_typed_array_methods()
            .iter()
            .chain(crate::object::typed_array_proto_thunks::native_uint8_codec_methods().iter())
            .any(|(_, _, x)| std::ptr::eq(*x, info))
        || super::typed_array::native_binary_accessors()
            .iter()
            .any(|(_, _, x)| std::ptr::eq(*x, info))
        || std::ptr::eq(species_info(), info)
        || kinds::is_method_info(info)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_binary_prototype_new_v1(kind: u32, parent: u64) -> HostObjectResult {
    completion(protected(|| {
        assert!(kind < kinds::FACTORY_KINDS && crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let parent = scope.root_nanbox_u64(parent);
        let result = scope.root_nanbox_f64(boxed(
            crate::object::js_object_alloc_null_proto(0, 0) as usize
        ));
        crate::object::js_object_set_prototype_of(result.get_nanbox_f64(), parent.get_nanbox_f64());
        result.get_nanbox_f64()
    }))
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_binary_constructor_new_v1(
    kind: u32,
    function_proto: u64,
    intrinsic_proto: u64,
    parent_constructor: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(kind < kinds::FACTORY_KINDS && crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let fp = scope.root_nanbox_u64(function_proto);
        let proto = scope.root_nanbox_u64(intrinsic_proto);
        let parent = scope.root_nanbox_u64(parent_constructor);
        let identity = match kind {
            0 => Identity::ArrayBuffer,
            1 => Identity::Uint8Array,
            2 => Identity::TypedArray,
            _ => kinds::factory_identity(kind).expect("binary factory kind"),
        };
        let raw = scope.root_raw_mut_ptr(global_this_tables::alloc_builtin_constructor(identity));
        raw.with_mut_ptr(|closure: *mut ClosureHeader| {
            crate::closure::closure_set_static_prototype(closure as usize, parent.get_nanbox_u64())
        });
        let ctor = scope.root_nanbox_f64(
            raw.with_mut_ptr(|closure: *mut ClosureHeader| boxed(closure as usize)),
        );
        // Roots its closure argument before allocating the name string.
        raw.with_mut_ptr(|closure| {
            crate::object::native_module::set_bound_native_closure_metadata(
                closure,
                identity.name(),
                match kind {
                    0 => 1,
                    1 => 3,
                    2 => 0,
                    _ => kinds::constructor_length(kind),
                },
            )
        });
        define_data(
            ctor.get_nanbox_u64(),
            "name",
            text(identity.name()).to_bits(),
            false,
            false,
            true,
        );
        define_data(
            ctor.get_nanbox_u64(),
            "length",
            (match kind {
                0 => 1.0f64,
                1 => 3.0,
                2 => 0.0,
                _ => kinds::constructor_length(kind) as f64,
            })
            .to_bits(),
            false,
            false,
            true,
        );
        define_data(
            ctor.get_nanbox_u64(),
            "prototype",
            proto.get_nanbox_u64(),
            false,
            false,
            false,
        );
        // Accessors precede data methods, retaining main's descriptor-storage invariant.
        for (family, name, info) in super::typed_array::native_binary_accessors() {
            if family != kind {
                continue;
            }
            let getter = scope.root_nanbox_f64(factory_function(
                &format!("get {name}"),
                info,
                0,
                false,
                fp.get_nanbox_u64(),
            ));
            let key = if name == "[Symbol.toStringTag]" {
                symbol("toStringTag")
            } else {
                text(name)
            };
            descriptor(
                proto.get_nanbox_u64(),
                key,
                getter.get_nanbox_u64(),
                true,
                false,
            )
        }
        kinds::install_accessors(kind, proto.get_nanbox_u64(), fp.get_nanbox_u64());
        define_data(
            proto.get_nanbox_u64(),
            "constructor",
            ctor.get_nanbox_u64(),
            true,
            false,
            true,
        );
        kinds::install_members(
            kind,
            ctor.get_nanbox_u64(),
            proto.get_nanbox_u64(),
            fp.get_nanbox_u64(),
        );
        if kind == 0 || kind == 2 {
            let getter = scope.root_nanbox_f64(factory_function(
                "get [Symbol.species]",
                species_info(),
                0,
                false,
                fp.get_nanbox_u64(),
            ));
            descriptor(
                ctor.get_nanbox_u64(),
                symbol("species"),
                getter.get_nanbox_u64(),
                true,
                false,
            )
        }
        if kind == 0 {
            for (name, len, info) in binary_methods() {
                let f = scope.root_nanbox_f64(factory_function(
                    name,
                    info,
                    len,
                    false,
                    fp.get_nanbox_u64(),
                ));
                define_data(
                    if name == "isView" {
                        ctor.get_nanbox_u64()
                    } else {
                        proto.get_nanbox_u64()
                    },
                    name,
                    f.get_nanbox_u64(),
                    true,
                    false,
                    true,
                )
            }
            let tag = scope.root_nanbox_f64(text("ArrayBuffer"));
            descriptor(
                proto.get_nanbox_u64(),
                symbol("toStringTag"),
                tag.get_nanbox_u64(),
                false,
                false,
            )
        }
        if kind == 2 {
            for (name, len, info) in
                crate::object::typed_array_proto_thunks::native_typed_array_methods()
            {
                let f = scope.root_nanbox_f64(factory_function(
                    name,
                    info,
                    len,
                    false,
                    fp.get_nanbox_u64(),
                ));
                define_data(
                    proto.get_nanbox_u64(),
                    name,
                    f.get_nanbox_u64(),
                    true,
                    false,
                    true,
                );
                if name == "values" {
                    descriptor(
                        proto.get_nanbox_u64(),
                        symbol("iterator"),
                        f.get_nanbox_u64(),
                        false,
                        true,
                    )
                }
            }
            for (name, len, info) in typed_statics() {
                let f = scope.root_nanbox_f64(factory_function(
                    name,
                    info,
                    len,
                    false,
                    fp.get_nanbox_u64(),
                ));
                define_data(
                    ctor.get_nanbox_u64(),
                    name,
                    f.get_nanbox_u64(),
                    true,
                    false,
                    true,
                )
            }
            let array_proto = scope.root_nanbox_f64(
                intrinsic_default_prototype(proto.get_nanbox_f64(), 2)
                    .unwrap_or_else(|| fail(b"TypedArray lacks its native Array prototype")),
            );
            let stringify = scope.root_nanbox_f64(named(array_proto.get_nanbox_f64(), "toString"));
            define_data(
                proto.get_nanbox_u64(),
                "toString",
                stringify.get_nanbox_u64(),
                true,
                false,
                true,
            )
        }
        if kind == 1 {
            for owner in [&ctor, &proto] {
                define_data(
                    owner.get_nanbox_u64(),
                    "BYTES_PER_ELEMENT",
                    1.0f64.to_bits(),
                    false,
                    false,
                    false,
                )
            }
            for (name, len, info) in
                crate::object::typed_array_proto_thunks::native_uint8_codec_methods()
            {
                let f = scope.root_nanbox_f64(factory_function(
                    name,
                    info,
                    len,
                    false,
                    fp.get_nanbox_u64(),
                ));
                define_data(
                    proto.get_nanbox_u64(),
                    name,
                    f.get_nanbox_u64(),
                    true,
                    false,
                    true,
                )
            }
            for (name, len, info) in codec_statics() {
                let f = scope.root_nanbox_f64(factory_function(
                    name,
                    info,
                    len,
                    false,
                    fp.get_nanbox_u64(),
                ));
                define_data(
                    ctor.get_nanbox_u64(),
                    name,
                    f.get_nanbox_u64(),
                    true,
                    false,
                    true,
                )
            }
        }
        ctor.get_nanbox_f64()
    }))
}

pub(crate) fn dispatch_typed_method(
    closure: *const ClosureHeader,
    this: JsThis,
    method: &str,
    args: &[f64],
) -> Option<f64> {
    protocols::dispatch(closure, this, method, args)
}

/// Native byte owners use real expandos and realm prototypes; canonical numeric
/// indices remain integer-indexed exotics even when invalid or out of bounds.
pub(crate) fn get_property(target: f64, key: f64, receiver: f64) -> Option<f64> {
    let family_id = family(target)?;
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let receiver = scope.root_nanbox_f64(receiver);
    let key =
        scope.root_nanbox_f64(unsafe { crate::object::js_to_property_key(key.get_nanbox_f64()) });
    if (family_id == 15 || is_typed_brand_family(family_id))
        && key.get_nanbox_u64() & crate::value::TAG_MASK == crate::value::STRING_TAG
    {
        let string = (key.get_nanbox_u64() & POINTER_MASK) as *const crate::StringHeader;
        let bytes = unsafe {
            std::slice::from_raw_parts(
                crate::string::string_data(string),
                (*string).byte_len as usize,
            )
        };
        if let Ok(name) = std::str::from_utf8(bytes) {
            let raw = (target.get_nanbox_u64() & POINTER_MASK) as usize;
            if crate::typedarray_props::typed_array_canonical_index_validity(raw, name).is_some() {
                return Some(
                    unsafe {
                        crate::typedarray_props::typed_array_get_property_value_by_name(raw, name)
                    }
                    .unwrap_or_else(undefined),
                );
            }
        }
    }
    if let Some(property) = unsafe {
        crate::object::descriptors::own_property(target.get_nanbox_f64(), key.get_nanbox_f64())
    } {
        let (value, flags) = unsafe { property.value_and_flags() };
        if flags & crate::object::key_attrs::ENTRY_ACCESSOR == 0 {
            return Some(f64::from_bits(value));
        }
        return Some(if value == 0 || value == TAG_UNDEFINED {
            undefined()
        } else {
            f64::from_bits(
                unsafe { crate::object::invoke_accessor_getter(value, receiver.get_nanbox_f64()) }
                    .bits(),
            )
        });
    }
    let prototype = scope.root_nanbox_f64(
        prototype_of(target.get_nanbox_f64())
            .unwrap_or_else(|| fail(b"Binary owner lacks native creation-realm prototype")),
    );
    if prototype.get_nanbox_u64() == TAG_NULL {
        return Some(undefined());
    }
    Some(crate::proxy::js_reflect_get_with_explicit_receiver(
        prototype.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    ))
}
pub(crate) fn prototype_has(owner: f64, name: &str) -> Option<bool> {
    family(owner)?;
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let prototype = scope.root_nanbox_f64(
        prototype_of(owner.get_nanbox_f64())
            .unwrap_or_else(|| fail(b"Binary owner lacks native creation-realm prototype")),
    );
    if prototype.get_nanbox_u64() == TAG_NULL {
        return Some(false);
    }
    let key = scope.root_nanbox_f64(text(name));
    Some(
        crate::value::js_is_truthy(crate::proxy::js_reflect_has(
            prototype.get_nanbox_f64(),
            key.get_nanbox_f64(),
        )) != 0,
    )
}

pub(crate) fn dispatch_uint8_codec(this: JsThis, method: &str, args: &[f64]) -> f64 {
    protocols::codec(this, method, args)
}
