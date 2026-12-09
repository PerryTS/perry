//! Class method identity for native embedders.
use super::*;
use crate::closure::{self, ClosureHeader, JsFunctionInfo};
use crate::object::native_call_method::class_holder::{
    chain_method, class_instance_prototype_built, name_is_not_a_prototype_method, ChainMethod,
    MethodKey,
};

/// The captured target at slot 3 is the callable both dispatch and source inspection use.
/// Slots 0..3 retain the receiver and the stable method name for Function reflection.
pub(super) static HOST_CLASS_METHOD_INFO: JsFunctionInfo =
    unsafe { JsFunctionInfo::from_code(closure::BOUND_METHOD_FUNC_PTR, 0) };

fn existing_method(start: *const ObjectHeader, name: &[u8]) -> Option<(u64, usize)> {
    if name_is_not_a_prototype_method(name) {
        return None;
    }
    unsafe {
        crate::value::addr_class::try_read_tracked_gc_header_of_type(
            start as usize,
            crate::gc::GC_TYPE_OBJECT,
        )?;
        let ChainMethod::Data { value, .. } = chain_method(start, &MethodKey::bytes(name)) else {
            return None;
        };
        let (body, ..) = class_method_value_target(value)?;
        Some((value, body))
    }
}

fn existing_holder(class_id: u32) -> Option<*const ObjectHeader> {
    if class_id == 0 || !crate::object::is_class_id_registered(class_id) {
        return None;
    }
    let id = crate::object::class_registry::decl_prototype_identity_id(class_id);
    let value = JSValue::from_bits(crate::object::class_holder_word_selected(id));
    value
        .is_pointer()
        .then(|| value.as_pointer::<ObjectHeader>())
}

/// Inspect a materialized prototype data method without invoking JS.
pub fn existing_class_method_body_code_v2(class_id: u32, name: &str) -> Option<usize> {
    existing_method(existing_holder(class_id)?, name.as_bytes()).map(|(_, code)| code)
}

pub(super) fn captured_method(receiver: f64, name: &[u8]) -> Option<u64> {
    let value = JSValue::from_bits(receiver.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let obj = value.as_pointer::<ObjectHeader>();
    unsafe {
        crate::value::addr_class::try_read_tracked_gc_header_of_type(
            obj as usize,
            crate::gc::GC_TYPE_OBJECT,
        )?;
    }
    let holder = if class_prototype_object_id(receiver).is_some() {
        obj
    } else {
        if !unsafe { crate::object::shapes::receiver_has_class_identity(obj) }
            || class_registry::is_class_object_value(receiver)
        {
            return None;
        }
        unsafe { class_instance_prototype_built(obj) }
    };
    existing_method(holder, name).map(|(value, _)| value)
}

pub(crate) fn target(closure: *const ClosureHeader, info: &JsFunctionInfo) -> Option<f64> {
    if !std::ptr::eq(info, &HOST_CLASS_METHOD_INFO)
        || unsafe { closure::real_capture_count((*closure).capture_count) } != 4
    {
        return None;
    }
    Some(closure::js_closure_get_capture_f64(closure, 3))
}

pub(crate) fn definition_info(
    closure: *const ClosureHeader,
    info: &'static JsFunctionInfo,
) -> Option<&'static JsFunctionInfo> {
    let Some(value) = target(closure, info) else {
        return Some(info);
    };
    let target = JSValue::from_bits(value.to_bits());
    if !target.is_pointer() {
        return None;
    }
    closure::closure_info(target.as_pointer::<ClosureHeader>())
}

/// Return the compiled body called by a runtime-made method or accessor.
///
/// # Safety
/// The caller holds a live, validated closure or a null pointer.
pub unsafe fn runtime_function_body_code_v1(closure: *const ClosureHeader) -> Option<usize> {
    let info = closure::closure_info(closure)?;
    if let Some(method) = target(closure, info) {
        return class_method_value_target(method.to_bits()).map(|m| m.0);
    }
    if std::ptr::eq(info, &NATIVE_CLASS_METHOD_INFO) {
        return class_method_entry_source_func_ptr(closure);
    }
    if let Some(code) = crate::object::class_accessor_source_func_ptr(closure) {
        return Some(code);
    }
    if info.code == closure::BOUND_METHOD_FUNC_PTR
        && closure::real_capture_count((*closure).capture_count) == 5
        && closure::js_closure_get_capture_ptr(closure, 1) as *const u8
            == SYMBOL_BOUND_METHOD_NAME.as_ptr()
    {
        let code = closure::js_closure_get_capture_ptr(closure, 3) as usize;
        return (code != 0).then_some(code);
    }
    None
}

/// The compiled author body behind a reified method handle, from the handle
/// alone: the body [`runtime_function_body_code_v1`] names, or, for a canonical
/// method value (capture 0 a registered class prototype-ref, then the method
/// name and its length), the body the class holds for that name. `None` for a
/// handle with no authored body: a native namespace member (`console.log`), a
/// by-name static reification, a malformed representation. Allocates nothing
/// and runs no JS.
///
/// # Safety
/// The caller holds a live, validated closure.
pub unsafe fn bound_method_authored_code_v1(closure: *const ClosureHeader) -> Option<usize> {
    if let Some(code) = runtime_function_body_code_v1(closure) {
        return Some(code);
    }
    if closure::closure_info(closure)?.code != closure::BOUND_METHOD_FUNC_PTR
        || closure::real_capture_count((*closure).capture_count) != 3
    {
        return None;
    }
    let owner = closure::js_closure_get_capture_bits(closure, 0);
    if owner & 0xffff_ffff_0000_0000 != 0x7ffe_0001_0000_0000 {
        return None;
    }
    let class_id = owner as u32;
    if class_id == 0 || !crate::object::is_class_id_registered(class_id) {
        return None;
    }
    let name = closure::js_closure_get_capture_ptr(closure, 1) as *const u8;
    let length = closure::js_closure_get_capture_ptr(closure, 2) as usize;
    if name.is_null() || length == 0 || length > u32::MAX as usize {
        return None;
    }
    let name = std::str::from_utf8(std::slice::from_raw_parts(name, length)).ok()?;
    existing_class_method_body_code_v2(class_id, name)
}
