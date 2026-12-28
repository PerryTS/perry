use super::string_methods::Dispatch;
use super::*;
use crate::feature_hooks::Hook;

#[cfg(test)]
mod declared_tests;

/// Whether `method` is a backing-store collection method for a `class … extends
/// Map/Set` instance whose backing is `backing`. Map-only vs Set-only methods
/// are kept distinct (mirrors the codegen `is_collection_method_for_kind`). The
/// iterator names (`Symbol.iterator`/`@@iterator`) are included so spreading a
/// subclass instance still routes through the backing iterator. Anything else
/// (Object.prototype methods, user methods) must NOT be redirected.
fn is_backed_collection_method(
    backing: super::super::map_set_subclass::CollectionBacking,
    method: &str,
) -> bool {
    let shared = matches!(
        method,
        "has"
            | "delete"
            | "clear"
            | "forEach"
            | "keys"
            | "values"
            | "entries"
            | "Symbol.iterator"
            | "@@iterator"
    );
    match backing {
        super::super::map_set_subclass::CollectionBacking::Map(_) => {
            shared
                || matches!(
                    method,
                    "get" | "set" | "getOrInsert" | "getOrInsertComputed"
                )
        }
        super::super::map_set_subclass::CollectionBacking::Set(_) => shared || method == "add",
    }
}

/// A method the receiver's prototype chain declares in user code (a
/// `class X extends Map` override) is what `obj.get(k)` calls; the collection
/// arms only answer for the inherited builtins.
pub(super) unsafe fn call_inherited_user_method(
    root_scope: &crate::gc::RuntimeHandleScope,
    object: f64,
    method_name: &str,
    args: impl FnOnce() -> Vec<f64>,
) -> Option<f64> {
    let addr = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    let key = crate::string::js_string_from_bytes(method_name.as_ptr(), method_name.len() as u32);
    if key.is_null() {
        return None;
    }
    let method = super::super::prototype_chain::resolve_inherited_field(addr, key)?;
    if !crate::array::value_is_own_user_method(f64::from_bits(method.bits()), method_name) {
        return None;
    }
    let method = root_scope.root_nanbox_f64(f64::from_bits(method.bits()));
    let receiver = root_scope.root_nanbox_f64(object);
    let bound = crate::closure::clone_closure_rebind_this(
        method.get_nanbox_u64(),
        receiver.get_nanbox_f64(),
    );
    let args = args();
    Some(crate::closure::native_call_value_this(
        f64::from_bits(bound),
        crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
        args.as_ptr(),
        args.len(),
    ))
}

/// The name of the member that `method` calls on a Map (`is_map`) or a Set:
/// the default iterator's two names reach the dispatcher from a bound
/// `obj[Symbol.iterator]` (`js_class_method_bind`) and are those of `entries`
/// and `values`.
fn member_name(is_map: bool, method: &str) -> &str {
    match method {
        "Symbol.iterator" | "@@iterator" if is_map => "entries",
        "Symbol.iterator" | "@@iterator" => "values",
        _ => method,
    }
}

/// #11915: a method call on a Map or a Set is an ordinary one: the receiver's
/// real `Get`, whose chain reaches `Object.prototype`, never a silent
/// `undefined`. `size` is an accessor of the prototype, whose Number is not
/// callable.
pub(super) unsafe fn call_collection_member(
    object: f64,
    key: &super::class_holder::MethodKey<'_>,
    method_name: &str,
    args: impl FnOnce() -> Vec<f64>,
) -> Option<f64> {
    if !JSValue::from_bits(object.to_bits()).is_pointer() {
        return None;
    }
    let addr = (object.to_bits() & crate::value::POINTER_MASK) as usize;
    if !crate::value::addr_class::is_above_handle_band(addr) {
        return None;
    }
    let is_map = crate::map::is_registered_map(addr);
    if !is_map && !crate::set::is_registered_set(addr) {
        return None;
    }
    Some(
        crate::object::builtin_proto::call_unknown_collection_method(
            object,
            member_name(is_map, method_name).as_bytes(),
            &args(),
            key.callee_text,
        ),
    )
}

/// perry installs collection dispatch and the constructors unless the program names no collection
/// (`optimized_libs::features`).
static DISPATCH: Hook<Dispatch> = Hook::empty();

pub(crate) fn install() {
    crate::perry_install_once!({
        DISPATCH.set(dispatch_map_set_installed);
        crate::collection_hook_slots::install_constructors(
            crate::object::class_registry::construct_collection,
            crate::object::collection_proto_thunks::install_collection_proto_methods,
            crate::object::global_this::install_map_statics,
        );
    });
}

pub(super) unsafe fn dispatch_map_set(
    root_scope: &crate::gc::RuntimeHandleScope,
    object_handle: &crate::gc::RuntimeHandle,
    arg_handles: &[crate::gc::RuntimeHandle],
    object: f64,
    method_name: &str,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    DISPATCH.get().and_then(|dispatch| {
        dispatch(
            root_scope,
            object_handle,
            arg_handles,
            object,
            method_name,
            method_name_ptr,
            method_name_len,
            args_ptr,
            args_len,
        )
    })
}

unsafe fn dispatch_map_set_installed(
    root_scope: &crate::gc::RuntimeHandleScope,
    object_handle: &crate::gc::RuntimeHandle,
    arg_handles: &[crate::gc::RuntimeHandle],
    object: f64,
    method_name: &str,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let refreshed_args = || crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
    let _ = (root_scope, object_handle, args_ptr, args_len);
    let _ = (method_name_ptr, method_name_len);
    // An instance of `class X extends Map | Set` that holds its collection in a
    // field: the member its chain finds, an override or the built-in one, runs
    // with the instance as its receiver. Any other name is the class's own or
    // `Object.prototype`'s, which the later arms find.
    if let Some(backing) = super::super::map_set_subclass::subclass_backing_of(object) {
        if !is_backed_collection_method(backing, method_name) {
            return None;
        }
        let is_map = matches!(
            backing,
            super::super::map_set_subclass::CollectionBacking::Map(_)
        );
        return Some(
            crate::object::builtin_proto::call_unknown_collection_method(
                object,
                member_name(is_map, method_name).as_bytes(),
                &refreshed_args(),
                std::ptr::null(),
            ),
        );
    }
    None
}
