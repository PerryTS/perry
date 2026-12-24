//! #10848: a user replacement of a native namespace method (`console.error =
//! f`, `console[m] = f`) called through the dynamic dispatcher.
//!
//! Every READ of `console.error` already returns the replacement; the call must honour it too.

/// Call the native function a method VALUE of a native namespace names
/// (`const orig = fs[m]`). The value was read before any later replacement, so
/// it never looks the name up again: that would find the replacement, which
/// often calls this very value. `None` for any other receiver, and for a name
/// the ordinary object dispatch answers.
pub(crate) unsafe fn try_dispatch_namespace_method_value(
    receiver: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let value = crate::value::JSValue::from_bits(receiver.to_bits());
    if method_name_ptr.is_null() || !value.is_pointer() {
        return None;
    }
    let namespace = value.as_pointer::<crate::object::ObjectHeader>();
    if !crate::value::addr_class::is_above_handle_band(namespace as usize)
        || !crate::object::is_valid_obj_ptr(namespace as *const u8)
        || (*namespace).class_id != crate::object::NATIVE_MODULE_CLASS_ID
    {
        return None;
    }
    let name = std::str::from_utf8(std::slice::from_raw_parts(
        method_name_ptr as *const u8,
        method_name_len,
    ))
    .ok()?;
    if name.starts_with("__perry_")
        || crate::object::native_module::is_namespace_inherited_method(name)
    {
        return None;
    }
    Some(crate::object::dispatch_native_module_method(
        namespace, name, args_ptr, args_len,
    ))
}

/// Invoke a user replacement of `module.method_name` with the namespace as
/// `this`. `None` when the method was not replaced (or holds a non-callable),
/// so the caller dispatches to the native implementation.
pub(super) unsafe fn call_native_namespace_override(
    root_scope: &crate::gc::RuntimeHandleScope,
    namespace: f64,
    module: String,
    method_name: &str,
    args: &[f64],
) -> Option<f64> {
    let namespace_handle = root_scope.root_nanbox_f64(namespace);
    let args_handles = root_scope.root_nanbox_f64_slice(args);
    // Allocates (the probe key string): everything live is rooted above.
    let own = crate::object::native_module::native_namespace_user_value(&module, method_name)?;
    // A primitive (a deleted member reads `undefined`) is not callable.
    if !crate::value::JSValue::from_bits(own.to_bits()).is_pointer() {
        crate::closure::throw_not_callable();
    }
    if !crate::closure::is_closure_ptr(crate::value::js_nanbox_get_pointer(own) as usize) {
        return None;
    }
    let method_handle = root_scope.root_nanbox_f64(own);
    let bound = crate::closure::clone_closure_rebind_this(
        method_handle.get_nanbox_f64().to_bits(),
        namespace_handle.get_nanbox_f64(),
    );
    let bound_handle = root_scope.root_nanbox_f64(f64::from_bits(bound));

    let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args_handles);
    Some(crate::closure::native_call_value_this(
        bound_handle.get_nanbox_f64(),
        crate::closure::JsThis::from_f64(namespace_handle.get_nanbox_f64()),
        args.as_ptr(),
        args.len(),
    ))
}
