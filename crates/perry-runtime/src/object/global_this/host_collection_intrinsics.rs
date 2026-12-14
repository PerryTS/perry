//! Fresh native collection/iterator graphs over main's actual storage and bodies.
use super::host_core_intrinsics::{
    completion, define_data, factory_function, get_prototype_from_constructor,
    intrinsic_default_prototype, protected,
};
use crate::{
    closure::{JsFunctionInfo, JsThis},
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
fn text(name: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ) as i64)
}
fn symbol(name: &str) -> f64 {
    boxed(crate::symbol::well_known_symbol(name) as usize)
}
fn get(receiver: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    crate::value::js_dyn_index_get(receiver.get_nanbox_f64(), text(name))
}

/// Preserve exact native completions and root arguments even if an author
/// callback deletes their only collection entries before collecting.
pub(crate) fn invoke_callback(target: f64, receiver: f64, args: &[f64]) -> Result<f64, f64> {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let arguments = scope.root_nanbox_f64_slice(args);
    if !crate::object::value_is_callable(target.get_nanbox_f64()) {
        return protected(|| fail(b"Collection callback is not callable"));
    }
    let values = RuntimeHandleScope::refreshed_nanbox_f64_slice(&arguments);
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    crate::object::host_global::try_call_function(
        target.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
        &values,
    )
}
fn invoke(target: f64, receiver: f64, args: &[f64]) -> f64 {
    match invoke_callback(target, receiver, args) {
        Ok(value) => value,
        Err(reason) => crate::exception::throw_open(reason),
    }
}

pub(crate) fn constructor_identity(family: u32) -> Identity {
    match family {
        0 => Identity::Map,
        1 => Identity::Set,
        2 => Identity::WeakMap,
        3 => Identity::WeakSet,
        _ => fail(b"Unknown native collection family"),
    }
}
fn identity_family(identity: Identity) -> Option<u32> {
    Some(match identity {
        Identity::Map => 0,
        Identity::Set => 1,
        Identity::WeakMap => 2,
        Identity::WeakSet => 3,
        _ => return None,
    })
}
pub(crate) fn is_constructor_identity(identity: Identity) -> bool {
    identity_family(identity).is_some()
}

/// Only the owned current representation determines the collection family.
pub(crate) fn family(value: f64) -> Option<u32> {
    let bits = value.to_bits();
    if !crate::gc::host_active() || bits & crate::value::TAG_MASK != POINTER_TAG {
        return None;
    }
    let raw = (bits & POINTER_MASK) as usize;
    let header = crate::gc::host_header(raw)?;
    let header = unsafe { header.as_ref() };
    let size = header.size as usize;
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return None;
    }
    match header.obj_type {
        crate::gc::GC_TYPE_MAP
            if size >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::map::MapHeader>() =>
        {
            Some(0)
        }
        crate::gc::GC_TYPE_SET
            if size >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::set::SetHeader>() =>
        {
            Some(1)
        }
        crate::gc::GC_TYPE_OBJECT
            if size >= crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::ObjectHeader>() =>
        {
            match unsafe { (*(raw as *const crate::ObjectHeader)).class_id } {
                crate::weakref::CLASS_ID_WEAKMAP => Some(2),
                crate::weakref::CLASS_ID_WEAKSET => Some(3),
                _ => None,
            }
        }
        _ => None,
    }
}
pub(crate) fn iterator_family(class_id: u32) -> Option<u32> {
    Some(match class_id {
        crate::array::ARRAY_ITERATOR_CLASS_ID | crate::buffer::BUFFER_ITERATOR_CLASS_ID => 10,
        crate::collection_iter_object::MAP_ITERATOR_CLASS_ID => 11,
        crate::collection_iter_object::SET_ITERATOR_CLASS_ID => 12,
        crate::string::STRING_ITERATOR_CLASS_ID => 26,
        crate::regex::REGEXP_STRING_ITERATOR_CLASS_ID => 27,
        _ => return None,
    })
}
fn property_family(value: f64) -> Option<u32> {
    if let Some(family) = family(value) {
        return Some(5 + family);
    }
    let bits = value.to_bits();
    if !crate::gc::host_active() || bits & crate::value::TAG_MASK != POINTER_TAG {
        return None;
    }
    let header = crate::gc::host_header((bits & POINTER_MASK) as usize)?;
    let header = unsafe { header.as_ref() };
    if header.obj_type != crate::gc::GC_TYPE_OBJECT
        || (header.size as usize)
            < crate::gc::GC_HEADER_SIZE + std::mem::size_of::<crate::ObjectHeader>()
    {
        return None;
    }
    iterator_family(unsafe { (*((bits & POINTER_MASK) as *const crate::ObjectHeader)).class_id })
}
pub(crate) fn default_prototype(owner: f64) -> Option<f64> {
    let family = property_family(owner)?;
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    intrinsic_default_prototype(owner.get_nanbox_f64(), family)
}
pub(crate) fn prototype_of(owner: f64) -> Option<f64> {
    property_family(owner)?;
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    crate::object::prototype_chain::object_static_prototype(
        (owner.get_nanbox_u64() & POINTER_MASK) as usize,
    )
    .map(f64::from_bits)
    .or_else(|| default_prototype(owner.get_nanbox_f64()))
}

