//! `ToPrimitive` for INT32-tagged constructor ClassRefs (#9125).
//!
//! Split out of `to_string.rs`, which sits at the 2000-line cap. ClassRefs are
//! objects at the language level but are not pointer-tagged in Perry, so the
//! generic pointer-only coercion ladders cannot discover them; this module is
//! the one place that representation exception lives.

use super::to_string_primitive::{
    is_primitive_value, ordinary_to_primitive_for_toprimitive, throw_cannot_convert_to_primitive,
};
use super::*;
use crate::object::field_get_set::runtime_read_site::{self, Key};

/// `ToPrimitive` step 1.b (§7.1.1): the `@@toPrimitive` method's outcome.
pub(crate) enum CustomToPrimitiveOutcome {
    /// `@@toPrimitive` is undefined or null: OrdinaryToPrimitive runs.
    Absent,
    Primitive(f64),
    /// GetMethod found a value that is not callable.
    NotCallable(f64),
    /// The method returned an object.
    ObjectResult,
}

impl CustomToPrimitiveOutcome {
    /// The primitive, or `None` when the method is absent; throws the
    /// TypeError Node throws for the other two outcomes.
    pub(crate) fn primitive_or_throw(self) -> Option<f64> {
        match self {
            CustomToPrimitiveOutcome::Absent => None,
            CustomToPrimitiveOutcome::Primitive(p) => Some(p),
            CustomToPrimitiveOutcome::NotCallable(method) => {
                crate::array::throw_value_not_a_function(method)
            }
            CustomToPrimitiveOutcome::ObjectResult => throw_cannot_convert_to_primitive(),
        }
    }
}
pub(crate) unsafe fn custom_to_primitive(value: f64, hint: &[u8]) -> CustomToPrimitiveOutcome {
    let to_primitive = crate::symbol::well_known_symbol("toPrimitive");
    let is_absent = |method: f64| {
        let method = JSValue::from_bits(method.to_bits());
        method.is_undefined() || method.is_null()
    };
    let listed = runtime_read_site::layout_data(value, Key::Symbol(to_primitive as usize));
    if listed.is_some_and(is_absent) {
        return CustomToPrimitiveOutcome::Absent;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    let method = listed.unwrap_or_else(|| {
        let sym_value = f64::from_bits(POINTER_TAG | (to_primitive as u64 & POINTER_MASK));
        crate::symbol::js_object_get_symbol_property(value_handle.get_nanbox_f64(), sym_value)
    });
    if is_absent(method) {
        return CustomToPrimitiveOutcome::Absent;
    }

    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        if !crate::object::value_is_callable(method) {
            return CustomToPrimitiveOutcome::NotCallable(method);
        }
        let method = scope.root_nanbox_f64(method);
        let hint = crate::string::js_string_from_bytes(hint.as_ptr(), hint.len() as u32);
        let hint = scope.root_nanbox_f64(crate::value::js_nanbox_string(hint as i64));
        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        let result = crate::object::host_global::call_function(
            method.get_nanbox_f64(),
            value_handle.get_nanbox_f64(),
            &[hint.get_nanbox_f64()],
        );
        return if is_primitive_value(result) {
            CustomToPrimitiveOutcome::Primitive(result)
        } else {
            CustomToPrimitiveOutcome::ObjectResult
        };
    }

    let method_tag = method.to_bits() & 0xFFFF_0000_0000_0000;
    if !crate::value::is_reference_bits(method_tag) {
        return CustomToPrimitiveOutcome::NotCallable(method);
    }
    // #10510: `Date.prototype[Symbol.toPrimitive]` is `OrdinaryToPrimitive`
    // with the hint-selected order; run it without materializing the hint
    // string or entering the native call path.
    if crate::object::date_proto_thunks::is_builtin_date_to_primitive_call(
        method,
        value_handle.get_nanbox_f64(),
    ) {
        return CustomToPrimitiveOutcome::Primitive(ordinary_to_primitive_for_toprimitive(
            value_handle.get_nanbox_f64(),
            hint != b"number",
        ));
    }
    let method_handle = scope.root_nanbox_f64(method);
    let hint_ptr = crate::string::js_string_from_bytes(hint.as_ptr(), hint.len() as u32);
    let hint_handle = scope.root_string_ptr(hint_ptr);
    // Scoped: the tag combine below allocates nothing, so the pointer cannot
    // go stale inside the closure (#7341).
    let hint = hint_handle.with_const_ptr(|p: *const crate::string::StringHeader| {
        f64::from_bits(STRING_TAG | (p as u64 & POINTER_MASK))
    });
    let receiver = value_handle.get_nanbox_f64();
    let method = method_handle.get_nanbox_f64();
    let result = if crate::proxy_hooks::proxy_is_proxy(method) == 1 {
        if !crate::proxy_hooks::proxy_wraps_callable(method) {
            return CustomToPrimitiveOutcome::NotCallable(method);
        }
        crate::proxy_hooks::call_proxy_value_with_this(method, receiver, &[hint])
    } else {
        let method_ptr = (method.to_bits() & POINTER_MASK) as usize;
        if !crate::closure::is_closure_ptr(method_ptr) {
            return CustomToPrimitiveOutcome::NotCallable(method);
        }
        crate::closure::native_call_value_this(
            method,
            crate::closure::JsThis::from_f64(receiver),
            &hint,
            1,
        )
    };

    if is_primitive_value(result) {
        CustomToPrimitiveOutcome::Primitive(result)
    } else {
        CustomToPrimitiveOutcome::ObjectResult
    }
}
/// Run full `ToPrimitive` for an INT32-tagged constructor ClassRef.
///
/// ClassRefs are objects at the language level but are not pointer-tagged in
/// Perry, so the generic pointer-only coercion ladders cannot safely discover
/// them. Keep the representation exception in one place: consult the static
/// `Symbol.toPrimitive` hook first, then perform the ordinary Function-object
/// `valueOf`/`toString` sequence with the hint-mandated ordering.
pub(crate) unsafe fn class_ref_to_primitive(value: f64, hint: i32) -> f64 {
    let (hint_name, string_first): (&[u8], bool) = match hint {
        1 => (b"number", false),
        2 => (b"string", true),
        _ => (b"default", false),
    };
    custom_to_primitive(value, hint_name)
        .primitive_or_throw()
        .unwrap_or_else(|| ordinary_to_primitive_for_toprimitive(value, string_first))
}
