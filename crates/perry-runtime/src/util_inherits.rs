//! `util.inherits(constructor, superConstructor)`.

use crate::closure::ClosureHeader;
use crate::object::{ObjectHeader, PropertyAttrs};
use crate::value::JSValue;

const TAG_UNDEFINED_F64: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);

fn named_key(name: &[u8]) -> *const crate::string::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn invalid_arg_type(name: &str, expected: &str, value: f64) -> ! {
    let received = crate::fs::validate::describe_received(value);
    let message =
        format!("The \"{name}\" argument must be of type {expected}. Received {received}");
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn invalid_super_prototype(value: f64) -> ! {
    let received = crate::fs::validate::describe_received(value);
    let message =
        format!("The \"superCtor.prototype\" property must be of type object. Received {received}");
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn is_nullish(value: f64) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    jv.is_null() || jv.is_undefined()
}

fn closure_ptr(value: f64) -> usize {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return 0;
    }
    let ptr = jv.as_pointer::<ClosureHeader>() as usize;
    if ptr >= 0x1000 && crate::closure::is_closure_ptr(ptr) {
        ptr
    } else {
        0
    }
}

fn object_ptr(value: f64) -> *mut ObjectHeader {
    let jv = JSValue::from_bits(value.to_bits());
    let ptr = if jv.is_pointer() {
        jv.as_pointer::<ObjectHeader>() as *mut ObjectHeader
    } else {
        let bits = value.to_bits();
        if bits != 0 && bits <= crate::value::POINTER_MASK && bits > 0x10000 {
            bits as *mut ObjectHeader
        } else {
            std::ptr::null_mut()
        }
    };
    if ptr.is_null() || crate::closure::is_closure_ptr(ptr as usize) {
        return std::ptr::null_mut();
    }
    if crate::object::is_valid_obj_ptr(ptr as *const u8) {
        ptr
    } else {
        std::ptr::null_mut()
    }
}

fn get_property(value: f64, name: &[u8]) -> f64 {
    unsafe { crate::value::js_get_property(value, name.as_ptr() as i64, name.len() as i64) }
}

fn ensure_function_prototype(value: f64) -> f64 {
    let current = get_property(value, b"prototype");
    if current.to_bits() != crate::value::TAG_UNDEFINED {
        return current;
    }
    let cptr = closure_ptr(value);
    if cptr != 0 {
        let proto = crate::object::ensure_function_prototype_object(value);
        if !proto.is_null() {
            return crate::value::js_nanbox_pointer(proto as i64);
        }
    }
    // Anything else keeps what its `prototype` read gave: Node's
    // `util.inherits` reads `superCtor.prototype` and throws when it is
    // undefined. A callable module export such as `require('stream')` is the
    // constructor itself and has its realm prototype; a module namespace
    // object (`require('util')`) has none and gains none here.
    current
}

fn set_super_property(ctor: f64, super_ctor: f64) {
    // Declared classes are INT32-tagged constructor refs rather than closure
    // or ObjectHeader pointers. Store super_ in the constructor-side static
    // property table, matching Object.defineProperty(C, "super_", ...).
    if let Some(class_id) = crate::object::class_ref_id(ctor) {
        crate::object::class_dynamic_prop_root_store(class_id, "super_", super_ctor);
        crate::object::class_static_set_defined_attrs(class_id, "super_", true, false, true);
        return;
    }
    let key = named_key(b"super_");
    let attrs = PropertyAttrs::new(true, false, true);
    let ctor_closure = closure_ptr(ctor);
    if ctor_closure != 0 {
        crate::closure::closure_set_dynamic_prop(ctor_closure, "super_", super_ctor);
        crate::object::set_property_attrs(ctor_closure, "super_".to_string(), attrs);
        return;
    }

    let obj = object_ptr(ctor);
    if obj.is_null() {
        crate::object::throw_object_type_error(b"Object.defineProperty called on non-object");
    }
    crate::object::js_object_set_field_by_name(obj, key, super_ctor);
    crate::object::set_property_attrs(obj as usize, "super_".to_string(), attrs);
}

/// `util.inherits(constructor, superConstructor)` -> undefined.
///
/// Node lib/util.js `inherits`: reads both `prototype`s, keeps `superCtor`
/// in `ctor.super_` and sets the [[Prototype]] of `ctor.prototype` to
/// `superCtor.prototype` (Object.setPrototypeOf); it calls nothing of the
/// program's.
crate::realm_decl! { "node:sys.inherits", effects = { reads(field(arg(0), prototype), field(arg(1), prototype)); stores(arg(1) -> field(arg(0), super_)); sets_proto(field(arg(0), prototype), field(arg(1), prototype)); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_inherits(ctor: f64, super_ctor: f64) -> f64 {
    if is_nullish(ctor) {
        invalid_arg_type("ctor", "function", ctor);
    }
    if is_nullish(super_ctor) {
        invalid_arg_type("superCtor", "function", super_ctor);
    }

    let super_proto = ensure_function_prototype(super_ctor);
    if JSValue::from_bits(super_proto.to_bits()).is_undefined() {
        invalid_super_prototype(super_proto);
    }

    let ctor_proto = ensure_function_prototype(ctor);
    set_super_property(ctor, super_ctor);
    crate::object::js_object_set_prototype_of(ctor_proto, super_proto);

    TAG_UNDEFINED_F64
}