/// Collections expose own properties and their actual realm chain, never the
/// standalone collection-as-indexed-storage property shortcuts.
pub(crate) fn get_property(target: f64, key: f64, receiver: f64) -> Option<f64> {
    property_family(target)?;
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let receiver = scope.root_nanbox_f64(receiver);
    let key =
        scope.root_nanbox_f64(unsafe { crate::object::js_to_property_key(key.get_nanbox_f64()) });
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
    let raw = (target.get_nanbox_u64() & POINTER_MASK) as usize;
    let prototype = crate::object::prototype_chain::object_static_prototype(raw)
        .map(f64::from_bits)
        .or_else(|| default_prototype(target.get_nanbox_f64()))
        .unwrap_or_else(|| fail(b"Collection lacks its native creation-realm prototype"));
    if prototype.to_bits() == TAG_NULL {
        return Some(undefined());
    }
    let prototype = scope.root_nanbox_f64(prototype);
    Some(crate::proxy::js_reflect_get_with_explicit_receiver(
        prototype.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    ))
}

fn close_after_error(iterator: f64, reason: f64) -> ! {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    let reason = scope.root_nanbox_f64(reason);
    // IteratorClose with an existing throw preserves that original reason,
    // including when getting/calling return itself throws or returns a primitive.
    let _ = protected(|| {
        let method = scope.root_nanbox_f64(get(iterator.get_nanbox_f64(), "return"));
        if !matches!(method.get_nanbox_u64(), TAG_UNDEFINED | TAG_NULL) {
            invoke(method.get_nanbox_f64(), iterator.get_nanbox_f64(), &[]);
        }
        undefined()
    });
    crate::exception::throw_open(reason.get_nanbox_f64())
}

pub(crate) fn construct_direct(identity: Identity, args: &[f64], new_target: f64) -> Option<f64> {
    let family = identity_family(identity)?;
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(new_target);
    let arguments = scope.root_nanbox_f64_slice(args);
    if !crate::object::class_registry::js_value_is_constructor(target.get_nanbox_f64()) {
        fail(b"Collection newTarget is not a constructor");
    }
    let prototype = scope.root_nanbox_f64(get_prototype_from_constructor(
        target.get_nanbox_f64(),
        5 + family,
    ));
    let raw = match family {
        0 => crate::map::js_map_alloc(4) as usize,
        1 => crate::set::js_set_alloc(4) as usize,
        2 => crate::weakref::js_weakmap_new() as usize,
        3 => crate::weakref::js_weakset_new() as usize,
        _ => unreachable!(),
    };
    let collection = scope.root_nanbox_f64(boxed(raw));
    crate::object::prototype_chain::object_set_static_prototype(
        (collection.get_nanbox_u64() & POINTER_MASK) as usize,
        prototype.get_nanbox_u64(),
    );
    let iterable = scope.root_nanbox_f64(
        arguments
            .first()
            .map_or_else(undefined, |value| value.get_nanbox_f64()),
    );
    if matches!(iterable.get_nanbox_u64(), TAG_UNDEFINED | TAG_NULL) {
        return Some(collection.get_nanbox_f64());
    }
    let adder = scope.root_nanbox_f64(get(
        collection.get_nanbox_f64(),
        if family % 2 == 0 { "set" } else { "add" },
    ));
    if !crate::object::value_is_callable(adder.get_nanbox_f64()) {
        fail(b"Collection adder is not callable");
    }
    let method = scope.root_nanbox_f64(crate::value::js_dyn_index_get(
        iterable.get_nanbox_f64(),
        symbol("iterator"),
    ));
    let iterator = scope.root_nanbox_f64(invoke(
        method.get_nanbox_f64(),
        iterable.get_nanbox_f64(),
        &[],
    ));
    if !unsafe { crate::object::value_is_object_like(iterator.get_nanbox_f64()) } {
        fail(b"Iterator must be an object");
    }
    let next = scope.root_nanbox_f64(get(iterator.get_nanbox_f64(), "next"));
    loop {
        let iteration = RuntimeHandleScope::new();
        let step = iteration.root_nanbox_f64(invoke(
            next.get_nanbox_f64(),
            iterator.get_nanbox_f64(),
            &[],
        ));
        if !unsafe { crate::object::value_is_object_like(step.get_nanbox_f64()) } {
            fail(b"Iterator result must be an object");
        }
        if crate::value::js_is_truthy(get(step.get_nanbox_f64(), "done")) != 0 {
            break;
        }
        let value = iteration.root_nanbox_f64(get(step.get_nanbox_f64(), "value"));
        let completion = protected(|| {
            if family % 2 == 0 {
                if !unsafe { crate::object::value_is_object_like(value.get_nanbox_f64()) } {
                    fail(b"Iterator entry must be an object");
                }
                let key = iteration
                    .root_nanbox_f64(crate::value::js_dyn_index_get(value.get_nanbox_f64(), 0.0));
                let element = iteration
                    .root_nanbox_f64(crate::value::js_dyn_index_get(value.get_nanbox_f64(), 1.0));
                invoke(
                    adder.get_nanbox_f64(),
                    collection.get_nanbox_f64(),
                    &[key.get_nanbox_f64(), element.get_nanbox_f64()],
                )
            } else {
                invoke(
                    adder.get_nanbox_f64(),
                    collection.get_nanbox_f64(),
                    &[value.get_nanbox_f64()],
                )
            }
        });
        if let Err(reason) = completion {
            close_after_error(iterator.get_nanbox_f64(), reason);
        }
    }
    Some(collection.get_nanbox_f64())
}

