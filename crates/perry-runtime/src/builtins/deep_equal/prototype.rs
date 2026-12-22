//! Whether two objects have different prototypes, by the rule of Node's
//! `objectComparisonStart`.

use super::{address, get, has_own, heap_type, identical, is_undefined, string};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

/// Node's `wellKnownConstructors`.
const WELL_KNOWN: &[&str] = &[
    "Array",
    "ArrayBuffer",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Boolean",
    "Buffer",
    "DataView",
    "Date",
    "Error",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "Function",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Map",
    "Number",
    "Object",
    "Promise",
    "RegExp",
    "Set",
    "String",
    "Symbol",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "WeakMap",
    "WeakSet",
];

pub(super) fn differs(a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
    if let (Some(left), Some(right)) = (token(a.get_nanbox_f64()), token(b.get_nanbox_f64())) {
        if left == right {
            return false;
        }
    }
    let scope = RuntimeHandleScope::new();
    let constructor = scope.root_nanbox_f64(get(a, "constructor"));
    let by_constructor = !is_undefined(constructor.get_nanbox_f64())
        && (!has_own(a, string("constructor")) || is_well_known(constructor.get_nanbox_f64()));
    if by_constructor {
        let other = get(b, "constructor");
        return !identical(constructor.get_nanbox_f64(), other);
    }
    let prototype = |object: &RuntimeHandle<'_>| {
        crate::object::js_object_get_prototype_of(object.get_nanbox_f64())
    };
    let left = scope.root_nanbox_f64(prototype(a));
    let right = prototype(b);
    !identical(left.get_nanbox_f64(), right)
}

/// Whether both read `Symbol.toStringTag` from the same built-in prototype.
pub(super) fn inherit_one_tag(a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
    let (left, right) = (a.get_nanbox_f64(), b.get_nanbox_f64());
    let symbol = crate::symbol::well_known_symbol("toStringTag");
    let symbol = crate::value::js_nanbox_pointer(symbol as i64);
    // SAFETY: live cells and a symbol cell.
    matches!(token(left), Some((_, 0)))
        && token(left) == token(right)
        && unsafe {
            !crate::symbol::js_object_has_own_symbol(left, symbol)
                && !crate::symbol::js_object_has_own_symbol(right, symbol)
        }
}

fn is_well_known(constructor: f64) -> bool {
    crate::object::identify_global_builtin_constructor(constructor)
        .is_some_and(|name| WELL_KNOWN.contains(&name))
}

/// What stands for the prototype of `value` without a property read: two
/// objects with one token have one prototype, while different tokens decide
/// nothing.
fn token(value: f64) -> Option<(u8, u64)> {
    let heap_type = heap_type(value)?;
    let addr = address(value);
    if let Some(prototype) = crate::object::prototype_chain::object_static_prototype(addr) {
        return Some((0, prototype));
    }
    if heap_type == crate::gc::GC_TYPE_MAP
        || heap_type == crate::gc::GC_TYPE_SET
        || crate::gc_type_is_array!(heap_type)
    {
        return Some((heap_type, 0));
    }
    if crate::gc_type_is_not_object!(heap_type) {
        return None;
    }
    // SAFETY: an object cell, by its heap type.
    let class_id = unsafe {
        if crate::object::shapes::cell_prototype_is_null(addr) {
            return Some((0, crate::value::TAG_NULL));
        }
        (*(addr as *const crate::object::ObjectHeader)).class_id
    };
    // An object literal carries the id of its layout, which no class is
    // registered under. An anonymous class is registered with an empty name.
    let is_class = class_id != 0 && crate::object::class_name_for_id(class_id).is_some();
    Some((heap_type, if is_class { u64::from(class_id) } else { 0 }))
}

#[cfg(test)]
mod tests {
    fn differ(left: f64, right: f64) -> bool {
        super::token(left) != super::token(right)
    }

    /// #4937: codegen gives object literals an unregistered layout-shape id in
    /// `class_id`, while a `{}`-born object mutated afterwards keeps 0. Both
    /// have Object.prototype — the prototype gate must not separate them.
    /// A class_id registered in CLASS_NAMES still marks a real constructor.
    #[test]
    fn unregistered_shape_id_normalizes_to_plain_object_prototype() {
        unsafe {
            let key = crate::string::js_string_from_bytes(b"x".as_ptr(), 1);

            // "literal": unregistered non-zero shape id.
            let lit = crate::object::js_object_alloc(424_242, 1);
            crate::object::js_object_set_field_by_name(lit, key, 1.0);
            let lit_v = crate::value::js_nanbox_pointer(lit as i64);

            // "{} then mutated": class_id 0.
            let dyn_obj = crate::object::js_object_alloc(0, 0);
            crate::object::js_object_set_field_by_name(dyn_obj, key, 1.0);
            let dyn_v = crate::value::js_nanbox_pointer(dyn_obj as i64);

            // registered class instance with the same body.
            let name = b"ProtoEqTestClass4937";
            crate::object::js_register_class_name(424_243, name.as_ptr(), name.len() as u32);
            let inst = crate::object::js_object_alloc(424_243, 1);
            crate::object::js_object_set_field_by_name(inst, key, 1.0);
            let inst_v = crate::value::js_nanbox_pointer(inst as i64);

            assert!(!differ(lit_v, dyn_v));
            assert!(differ(inst_v, lit_v));
            assert!(differ(inst_v, dyn_v));

            assert_eq!(
                crate::value::js_is_truthy(crate::builtins::js_util_is_deep_strict_equal(
                    lit_v, dyn_v
                )),
                1
            );
            assert_eq!(
                crate::value::js_is_truthy(crate::builtins::js_util_is_deep_strict_equal(
                    inst_v, dyn_v
                )),
                0
            );
        }
    }
}
