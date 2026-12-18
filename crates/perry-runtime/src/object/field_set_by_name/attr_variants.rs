//! `js_object_set_field_by_name` variants for a non-default property
//! attribute (a non-enumerable definition for derived-class
//! `super(message)`, non-configurable for `globalThis` declaration bindings).
//! Split out of `object/field_set_by_name.rs` (issue #7402) — pure
//! relocation, no logic changes.

use super::*;

/// Define `obj[key] = value` as a non-enumerable (but writable + configurable)
/// own data property. Used by derived-class `super(message)` into a built-in
/// `Error`/`NativeError`: the spec installs `message` with
/// CreateNonEnumerableDataPropertyOrThrow, a definition, so an inherited
/// `message` accessor never runs (#16411) and an ordinary assignment's
/// enumerable default never applies. (Test262
/// subclass/.../NativeError/*-message.)
#[unsafe(no_mangle)]
pub extern "C" fn js_object_set_field_by_name_nonenum(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) {
    // Class refs, handle-band values and foreign cells have no ordinary
    // definition path; `set_field_by_name`'s own routing stores for them.
    let bits = obj as u64;
    if crate::object::class_value::class_ref_ptr_word(bits).is_some()
        || crate::value::addr_class::is_handle_band(obj as usize)
        || key.is_null()
        || !crate::object::is_valid_obj_ptr(obj as *const u8)
    {
        js_object_set_field_by_name(obj, key, value);
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    let descriptor = crate::object::object_ops::DescView::data(&scope, value, true, false, true);
    unsafe {
        if !crate::object::object_ops::define_own_property_decoded(
            &scope,
            &receiver,
            &key,
            &descriptor,
        ) {
            crate::object::object_ops::throw_definition_rejected(&scope, &receiver, &key);
        }
    }
}

/// Set `obj[key] = value` as a non-configurable (but writable + enumerable)
/// own data property. Used for `globalThis`'s reflection of a Script's
/// top-level `function`/`var` declarations: GlobalDeclarationInstantiation's
/// `CreateGlobalFunctionBinding`/`CreateGlobalVarBinding` call with `D = false`
/// (unlike sloppy-eval's Annex B.3.3.3 path, which uses `D = true` and already
/// has its own `Object.defineProperty` HIR synthesis in
/// `global_eval_hoist.rs`) — an ordinary assignment would instead create a
/// configurable property. Called once at program start before any user
/// statement runs, so there's no pre-existing descriptor to preserve or
/// `CanDeclareGlobalFunction`/`CanDeclareGlobalVar` extensibility check to
/// replicate here (test262 `language/global-code/decl-func.js`).
#[unsafe(no_mangle)]
pub extern "C" fn js_object_set_field_by_name_nonconfigurable(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) {
    js_object_set_field_by_name(obj, key, value);
    let bits = obj as u64;
    if crate::object::class_value::class_ref_ptr_word(bits).is_some()
        || crate::value::addr_class::is_handle_band(obj as usize)
        || key.is_null()
    {
        return;
    }
    unsafe {
        if !crate::object::is_valid_obj_ptr(obj as *const u8) {
            return;
        }
        let name_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let name_len = (*key).byte_len as usize;
        if let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)) {
            crate::object::set_property_attrs(
                obj as usize,
                name.to_string(),
                crate::object::PropertyAttrs::new(true, true, false),
            );
        }
    }
}

#[cfg(test)]
mod nonenum_define_tests;
