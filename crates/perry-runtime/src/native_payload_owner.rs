//! A declared layout for payloads with an independent JS owner, frozen
//! fields and one fresh getter. Its carrier lives in the factory environment.
use super::*;
use crate::{
    closure,
    gc::{RuntimeHandle, RuntimeHandleScope},
    object,
    value::js_nanbox_pointer,
};

pub fn function_with_captures(
    name: &str,
    info: *const closure::JsFunctionInfo,
    length: u32,
    captures: &[f64],
) -> f64 {
    let _stable = crate::gc::GcSuppressScope::new();
    let f = closure::js_closure_alloc(info, captures.len() as u32);
    for (i, &v) in captures.iter().enumerate() {
        closure::js_closure_set_capture_f64(f, i as u32, v);
    }
    object::native_module::set_bound_native_closure_metadata(f, name, length);
    js_nanbox_pointer(f as i64)
}

pub fn constructing(c: *const closure::ClosureHeader) -> bool {
    object::take_construct_callee(c)
}

pub fn class_prototype(ctor: f64, prototype: f64, writable: bool) {
    let _stable = crate::gc::GcSuppressScope::new();
    let f = crate::value::js_nanbox_get_pointer(ctor) as usize;
    closure::closure_set_dynamic_prop(f, "prototype", prototype);
    object::set_builtin_property_attrs(
        f,
        "prototype".into(),
        object::PropertyAttrs::new(writable, false, false),
    );
    PayloadPrototype::from_raw(any_object(prototype).unwrap()).data(
        "constructor",
        ctor,
        true,
        false,
        true,
    );
}

/// The constructor survives replacement of the public prototype backlink.
pub fn class_value(
    family: &'static NativePayloadFamily,
    allocate: fn() -> *mut ObjectHeader,
    create: fn(f64) -> f64,
) -> f64 {
    let _stable = crate::gc::GcSuppressScope::new();
    let existing = adopted_prototype(family.class_id);
    if !existing.is_null() {
        return f64::from_bits(object::js_object_get_field(existing, 0).bits());
    }
    // Reserve the first slot as an unreflectable, traced edge. Public
    // constructor writes and deletes must never change this link.
    let proto = allocate();
    unsafe {
        let symbol = crate::symbol::js_symbol_new_empty();
        assert!(object::shaped_symbols::define_on(
            proto,
            crate::value::js_nanbox_get_pointer(symbol) as usize,
            undefined().to_bits(),
            object::shaped_symbols::INTERNAL_SLOT_ENTRY
        ));
    }
    let ctor = create(js_nanbox_pointer(proto as i64));
    object::js_object_set_field(proto, 0, crate::JSValue::from_bits(ctor.to_bits()));
    adopt_prototype(family, proto);
    ctor
}

pub fn data(value: f64, key: &str, v: f64, enumerable: bool) {
    let _stable = crate::gc::GcSuppressScope::new();
    PayloadPrototype::from_raw(any_object(value).unwrap()).data(key, v, true, enumerable, true);
}

pub fn get_key(value: f64, key: f64) -> f64 {
    object::property_ops::reflect::js_reflect_get(value, key, value)
}

pub fn owned_layout(
    family: &'static NativePayloadFamily,
    fields: &[&str],
    getter: &str,
    fn_value: f64,
) -> f64 {
    let _stable = crate::gc::GcSuppressScope::new();
    let scope = RuntimeHandleScope::new();
    let value = alloc_cell::<()>(
        family,
        None,
        plain_vtable::<()>(),
        0,
        &[],
        fields.len() + 2,
        family_prototype(family),
    );
    // The owner slot follows the payload. Neither private key can be
    // observed or reconfigured, even through a reflected property name.
    unsafe {
        let symbol = crate::symbol::js_symbol_new_empty();
        assert!(object::shaped_symbols::define_on(
            any_object(value).unwrap(),
            crate::value::js_nanbox_get_pointer(symbol) as usize,
            undefined().to_bits(),
            object::shaped_symbols::INTERNAL_SLOT_ENTRY
        ));
    }
    let mut properties_keep = crate::gc::RootedSlice::new();
    let mut properties: Vec<_> = fields
        .iter()
        .map(|name| {
            BirthProperty::Frozen(
                name,
                scope
                    .root_nanbox_f64(undefined())
                    .held(&mut properties_keep),
            )
        })
        .collect();
    properties.push(BirthProperty::Getter {
        name: getter,
        get: scope.root_nanbox_f64(fn_value).held(&mut properties_keep),
        enumerable: true,
        configurable: false,
    });
    define_birth_properties(value, &properties);
    let word = unsafe { object::shapes::object_shape_stamp(any_object(value).unwrap()) };
    assert!(birth::any_lanes(word, fields.len() + 3));
    value
}

