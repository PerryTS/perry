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
    PayloadPrototype {
        proto: any_object(prototype).unwrap(),
        writable_prototype: false,
    }
    .data("constructor", ctor, true, false, true);
}

/// The constructor survives replacement of the public prototype backlink.
pub fn class_value(family: &'static NativePayloadFamily, create: impl FnOnce(f64) -> f64) -> f64 {
    let _stable = crate::gc::GcSuppressScope::new();
    let existing = adopted_prototype(family.class_id);
    if !existing.is_null() {
        return f64::from_bits(object::js_object_get_field(existing, 0).bits());
    }
    // Reserve the first slot as an unreflectable, traced edge. Public
    // constructor writes and deletes must never change this link.
    let proto = object::js_object_alloc(0, 1);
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
    PayloadPrototype {
        proto: any_object(value).unwrap(),
        writable_prototype: false,
    }
    .data(key, v, true, enumerable, true);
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
        &[(JS_STATE_KEY, undefined())],
        fields.len() + 2,
        family_prototype(family),
    );
    let mut properties: Vec<_> = fields
        .iter()
        .map(|name| BirthProperty::Frozen(name, scope.root_nanbox_f64(undefined())))
        .collect();
    properties.push(BirthProperty::Getter {
        name: getter,
        get: scope.root_nanbox_f64(fn_value),
        enumerable: true,
        configurable: false,
    });
    define_birth_properties(value, &properties);
    let word = unsafe { object::shapes::object_shape_stamp(any_object(value).unwrap()) };
    assert!(birth::any_lanes(word, fields.len() + 3));
    value
}

/// # Safety
/// The carrier is the inaccessible result of owned_layout for this family,
/// with exactly N frozen fields. It is never exposed or modified.
pub unsafe fn alloc_owned<T: 'static, const N: usize>(
    family: &'static NativePayloadFamily,
    payload: T,
    bytes: usize,
    carrier: &RuntimeHandle<'_>,
    owner: &RuntimeHandle<'_>,
    fields: [&RuntimeHandle<'_>; N],
    getter: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let pair = object::accessor_pair::pair_new(object::accessor_pair::Accessor {
        get: getter.to_bits(),
        ..Default::default()
    });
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
