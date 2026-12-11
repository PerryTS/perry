use super::construct::{is_arrow_function_value, is_callable_function_value};
use super::*;

/// Does this function have an own `.prototype` slot? This intentionally does
/// not materialize the prototype, so `hasOwnProperty` cannot freeze its attrs.
/// A builtin constructor whose family declares `no_prototype` (the Proxy
/// constructor, ECMA-262 28.2): a constructor with no own `prototype`, so the
/// ordinary function's own-from-birth `prototype` does not apply. The fact is
/// the closure header's constructor identity and its declaration.
fn builtin_constructor_without_prototype(func_value: f64) -> bool {
    crate::object::constructor_identity(func_value)
        .is_some_and(|identity| identity.declaration().no_prototype)
}

pub(crate) fn function_would_have_own_prototype(func_value: f64) -> bool {
    if !is_callable_function_value(func_value)
        || is_arrow_function_value(func_value)
        || is_plain_async_function_value(func_value)
        || is_bound_function_value(func_value)
    {
        return false;
    }
    let jv = crate::value::JSValue::from_bits(func_value.to_bits());
    // A generator or async generator function is not a constructor, yet it
    // owns `prototype` (ECMA-262 15.5.4 / 15.6.4, also as a method): its
    // info carries FN_NON_CONSTRUCTOR, so it answers before that test.
    if jv.is_pointer()
        && crate::closure::is_closure_ptr(jv.as_pointer::<u8>() as usize)
        && unsafe {
            crate::closure::props::closure_has_generator_body(
                jv.as_pointer::<crate::closure::ClosureHeader>(),
            )
        }
    {
        return true;
    }
    if super::super::native_module::builtin_closure_is_non_constructable_value(func_value)
        || builtin_constructor_without_prototype(func_value)
    {
        return false;
    }
    if jv.is_pointer() {
        let ptr = jv.as_pointer::<crate::closure::ClosureHeader>();
        if crate::closure::closure_is_bound_method(ptr)
            && !super::super::native_module::bound_native_callable_is_constructor_value(func_value)
        {
            return false;
        }
    }
    true
}

pub(crate) fn ordinary_function_prototype_value_for_read(func_value: f64) -> Option<f64> {
    if !is_callable_function_value(func_value)
        || is_arrow_function_value(func_value)
        || is_plain_async_function_value(func_value)
        || is_bound_function_value(func_value)
    {
        return None;
    }
    // Bound native class exports are constructors; ordinary bound methods are
    // not. Constructor exports own their prototype in the same property bag.
    let jv = crate::value::JSValue::from_bits(func_value.to_bits());
    if jv.is_pointer() {
        let cptr = jv.as_pointer::<crate::closure::ClosureHeader>();
        if !cptr.is_null()
            && crate::value::addr_class::is_plausible_heap_addr(cptr as usize)
            && crate::closure::closure_is_bound_method(cptr)
        {
            if super::super::native_module::builtin_closure_is_non_constructable_value(func_value) {
                return None;
            }
            let is_native_class_export =
                super::super::native_module::bound_native_callable_is_constructor_value(func_value);
            if !is_native_class_export {
                return None;
            }
        }
    }
    if super::super::native_module::builtin_closure_is_non_constructable_value(func_value)
        || builtin_constructor_without_prototype(func_value)
    {
        return None;
    }
    let proto = ensure_function_prototype_object(func_value);
    (!proto.is_null()).then(|| crate::value::js_nanbox_pointer(proto as i64))
}

// Bound functions may be constructible, but never synthesize an own
// `prototype`. In particular, wrapping one in a Proxy must not invent the
// prototype that OrdinaryHasInstance then observes (#10364).
fn is_bound_function_value(func_value: f64) -> bool {
    let value = crate::value::JSValue::from_bits(func_value.to_bits());
    value.is_pointer()
        && crate::closure::get_valid_func_ptr(value.as_pointer::<crate::closure::ClosureHeader>())
            == crate::closure::BOUND_FUNCTION_FUNC_PTR
}

fn is_plain_async_function_value(func_value: f64) -> bool {
    let jv = crate::value::JSValue::from_bits(func_value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    let ptr = jv.as_pointer::<crate::closure::ClosureHeader>();
    if ptr.is_null() || !crate::value::addr_class::is_plausible_heap_addr(ptr as usize) {
        return false;
    }
    crate::closure::closure_info(ptr).is_some_and(|info| {
        crate::closure::info_has(info, crate::closure::FN_ASYNC)
            && !crate::closure::info_has(info, crate::closure::FN_GENERATOR)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_function_prototype_value_for_read(func_value: f64) -> f64 {
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let jv = crate::value::JSValue::from_bits(func_value.to_bits());
    if !jv.is_pointer() {
        return undef;
    }
    let ptr = jv.as_pointer() as *const crate::closure::ClosureHeader;
    if ptr.is_null() || !crate::value::addr_class::is_plausible_heap_addr(ptr as usize) {
        return undef;
    }
    unsafe {
        if !crate::closure::closure_kind_probe(ptr as usize) {
            return undef;
        }
    }
    let closure_addr = ptr as usize;
    if let Some(proto) = unsafe { crate::closure::props::prototype_slot_value(closure_addr) } {
        return proto;
    }
    if crate::closure::closure_is_key_deleted(closure_addr, "prototype") {
        return undef;
    }
    // The Get can run a kind-prototype getter, or build the kind intrinsic, and
    // collect: retain the function across it and reload it for the fallbacks.
    let scope = crate::gc::RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(func_value);
    let dynamic = crate::closure::closure_get_dynamic_prop(closure_addr, "prototype");
    if dynamic.to_bits() != crate::value::TAG_UNDEFINED {
        return dynamic;
    }
    let func_value = function.get_nanbox_f64();
    let closure_addr = crate::value::js_nanbox_get_pointer(func_value) as usize;
    if let Some(proto) = generator_function_prototype_of(closure_addr) {
        return proto;
    }
    ordinary_function_prototype_value_for_read(func_value).unwrap_or(undef)
}