// Keep the runtime-only accessor allocator private to the runtime image
// even when a provider monomorphizes alloc_owned in a separate archive.
#[inline(never)]
unsafe fn getter_pair(getter: f64) -> *mut crate::ArrayHeader {
    object::accessor_pair::pair_new(object::accessor_pair::Accessor {
        get: getter.to_bits(),
        ..Default::default()
    })
}

/// # Safety
/// The carrier is the inaccessible result of owned_layout for this family,
/// with exactly N frozen fields. It is never exposed or modified.
pub unsafe fn alloc_owned<T: Payload, const N: usize>(
    family: &'static NativePayloadFamily,
    payload: T,
    bytes: usize,
    carrier: &RuntimeHandle<'_>,
    owner: &RuntimeHandle<'_>,
    fields: [&RuntimeHandle<'_>; N],
    getter: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let pair = getter_pair(getter);
    let pair = scope.root_raw_mut_ptr(pair);
    let cell = new_cell(family, Some(payload), plain_vtable::<T>()).root(&scope);
    let obj = object::object_alloc_unpublished(family.class_id, (N + 3) as u32);
    let shape = object::shapes::object_shape_stamp(
        crate::JSValue::from_bits(carrier.get_nanbox_u64()).as_pointer::<ObjectHeader>() as *mut _,
    );
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast()).cast_mut();
    (*gc)._reserved |= crate::gc::OBJ_FLAG_HAS_DESCRIPTORS;
    birth::stamp(obj, shape);
    birth::init_slot(
        obj,
        0,
        object::slot_value::SlotValue::bits(cell.get()).to_bits(),
    );
    birth::init_slot(obj, 1, owner.get_nanbox_u64());
    for (i, v) in fields.iter().enumerate() {
        birth::init_slot(obj, i + 2, v.get_nanbox_u64());
    }
    birth::init_slot(
        obj,
        N + 2,
        pair.with_mut_ptr::<u8, _>(|p| js_nanbox_pointer(p as i64).to_bits()),
    );
    let obj = scope.root_raw_mut_ptr(obj);
    link_cell(&obj, cell.get(), bytes);
    obj.with_mut_ptr::<ObjectHeader, _>(|p| js_nanbox_pointer(p as i64))
}
pub fn callable(value: f64) -> bool {
    object::property_ops::is_callable_function(value)
}
pub fn own_keys(value: f64) -> f64 {
    object::property_ops::reflect_misc::js_reflect_own_keys(value)
}

/// Install a private constructor after the methods, keeping the adopted
/// prototype even after replacement of the public constructor property.
pub fn private_class(
    family: &'static NativePayloadFamily,
    allocate: fn() -> *mut ObjectHeader,
    info: *const closure::JsFunctionInfo,
    writable: bool,
) {
    if !adopted_prototype(family.class_id).is_null() {
        return;
    }
    let _stable = crate::gc::GcSuppressScope::new();
    let proto = adopt_prototype(family, allocate());
    let ctor = ordinary_function(family.name, info, family.constructor_length);
    class_prototype(ctor, js_nanbox_pointer(proto as i64), writable);
}

// Keep the runtime's private slot reader local to its archive. Exposing it
// through a generic instantiation adds an indirection to every other family.
#[inline(never)]
unsafe fn traced_owner(obj: *mut ObjectHeader) -> f64 {
    state_slot_get(obj, 1)
}

/// Borrow the payload and read its traced owner before any allocation.
/// The checked cell lookup retains type, liveness and creator-thread checks.
///
/// # Safety
/// All T instances of this family are born by alloc_owned. Its two private
/// slots are a permanent prefix. The lifetime rules of payload_mut apply,
/// and the returned owner must be rooted across any safepoint.
#[inline]
pub unsafe fn borrow_owned<'a, T: 'static>(
    value: f64,
    family: &NativePayloadFamily,
) -> Result<(&'a mut T, f64), PayloadMiss> {
    let payload = payload_mut::<T>(value, family)?;
    let obj = crate::JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>();
    let owner = traced_owner(obj as *mut ObjectHeader);
    Ok((payload, owner))
}
