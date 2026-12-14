//! Rooted native [[HasProperty]], [[Set]] and [[Delete]] dispatch.
//! This module requires explicit installation by the renderer binding layer.
use super::host_objects::{perry_host_object_is_v1, HostObjectResult};
use crate::gc::RuntimeHandleScope;
use crate::value::{TAG_FALSE, TAG_TRUE};

type Has = extern "C" fn(u64, u64) -> HostObjectResult;
type Set = extern "C" fn(u64, u64, u64, u64) -> HostObjectResult;
type Delete = extern "C" fn(u64, u64) -> HostObjectResult;

// Separate absent-Receiver compiler entries keep Reflect's explicit undefined
// intact. Both evaluate the target once and use the already evaluated value.
#[unsafe(no_mangle)]
pub extern "C" fn perry_reflect_get_default_receiver_v1(target: f64, key: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    crate::proxy::js_reflect_get(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        target.get_nanbox_f64(),
    )
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_reflect_set_default_receiver_v1(target: f64, key: f64, value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_f64(value);
    crate::proxy::js_reflect_set(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        value.get_nanbox_f64(),
        target.get_nanbox_f64(),
    )
}

crate::perry_thread_local! {
    // Code pointers only. Native peers retain managed state through tracing.
    static HAS: std::cell::Cell<Option<Has>> = const { std::cell::Cell::new(None) };
    static SET: std::cell::Cell<Option<Set>> = const { std::cell::Cell::new(None) };
    static DELETE: std::cell::Cell<Option<Delete>> = const { std::cell::Cell::new(None) };
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_has_v1(callback: Option<Has>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    HAS.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_set_v1(callback: Option<Set>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    SET.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_delete_v1(callback: Option<Delete>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    DELETE.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}

// Successful internal methods must return a Boolean. A throwing method carries
// the exact rooted reason; it returns across C++ before Rust resumes the throw.
fn finish(scope: RuntimeHandleScope, result: HostObjectResult) -> f64 {
    assert_eq!(result.reserved, 0);
    assert!(result.status <= 1);
    let value = scope.root_nanbox_u64(result.bits);
    if result.status == 0 {
        assert!(matches!(result.bits, TAG_FALSE | TAG_TRUE));
    }
    let value = value.get_nanbox_f64();
    drop(scope);
    if result.status == 1 {
        crate::exception::throw_open(value);
    }
    value
}

pub(crate) fn has(target: f64, key: f64) -> Option<f64> {
    if !perry_host_object_is_v1(target.to_bits()) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let key = scope.root_nanbox_f64(unsafe { super::js_to_property_key(key.get_nanbox_f64()) });
    let callback = HAS
        .with(|slot| slot.get())
        .expect("native has operation not installed");
    let result = callback(target.get_nanbox_u64(), key.get_nanbox_u64());
    Some(finish(scope, result))
}

pub(crate) fn set(target: f64, key: f64, value: f64, receiver: f64) -> Option<f64> {
    if !perry_host_object_is_v1(target.to_bits()) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_f64(value);
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(unsafe { super::js_to_property_key(key.get_nanbox_f64()) });
    let callback = SET
        .with(|slot| slot.get())
        .expect("native set operation not installed");
    let result = callback(
        target.get_nanbox_u64(),
        key.get_nanbox_u64(),
        value.get_nanbox_u64(),
        receiver.get_nanbox_u64(),
    );
    Some(finish(scope, result))
}

pub(crate) fn delete(target: f64, key: f64) -> Option<f64> {
    if !perry_host_object_is_v1(target.to_bits()) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let key = scope.root_nanbox_f64(unsafe { super::js_to_property_key(key.get_nanbox_f64()) });
    let callback = DELETE
        .with(|slot| slot.get())
        .expect("native delete operation not installed");
    let result = callback(target.get_nanbox_u64(), key.get_nanbox_u64());
    Some(finish(scope, result))
}

// Assignment returns its right-hand operand; Reflect.set returns the Boolean
// internal-method result. The compiler must supply the source's strictness.
pub(crate) fn assign(
    target: f64,
    key: f64,
    value: f64,
    receiver: f64,
    strict: bool,
) -> Option<f64> {
    if !perry_host_object_is_v1(target.to_bits()) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let accepted = set(target, key, value.get_nanbox_f64(), receiver).unwrap();
    if strict && accepted.to_bits() == TAG_FALSE {
        super::throw_object_type_error(b"Native object rejected a property assignment");
    }
    Some(value.get_nanbox_f64())
}

pub(crate) fn delete_operator(target: f64, key: f64, strict: bool) -> Option<f64> {
    let accepted = delete(target, key)?;
    if strict && accepted.to_bits() == TAG_FALSE {
        super::throw_object_type_error(b"Native object rejected a property deletion");
    }
    Some(accepted)
}