fn descriptor(target: u64, key: f64, value: u64, accessor: bool, writable: bool) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_u64(value);
    let raw = crate::object::js_object_alloc_null_proto(0, 0);
    let descriptor = scope.root_nanbox_f64(boxed(raw as usize));
    define_data(
        descriptor.get_nanbox_u64(),
        if accessor { "get" } else { "value" },
        value.get_nanbox_u64(),
        true,
        true,
        true,
    );
    if !accessor {
        define_data(
            descriptor.get_nanbox_u64(),
            "writable",
            JSValue::bool(writable).bits(),
            true,
            true,
            true,
        );
    }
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
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor.get_nanbox_f64(),
    );
}

extern "C" fn species(_closure: *const crate::closure::ClosureHeader, this: JsThis) -> f64 {
    this.as_f64()
}
fn species_info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(species, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT))
    }
}
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    crate::object::collection_proto_thunks::native_collection_methods()
        .any(|(entry, _)| std::ptr::eq(entry.info, info))
        || (0..2).any(|family| {
            crate::object::collection_proto_thunks::native_collection_size_info(family)
                .is_some_and(|candidate| std::ptr::eq(candidate, info))
        })
        || std::ptr::eq(species_info(), info)
        || (0..4).any(|family| {
            std::ptr::eq(
                crate::object::iterator_prototypes::native_iterator_method_info(family),
                info,
            )
        })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_collection_constructor_new_v1(
    family: u32,
    object_proto: u64,
    function_proto: u64,
    collection_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let object = scope.root_nanbox_u64(object_proto);
        let function = scope.root_nanbox_u64(function_proto);
        let prototype = scope.root_nanbox_u64(collection_proto);
        crate::object::js_object_set_prototype_of(
            prototype.get_nanbox_f64(),
            object.get_nanbox_f64(),
        );
        let identity = constructor_identity(family);
        let constructor =
            scope.root_raw_mut_ptr(global_this_tables::alloc_builtin_constructor(identity));
        constructor.with_mut_ptr(|raw: *mut crate::closure::ClosureHeader| {
            crate::closure::closure_set_static_prototype(raw as usize, function.get_nanbox_u64())
        });
        let value = scope.root_nanbox_f64(
            constructor.with_mut_ptr(|raw: *mut crate::closure::ClosureHeader| boxed(raw as usize)),
        );
        // Roots its closure argument before allocating the name string.
        constructor.with_mut_ptr(|raw| {
            crate::object::native_module::set_bound_native_closure_metadata(raw, identity.name(), 0)
        });
        define_data(
            value.get_nanbox_u64(),
            "name",
            text(identity.name()).to_bits(),
            false,
            false,
            true,
        );
        define_data(
            value.get_nanbox_u64(),
            "length",
            0.0f64.to_bits(),
            false,
            false,
            true,
        );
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
        if family < 2 {
            let species = scope.root_nanbox_f64(factory_function(
                "get [Symbol.species]",
                species_info(),
                0,
                false,
                function.get_nanbox_u64(),
            ));
            descriptor(
                value.get_nanbox_u64(),
                symbol("species"),
                species.get_nanbox_u64(),
                true,
                false,
            );
            let size = scope.root_nanbox_f64(factory_function(
                "get size",
                crate::object::collection_proto_thunks::native_collection_size_info(family)
                    .unwrap(),
                0,
                false,
                function.get_nanbox_u64(),
            ));
            descriptor(
                prototype.get_nanbox_u64(),
                text("size"),
                size.get_nanbox_u64(),
                true,
                false,
            );
        }
        for (entry, captures_proto) in
            crate::object::collection_proto_thunks::native_collection_methods()
                .filter(|(entry, _)| entry.family == family)
        {
            let method =
                scope.root_nanbox_f64(super::host_core_intrinsics::factory_function_with_capture(
                    entry.name,
                    entry.info,
                    entry.length,
                    false,
                    function.get_nanbox_u64(),
                    captures_proto.then(|| prototype.get_nanbox_u64()),
                ));
            define_data(
                prototype.get_nanbox_u64(),
                entry.name,
                method.get_nanbox_u64(),
                true,
                false,
                true,
            );
            if (family == 0 && entry.name == "entries") || (family == 1 && entry.name == "values") {
                descriptor(
                    prototype.get_nanbox_u64(),
                    symbol("iterator"),
                    method.get_nanbox_u64(),
                    false,
                    true,
                );
                if family == 1 {
                    define_data(
                        prototype.get_nanbox_u64(),
                        "keys",
                        method.get_nanbox_u64(),
                        true,
                        false,
                        true,
                    );
                }
            }
        }
        let tag = scope.root_nanbox_f64(text(identity.name()));
        descriptor(
            prototype.get_nanbox_u64(),
            symbol("toStringTag"),
            tag.get_nanbox_u64(),
            false,
            false,
        );
        value.get_nanbox_f64()
    }))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_collection_iterator_initialize_v1(
    family: u32,
    prototype: u64,
    parent: u64,
    function_proto: u64,
) -> HostObjectResult {
    completion(protected(|| {
        assert!(family < 4 && crate::gc::host_active());
        let scope = RuntimeHandleScope::new();
        let prototype = scope.root_nanbox_u64(prototype);
        let parent = scope.root_nanbox_u64(parent);
        let function = scope.root_nanbox_u64(function_proto);
        crate::object::js_object_set_prototype_of(
            prototype.get_nanbox_f64(),
            parent.get_nanbox_f64(),
        );
        let method = scope.root_nanbox_f64(factory_function(
            if family == 0 {
                "[Symbol.iterator]"
            } else {
                "next"
            },
            crate::object::iterator_prototypes::native_iterator_method_info(family),
            0,
            false,
            function.get_nanbox_u64(),
        ));
        if family == 0 {
            descriptor(
                prototype.get_nanbox_u64(),
                symbol("iterator"),
                method.get_nanbox_u64(),
                false,
                true,
            );
        } else {
            define_data(
                prototype.get_nanbox_u64(),
                "next",
                method.get_nanbox_u64(),
                true,
                false,
                true,
            );
            let tag = scope.root_nanbox_f64(text(
                ["", "Array Iterator", "Map Iterator", "Set Iterator"][family as usize],
            ));
            descriptor(
                prototype.get_nanbox_u64(),
                symbol("toStringTag"),
                tag.get_nanbox_u64(),
                false,
                false,
            );
        }
        prototype.get_nanbox_f64()
    }))
}

/// Map/Set/WeakMap/WeakSet prototypes installed through the ordinary builtin
/// path carry their own info per thunk; a native host matches the same
/// thunks by code (`Reflect.apply(Map.prototype.set, ...)`).
pub(crate) fn is_method_code(code: *const u8) -> bool {
    !code.is_null()
        && (crate::object::collection_proto_thunks::native_collection_methods()
            .any(|(entry, _)| entry.info.code == code)
            || (0..2).any(|family| {
                crate::object::collection_proto_thunks::native_collection_size_info(family)
                    .is_some_and(|candidate| candidate.code == code)
            }))
}
