//! `ToPrimitive` of an array (`String(arr)`, `` `${arr}` ``, `"" + arr`,
//! `Number(arr)`, `obj[arr]`), and the method used for an explicit
//! `array.toString()` call site.
//!
//! Split out of `to_string.rs`, which sits at the 2000-line cap (#8480 series).

use super::to_string_class_ref::custom_to_primitive;
use super::to_string_primitive::ordinary_to_primitive_for_toprimitive;
use super::*;

/// `ToPrimitive(value, hint)` (ECMA-262 7.1.1) of an array; `None` when
/// `value` is not one. `hint`: 0 = default, 1 = number, 2 = string.
/// `to_primitive_ran`: the caller already looked for `@@toPrimitive`, or runs
/// an explicit `.toString()`, which never does.
///
/// An array of the canonical shape (`%Array.prototype%`, no own property
/// beyond its elements) with `%Array.prototype%` and `%Object.prototype%`
/// unwritten has no `@@toPrimitive`, a `valueOf` that returns the array, and
/// the built-in `toString` and `join` (23.1.3.36): its primitive is the
/// element join, and no property is looked up. Any other array reads each
/// method through `[[Get]]`, own properties first, then its chain. The
/// inherited built-in `toString` reads `join` the same way.
///
/// # Safety
/// `value` is a live value.
pub(crate) unsafe fn array_to_primitive(
    value: f64,
    hint: i32,
    to_primitive_ran: bool,
) -> Option<f64> {
    let header = crate::value::addr_class::pointer_value_header(value.to_bits())?;
    if !matches!(
        header.obj_type,
        crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY
    ) {
        return None;
    }
    // Resolving a lazy array materializes it, which can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    let resolved = |value: f64| {
        crate::array::clean_arr_ptr(
            (value.to_bits() & POINTER_MASK) as *const crate::array::ArrayHeader,
        )
    };
    let builtins_unwritten = || {
        crate::object::builtin_proto::pristine(crate::object::builtin_proto::BuiltinProto::Array)
    };
    let join = |array: *const crate::array::ArrayHeader| {
        let joined = crate::array::js_array_join(array, std::ptr::null());
        Some(crate::value::js_nanbox_string(joined as i64))
    };
    let array = resolved(value);
    if !array.is_null()
        && crate::array::array_has_plain_shape_resolved(array)
        && builtins_unwritten()
    {
        return join(array);
    }
    if !to_primitive_ran {
        let hint: &[u8] = match hint {
            1 => b"number",
            2 => b"string",
            _ => b"default",
        };
        if let Some(primitive) =
            custom_to_primitive(value_handle.get_nanbox_f64(), hint).primitive_or_throw()
        {
            return Some(primitive);
        }
    }
    // An own property that is no conversion method (tsc's `pos` and `end`)
    // leaves the built-in conversion in place, and so does a member added to
    // `%Array.prototype%`: `toString` and `join` there are locked (DEC 250),
    // an added `valueOf` is read for the number and default hints only. The
    // lookup above can run code, so the array is resolved again.
    let array = resolved(value_handle.get_nanbox_f64());
    let own = |name: &str| crate::array::array_named_property_has_by_name(array, name);
    if !array.is_null()
        && crate::array::array_has_default_prototype_resolved(array)
        && !crate::array::array_has_element_descriptors_resolved(array)
        && !own("toString")
        && !own("join")
        && (hint == 2 || (!own("valueOf") && builtins_unwritten()))
    {
        return join(array);
    }
    Some(ordinary_to_primitive_for_toprimitive(
        value_handle.get_nanbox_f64(),
        hint == 2,
    ))
}

/// Resolve and invoke the current `Array.prototype.toString` method for a
/// source-level `array.toString()` call. Static array lowering must not replace
/// this with `join(",")`: the prototype property is writable and its live value
/// (for example `Object.prototype.toString`) must win.
pub(crate) fn call_array_prototype_to_string_method(
    value: f64,
    arg_handles: &[crate::gc::RuntimeHandle<'_>],
) -> f64 {
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver_handle = scope.root_nanbox_f64(value);
        let key_handle = scope.root_string_ptr(crate::string::canonical_key(b"toString"));
        let prototype_handle =
            scope.root_nanbox_f64(crate::object::builtin_prototype_value("Array"));
        let prototype_bits = prototype_handle.get_nanbox_f64().to_bits();
        if (prototype_bits & TAG_MASK) != POINTER_TAG {
            crate::error::js_throw_type_error_not_a_function(
                std::ptr::null(),
                0,
                b"toString".as_ptr(),
                8,
            );
        }

        // #7341: the lookup can allocate (an accessor runs program code), so
        // the prototype address is rooted rather than held as a bare local and
        // both raw arguments are produced inside scoped borrows off their
        // roots.
        let prototype_ptr_handle = scope.root_raw_const_ptr(
            (prototype_bits & POINTER_MASK) as *const crate::object::ObjectHeader,
        );
        let method =
            prototype_ptr_handle.with_const_ptr::<crate::object::ObjectHeader, _>(|prototype| {
                key_handle.with_const_ptr::<crate::string::StringHeader, _>(|key| {
                    crate::object::js_object_get_field_by_name(prototype, key)
                })
            });
        let method_handle = scope.root_nanbox_u64(method.bits());
        if !crate::object::value_is_callable(method_handle.get_nanbox_f64()) {
            crate::error::js_throw_type_error_not_a_function(
                std::ptr::null(),
                0,
                b"toString".as_ptr(),
                8,
            );
        }

        let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
        crate::closure::native_call_value_this(
            method_handle.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(receiver_handle.get_nanbox_f64()),
            args.as_ptr(),
            args.len(),
        )
    }
}

/// Execute the generic `Array.prototype.toString` algorithm for a call-site
/// receiver. Kept here so both the reflective prototype thunk and the native
/// array method dispatcher use the same live `join` lookup and intrinsic
/// Object-toString fallback.
pub(crate) fn array_prototype_to_string(value: f64) -> f64 {
    let value_kind = JSValue::from_bits(value.to_bits());
    if value_kind.is_undefined() || value_kind.is_null() {
        crate::object::has_own_helpers::throw_to_object_nullish_type_error();
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_handle = scope.root_nanbox_f64(value);
    let join = unsafe {
        crate::object::native_call_method::cell_method_get(&receiver_handle, "join").unwrap_or_else(
            || {
                crate::value::js_get_property(
                    receiver_handle.get_nanbox_f64(),
                    b"join".as_ptr() as i64,
                    b"join".len() as i64,
                )
            },
        )
    };
    let join_handle = scope.root_nanbox_f64(join);
    if !crate::object::value_is_callable(join_handle.get_nanbox_f64()) {
        return unsafe { crate::object::js_object_to_string(receiver_handle.get_nanbox_f64()) };
    }

    unsafe {
        crate::closure::native_call_value_this(
            join_handle.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(receiver_handle.get_nanbox_f64()),
            std::ptr::null(),
            0,
        )
    }
}
