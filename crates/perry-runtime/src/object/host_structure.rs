//! Native internal methods and rooted Set/TestIntegrityLevel algorithms.
use super::host_objects::{perry_host_object_is_v1, HostObjectResult};
use crate::gc::RuntimeHandleScope;
use crate::value::{TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED};

type Operation = extern "C" fn(u64, u32, u64) -> HostObjectResult;
crate::perry_thread_local! {
    // Only a code pointer; native peers retain all managed state through tracing.
    static OPERATION: std::cell::Cell<Option<Operation>> = const { std::cell::Cell::new(None) };
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_object_install_structure_v1(callback: Option<Operation>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    OPERATION.with(|slot| {
        if let Some(installed) = slot.get() {
            return installed as usize == callback as usize;
        }
        slot.set(Some(callback));
        true
    })
}

// 0 GetPrototypeOf, 1 SetPrototypeOf, 2 IsExtensible, 3 PreventExtensions.
pub(crate) fn operation(target: f64, kind: u32, argument: f64) -> Option<f64> {
    if !perry_host_object_is_v1(target.to_bits()) {
        return None;
    }
    assert!(kind <= 3);
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let argument = scope.root_nanbox_f64(argument);
    if kind == 1
        && argument.get_nanbox_u64() != TAG_NULL
        && !unsafe { super::value_is_object_like(argument.get_nanbox_f64()) }
    {
        super::throw_object_type_error(b"Object prototype may only be an Object or null");
    }
    let callback = OPERATION
        .with(|slot| slot.get())
        .expect("native structure operation not installed");
    let result = callback(target.get_nanbox_u64(), kind, argument.get_nanbox_u64());
    assert_eq!(result.reserved, 0);
    assert!(result.status <= 1);
    let value = scope.root_nanbox_u64(result.bits);
    if result.status == 0 {
        if kind == 0 {
            assert!(
                result.bits == TAG_NULL
                    || unsafe { super::value_is_object_like(value.get_nanbox_f64()) }
            );
        } else {
            assert!(matches!(result.bits, TAG_FALSE | TAG_TRUE));
        }
    }
    let value = value.get_nanbox_f64();
    drop(scope);
    if result.status == 1 {
        crate::exception::throw_open(value);
    }
    Some(value)
}
pub(crate) fn set_prototype(target: f64, prototype: f64) -> Option<f64> {
    let accepted = operation(target, 1, prototype)?;
    if accepted.to_bits() == TAG_FALSE {
        super::throw_object_type_error(b"Native object rejected a prototype change");
    }
    Some(target)
}
pub(crate) fn prevent_object(target: f64) -> Option<f64> {
    let accepted = operation(target, 3, f64::from_bits(TAG_UNDEFINED))?;
    if accepted.to_bits() == TAG_FALSE {
        super::throw_object_type_error(b"Native object rejected preventExtensions");
    }
    Some(target)
}

fn field(object: f64, name: &[u8]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let key = scope.root_nanbox_u64(
        crate::value::STRING_TAG
            | crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32) as u64,
    );
    crate::proxy::js_reflect_get(
        object.get_nanbox_f64(),
        key.get_nanbox_f64(),
        object.get_nanbox_f64(),
    )
}
fn owns_field(object: f64, name: &[u8]) -> bool {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let key = scope.root_nanbox_u64(
        crate::value::STRING_TAG
            | crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32) as u64,
    );
    super::js_object_get_own_property_descriptor(object.get_nanbox_f64(), key.get_nanbox_f64())
        .to_bits()
        != TAG_UNDEFINED
}

pub(crate) fn integrity(target: f64, set: bool, frozen: bool) -> Option<f64> {
    if !perry_host_object_is_v1(target.to_bits()) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    if set {
        prevent_object(target.get_nanbox_f64()).unwrap();
    } else if operation(target.get_nanbox_f64(), 2, f64::from_bits(TAG_UNDEFINED))
        .unwrap()
        .to_bits()
        == TAG_TRUE
    {
        return Some(f64::from_bits(TAG_FALSE));
    }
    let keys = scope.root_nanbox_f64(super::host_objects::own_keys_native(
        target.get_nanbox_f64(),
        0,
    ));
    let count = crate::array::js_array_length(
        (keys.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::ArrayHeader,
    );
    let key = scope.root_nanbox_u64(TAG_UNDEFINED);
    let current = scope.root_nanbox_u64(TAG_UNDEFINED);
    let descriptor = scope.root_nanbox_u64(TAG_UNDEFINED);
    for index in 0..count {
        key.set_nanbox_f64(crate::array::js_array_get_f64(
            (keys.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::ArrayHeader,
            index,
        ));
        // Seal defines configurable:false without reading the old descriptor.
        if !set || frozen {
            current.set_nanbox_f64(
                super::host_objects::get_own_descriptor(
                    target.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                )
                .unwrap(),
            );
            if current.get_nanbox_u64() == TAG_UNDEFINED {
                continue;
            }
        }
        let is_data = if frozen {
            if !set
                && crate::value::js_is_truthy(field(current.get_nanbox_f64(), b"configurable")) != 0
            {
                return Some(f64::from_bits(TAG_FALSE));
            }
            let is_data = owns_field(current.get_nanbox_f64(), b"writable");
            if !set
                && is_data
                && crate::value::js_is_truthy(field(current.get_nanbox_f64(), b"writable")) != 0
            {
                return Some(f64::from_bits(TAG_FALSE));
            }
            is_data
        } else {
            false
        };
        if !set {
            if !frozen
                && crate::value::js_is_truthy(field(current.get_nanbox_f64(), b"configurable")) != 0
            {
                return Some(f64::from_bits(TAG_FALSE));
            }
            continue;
        }
        descriptor.set_nanbox_u64(crate::value::POINTER_TAG | super::js_object_alloc(0, 0) as u64);
        super::js_object_set_prototype_of(descriptor.get_nanbox_f64(), f64::from_bits(TAG_NULL));
        for name in [b"configurable".as_slice(), b"writable".as_slice()] {
            if name == b"writable" && !is_data {
                continue;
            }
            let text = scope.root_nanbox_u64(
                crate::value::STRING_TAG
                    | crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32) as u64,
            );
            super::js_object_set_field_by_name(
                (descriptor.get_nanbox_u64() & crate::value::POINTER_MASK)
                    as *mut super::ObjectHeader,
                (text.get_nanbox_u64() & crate::value::POINTER_MASK) as *const crate::StringHeader,
                f64::from_bits(TAG_FALSE),
            );
        }
        super::js_object_define_property(
            target.get_nanbox_f64(),
            key.get_nanbox_f64(),
            descriptor.get_nanbox_f64(),
        );
    }
    Some(if set {
        target.get_nanbox_f64()
    } else {
        f64::from_bits(TAG_TRUE)
    })
}
