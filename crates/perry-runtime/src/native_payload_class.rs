//! Ordinary functions and own descriptors for payload-backed classes.
use super::*;
use crate::closure::{self, ClosureHeader, JsFunctionInfo, JsThis};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::object::{self, PropertyAttrs};
use crate::value::{js_nanbox_pointer, js_nanbox_string};

/// A fresh function. Its declared ABI and strictness come from the body.
/// Supplying a rest body does not change the exposed length.
pub fn ordinary_function(name: &str, info: *const JsFunctionInfo, length: u32) -> f64 {
    let _no_move = crate::gc::GcSuppressScope::new();
    let function = closure::js_closure_alloc(info, 0);
    if function.is_null() {
        return undefined();
    }
    object::native_module::set_bound_native_closure_metadata(function, name, length);
    js_nanbox_pointer(function as i64)
}

/// Check the actual receiver at method entry, including calls through `new`.
pub fn require_brand(this: JsThis, family: &NativePayloadFamily) -> f64 {
    let receiver = this.as_f64();
    if !is_instance(receiver, family) {
        type_error("Illegal invocation");
    }
    receiver
}

fn type_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_str(message);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

extern "C" fn private_constructor(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    if !object::take_construct_callee(closure) {
        type_error("Class constructors cannot be invoked without 'new'");
    }
    let message = closure::js_closure_get_capture_f64(closure, 0);
    let msg = crate::value::js_get_string_pointer_unified(message);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg as *mut _))
}

/// Materialize before the family's first allocation. The original prototype
/// stays canonical even when JS replaces the constructor's writable link.
pub fn private_prototype(family: &'static NativePayloadFamily, new_error: &str) -> f64 {
    assert!(family.constructor_export.is_none());
    let existing = adopted_prototype(family.class_id);
    if !existing.is_null() {
        return js_nanbox_pointer(existing as i64);
    }
    let _no_move = crate::gc::GcSuppressScope::new();
    let proto = object::js_object_alloc(0, 0);
    let ctor = closure::js_closure_alloc(
        crate::fn_info!(private_constructor, 0; with_declared(0), with_flags(closure::FN_STRICT)),
        1,
    );
    if proto.is_null() || ctor.is_null() {
        return undefined();
    }
    let message = crate::string::js_string_from_str(new_error);
    closure::js_closure_set_capture_f64(ctor, 0, js_nanbox_string(message as i64));
    object::native_module::set_bound_native_closure_metadata(
        ctor,
        family.name,
        family.constructor_length,
    );
    let proto = adopt_prototype_with(family.class_id, proto, |proto| {
        let mut builder = PayloadPrototype::from_raw(proto);
        (family.install_prototype)(&mut builder);
        closure::closure_set_dynamic_prop(
            ctor as usize,
            "prototype",
            js_nanbox_pointer(proto as i64),
        );
        object::set_builtin_property_attrs(
            ctor as usize,
            "prototype".into(),
            PropertyAttrs::new(true, false, false),
        );
        builder.data(
            "constructor",
            js_nanbox_pointer(ctor as i64),
            true,
            false,
            true,
        );
    });
    js_nanbox_pointer(proto as i64)
}

pub enum BirthProperty<'a> {
    /// Enumerable, non-writable and non-configurable.
    Frozen(&'a str, RuntimeHandle<'a>),
    /// The caller supplies the actual getter, shared or fresh.
    Getter {
        name: &'a str,
        get: RuntimeHandle<'a>,
        enumerable: bool,
        configurable: bool,
    },
}

/// Define in declaration order on a fresh object, without invoking inherited setters.
pub fn define_birth_properties(value: f64, properties: &[BirthProperty<'_>]) {
    let Some(obj) = any_object(value) else { return };
    let _no_move = crate::gc::GcSuppressScope::new();
    for property in properties {
        match *property {
            BirthProperty::Frozen(name, ref data) => {
                let key = crate::string::js_string_from_str(name);
                object::define_builtin_data_property(
                    obj,
                    key,
                    data.get_nanbox_f64(),
                    name.into(),
                    PropertyAttrs::new(false, true, false),
                );
            }
            BirthProperty::Getter {
                name,
                ref get,
                enumerable,
                configurable,
            } => unsafe {
                let key = crate::string::js_string_from_str(name);
                object::object_ops::install_own_accessor(
                    obj,
                    key,
                    name,
                    get.get_nanbox_u64(),
                    0,
                    PropertyAttrs::new(true, enumerable, configurable),
                );
            },
        }
    }
}

/// Allocate the payload and its exact own descriptors in one unpublished birth.
/// The values can include fresh closures, so they are never replayed from a memo.
pub fn alloc_with_descriptors<T: 'static>(
    family: &'static NativePayloadFamily,
    payload: T,
    external_bytes: usize,
    properties: &[BirthProperty<'_>],
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let cell = new_cell(family, Some(payload), plain_vtable::<T>()).root(&scope);
    let value = scope.root_nanbox_f64(alloc_with_cell(
        family,
        &cell,
        external_bytes,
        &[],
        properties.len(),
        family_prototype(family),
    ));
    define_birth_properties(value.get_nanbox_f64(), properties);
    value.get_nanbox_f64()
}

#[cfg(test)]
#[path = "native_payload_class_tests.rs"]
mod tests;
