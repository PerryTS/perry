use super::*;

const CLASS_LEXICAL_BINDING_KEY: &str = "#<perry:private-class-lexical-binding>";

/// Read/write storage for the outer mutable binding introduced by a class
/// declaration.  The class body's same-spelled inner binding is lowered
/// directly to its ClassRef and never reaches these helpers.
#[unsafe(no_mangle)]
pub extern "C" fn js_class_lexical_binding_get(class_ref: f64) -> f64 {
    let Some(class_id) = class_ref_id(class_ref) else {
        return class_ref;
    };
    class_own_static_field_value(class_id, CLASS_LEXICAL_BINDING_KEY).unwrap_or(class_ref)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_class_lexical_binding_set(class_ref: f64, value: f64) -> f64 {
    if let Some(class_id) = class_ref_id(class_ref) {
        class_dynamic_prop_root_store(class_id, CLASS_LEXICAL_BINDING_KEY, value);
    }
    value
}

/// Register a static field value on a class so `Cls.field` (when `Cls` is
/// accessed via dynamic dispatch — e.g. through an Any-typed local) finds
/// the value via the runtime path. Codegen calls this at module init for
/// every static field initializer in addition to writing the value to the
/// per-field module global. `global_slot` binds those two storage views so a
/// later computed/member write can update the cell used by direct reads.
/// Refs #420 / #618 followup / #9526. Static-field values are stored in
/// CLASS_DYNAMIC_PROPS keyed by class_id.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_class_register_static_field(
    class_id: u32,
    name_ptr: *const u8,
    name_len: usize,
    value: f64,
    global_slot: *mut f64,
) {
    if class_id == 0 || name_ptr.is_null() || name_len == 0 {
        return;
    }
    let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)) else {
        return;
    };
    class_register_declared_static_global_slot(class_id, name, global_slot);
    class_static_field_define(class_id, name, value);
    // DefineField: a static field is an ordinary writable, enumerable,
    // configurable own property — also when it replaces the class's
    // intrinsic `name` / `length`.
    crate::object::class_value::note_static_field_defined(class_id, name);
}

/// Define a static PRIVATE field as an `ENTRY_PRIVATE` slot of the class
/// function's bag. It never has a corresponding public property or alias.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_class_register_static_private_field(
    class_id: u32,
    name_ptr: *const u8,
    name_len: usize,
    value: f64,
    _global_slot: *mut f64,
) {
    if class_id == 0 || name_ptr.is_null() || name_len == 0 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let receiver = scope.root_nanbox_f64(crate::object::class_constructor_ref_value(class_id));
    let key = crate::string::js_string_from_bytes(name_ptr, name_len as u32);
    crate::object::field_get_set::define_static_private_field(
        receiver.get_nanbox_f64(),
        key,
        value.get_nanbox_f64(),
    );
}

/// Define a static PRIVATE field of a fresh class evaluation on its class
/// object, directly in the private namespace of its own shape.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_class_object_define_static_private(
    class_object: *mut crate::object::ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) {
    if key.is_null() {
        return;
    }
    crate::object::field_get_set::define_static_private_field(
        crate::value::js_nanbox_pointer(class_object as i64),
        key,
        value,
    );
}

/// Read a computed instance-field key resolved at ClassDefinitionEvaluation.
/// Fresh class values carry the hidden slot on their heap class object; plain
/// class references use the class-id static side table. The evaluation is the
/// one whose fields are being defined, not the receiver's most derived one: a
/// factory applied twice puts two evaluations of `class_id` in one chain. An
/// `undefined` receiver reads the key the definition has just stored: a member
/// of an earlier evaluation can be running, and that one's keys are its own.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_class_computed_field_key(
    receiver: f64,
    class_id: u32,
    name_ptr: *const u8,
    name_len: usize,
) -> f64 {
    if name_ptr.is_null() || name_len == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let owner = crate::object::class_env::js_class_env_current(receiver, class_id);
    if receiver.to_bits() != crate::value::TAG_UNDEFINED && is_class_object_value(owner) {
        let value = crate::object::js_object_get_own_field_or_undef(owner, name_ptr, name_len);
        if value.to_bits() != crate::value::TAG_UNDEFINED {
            return value;
        }
    }
    let bytes = std::slice::from_raw_parts(name_ptr, name_len);
    let Ok(name) = std::str::from_utf8(bytes) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    class_own_static_field_value(class_id, name)
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Compatibility entry points for HIR assembled by embedders. The prototype
/// is read before the value is stored; its ordinary [[Set]] owns the mutation.
pub(crate) fn class_prototype_set(class_id: u32, name: String, value_bits: u64) {
    class_prototype_set_bytes(class_id, name.as_bytes(), value_bits);
}

pub(crate) fn class_prototype_set_bytes(class_id: u32, name: &[u8], value_bits: u64) {
    // Prototype materialization below can allocate and move the source JS
    // string, so retain an owned exact-byte key across those safepoints.
    let name = name.to_vec();
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_u64(value_bits);
    // The holder an instance read walks (declared, else synthetic); a class
    // with neither builds its declared prototype.
    let proto = super::prototype_objects::class_holder_prototype(class_id);
    let proto = if proto.is_null() {
        class_decl_prototype_value(class_id)
    } else {
        crate::value::js_nanbox_pointer(proto as i64)
    };
    let proto = scope.root_nanbox_f64(proto);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key = crate::value::js_nanbox_string(key as i64);
    crate::proxy::js_put_value_set(
        proto.get_nanbox_f64(),
        key,
        value.get_nanbox_f64(),
        proto.get_nanbox_f64(),
        1,
    );
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_prototype_method(
    class_id: u32,
    name_ptr: *const u8,
    name_len: usize,
    value: f64,
) {
    if name_ptr.is_null() {
        return;
    }
    if let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)) {
        class_prototype_set(class_id, name.to_string(), value.to_bits());
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_get_function_prototype_method(
    func_value: f64,
    name_ptr: *const u8,
    name_len: usize,
) -> f64 {
    if name_ptr.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(js_function_prototype_value_for_read(func_value));
    let key = crate::string::js_string_from_bytes(name_ptr, name_len as u32);
    // `F.prototype` is any value the program stored there.
    super::super::field_get_set::get_field_by_name_of_value(proto.get_nanbox_f64(), key)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_register_function_prototype_method(
    func_value: f64,
    name_ptr: *const u8,
    name_len: usize,
    value: f64,
) -> u32 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let func = scope.root_nanbox_f64(func_value);
    let value = scope.root_nanbox_f64(value);
    let proto = scope.root_nanbox_f64(js_function_prototype_value_for_read(func.get_nanbox_f64()));
    if !name_ptr.is_null() {
        let key = crate::string::js_string_from_bytes(name_ptr, name_len as u32);
        crate::proxy::js_put_value_set(
            proto.get_nanbox_f64(),
            crate::value::js_nanbox_string(key as i64),
            value.get_nanbox_f64(),
            proto.get_nanbox_f64(),
            1,
        );
    }
    0
}
