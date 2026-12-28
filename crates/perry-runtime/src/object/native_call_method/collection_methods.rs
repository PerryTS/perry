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
/// arms below only answer for the inherited builtins.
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

/// #11915: a member of a Map or Set that [`dispatch_map_set`] has no arm for is
/// an ordinary method call: the receiver's real `Get` (its chain reaches
/// `Object.prototype`), never a silent `undefined`. `size` is one: an accessor
/// of the prototype, whose Number is not callable.
pub(super) unsafe fn call_undeclared_member(
    object: f64,
    key: &super::class_holder::MethodKey<'_>,
    method_name: &str,
    args: impl FnOnce() -> Vec<f64>,
) -> Option<f64> {
    if !JSValue::from_bits(object.to_bits()).is_pointer() {
        return None;
    }
    let addr = (object.to_bits() & crate::value::POINTER_MASK) as usize;
    if !crate::value::addr_class::is_above_handle_band(addr)
        || !(crate::map::is_registered_map(addr) || crate::set::is_registered_set(addr))
    {
        return None;
    }
    Some(
        crate::object::builtin_proto::call_unknown_collection_method(
            object,
            method_name.as_bytes(),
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
    let jsval = JSValue::from_bits(object.to_bits());
    let raw_bits = object.to_bits();
    let refreshed_args = || crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
    let _ = (root_scope, object_handle, &refreshed_args, raw_bits, jsval);
    let _ = (method_name_ptr, method_name_len);
    // `class X extends Map | Set` instance — redirect the OPERATION onto the
    // hidden backing collection so `has`/`get`/`set`/`delete`/`clear`/`size`/
    // `forEach`/`keys`/`values`/`entries` (and the Set composition methods)
    // dispatch as if called on a real Map/Set. Receiver-sensitive methods,
    // however, must keep the SUBCLASS INSTANCE as the observable receiver:
    //   * `set`/`add` return `this` (the instance) so chaining works
    //     (`m.set(a,1).set(b,2)`),
    //   * `forEach` callbacks receive the instance as their 3rd argument,
    // while `clear` → undefined and `has`/`get`/`size`/`delete` read through.
    if let Some(backing) = super::super::map_set_subclass::subclass_backing_of(object) {
        // Only redirect ACTUAL collection methods to the backing. A non-collection
        // method (`hasOwnProperty`, `propertyIsEnumerable`, `toString`, a
        // user-defined subclass method, …) must fall through to the normal
        // object/vtable/prototype dispatch — redirecting it onto the backing
        // returned `undefined` for every such call (and hid finding 6's
        // `propertyIsEnumerable` filter). Returning `None` here lets the outer
        // dispatcher resolve it against `Object.prototype` / the class vtable.
        if !is_backed_collection_method(backing, method_name) {
            return None;
        }
        if let Some(result) =
            call_inherited_user_method(root_scope, object, method_name, refreshed_args)
        {
            return Some(result);
        }
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        let args = if !args_ptr.is_null() && args_len > 0 {
            std::slice::from_raw_parts(args_ptr, args_len)
        } else {
            &[]
        };
        // forEach: run over the backing but observe the subclass instance.
        if method_name == "forEach" {
            // Pass the callback through even when absent so the impl's
            // `js_validate_array_callback` throws `TypeError: callback is not a
            // function` (matching Node) instead of silently returning undefined.
            let callback = args.first().copied().unwrap_or(undefined);
            let this_arg = args.get(1).copied().unwrap_or(undefined);
            match backing {
                super::super::map_set_subclass::CollectionBacking::Map(m) => {
                    crate::map::js_map_foreach_with_collection(m, callback, this_arg, object);
                }
                super::super::map_set_subclass::CollectionBacking::Set(s) => {
                    crate::set::js_set_foreach_with_collection(s, callback, this_arg, object);
                }
            }
            return Some(undefined);
        }
        let backing_value = match backing {
            super::super::map_set_subclass::CollectionBacking::Map(m) => {
                f64::from_bits(JSValue::pointer(m as *const u8).bits())
            }
            super::super::map_set_subclass::CollectionBacking::Set(s) => {
                f64::from_bits(JSValue::pointer(s as *const u8).bits())
            }
        };
        let result = dispatch_map_set(
            root_scope,
            object_handle,
            arg_handles,
            backing_value,
            method_name,
            method_name_ptr,
            method_name_len,
            args_ptr,
            args_len,
        );
        // `Map.prototype.set` / `Set.prototype.add` return the receiver — the
        // SUBCLASS INSTANCE, not the hidden backing — so chains preserve identity.
        let returns_receiver = matches!(
            (backing, method_name),
            (
                super::super::map_set_subclass::CollectionBacking::Map(_),
                "set"
            ) | (
                super::super::map_set_subclass::CollectionBacking::Set(_),
                "add"
            )
        );
        if returns_receiver {
            return Some(object);
        }
        return result;
    }
    // Check Map/Set registries for NaN-boxed pointers.
    // Maps/Sets are allocated with plain alloc (no GcHeader), so they can't be
    // dispatched through the ObjectHeader path below.
    {
        let check_ptr = if jsval.is_pointer() {
            (raw_bits & 0x0000_FFFF_FFFF_FFFF) as usize
        } else {
            0
        };
        if check_ptr >= 0x10000 {
            if crate::map::is_registered_map(check_ptr) {
                if let Some(result) =
                    call_inherited_user_method(root_scope, object, method_name, refreshed_args)
                {
                    return Some(result);
                }
                let map = check_ptr as *mut crate::map::MapHeader;
                let args = if !args_ptr.is_null() && args_len > 0 {
                    std::slice::from_raw_parts(args_ptr, args_len)
                } else {
                    &[]
                };
                return Some(match method_name {
                    "get" if !args.is_empty() => crate::map::js_map_get(map, args[0]),
                    "set" if args.len() >= 2 => {
                        let result = crate::map::js_map_set(map, args[0], args[1]);
                        f64::from_bits(JSValue::pointer(result as *mut u8).bits())
                    }
                    "has" if !args.is_empty() => {
                        let r = crate::map::js_map_has(map, args[0]);
                        f64::from_bits(JSValue::bool(r != 0).bits())
                    }
                    "delete" if !args.is_empty() => {
                        let r = crate::map::js_map_delete(map, args[0]);
                        f64::from_bits(JSValue::bool(r != 0).bits())
                    }
                    "clear" => {
                        crate::map::js_map_clear(map);
                        f64::from_bits(crate::value::TAG_UNDEFINED)
                    }
                    // #2856: value-level iterator methods return real iterator
                    // OBJECTS (not arrays), dispatched via class id.
                    // `class X extends Map` default iterator (`[Symbol.iterator]`)
                    // is `entries()` — matches the builtin Map. Reached when a
                    // bound `obj[Symbol.iterator]` (from `js_class_method_bind`)
                    // is invoked, e.g. by `iterare`'s `toIterator(modulesContainer)`.
                    "entries" | "Symbol.iterator" | "@@iterator" => f64::from_bits(
                        JSValue::pointer(
                            crate::collection_iter_object::js_map_entries_iter_obj(map) as *mut u8,
                        )
                        .bits(),
                    ),
                    "keys" => f64::from_bits(
                        JSValue::pointer(
                            crate::collection_iter_object::js_map_keys_iter_obj(map) as *mut u8
                        )
                        .bits(),
                    ),
                    "values" => f64::from_bits(
                        JSValue::pointer(
                            crate::collection_iter_object::js_map_values_iter_obj(map) as *mut u8,
                        )
                        .bits(),
                    ),
                    "forEach" if !args.is_empty() => {
                        let this_arg = args
                            .get(1)
                            .copied()
                            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
                        crate::map::js_map_foreach(map, args[0], this_arg);
                        f64::from_bits(crate::value::TAG_UNDEFINED)
                    }
                    // Any other name: the tower's `call_undeclared_member`.
                    _ => return None,
                });
            }
            if crate::set::is_registered_set(check_ptr) {
                if let Some(result) =
                    call_inherited_user_method(root_scope, object, method_name, refreshed_args)
                {
                    return Some(result);
                }
                let set = check_ptr as *mut crate::set::SetHeader;
                let args = if !args_ptr.is_null() && args_len > 0 {
                    std::slice::from_raw_parts(args_ptr, args_len)
                } else {
                    &[]
                };
                return Some(match method_name {
                    "add" if !args.is_empty() => {
                        let result = crate::set::js_set_add(set, args[0]);
                        f64::from_bits(JSValue::pointer(result as *mut u8).bits())
                    }
                    "has" if !args.is_empty() => {
                        let r = crate::set::js_set_has(set, args[0]);
                        f64::from_bits(JSValue::bool(r != 0).bits())
                    }
                    "delete" if !args.is_empty() => {
                        let r = crate::set::js_set_delete(set, args[0]);
                        f64::from_bits(JSValue::bool(r != 0).bits())
                    }
                    "clear" => {
                        crate::set::js_set_clear(set);
                        f64::from_bits(crate::value::TAG_UNDEFINED)
                    }
                    // #2856: dynamic Set iterator methods return real iterator objects; `entries`
                    // yields `[v, v]` pairs.
                    // `class X extends Set` default iterator (`[Symbol.iterator]`)
                    // is `values()` — matches the builtin Set.
                    "values" | "keys" | "Symbol.iterator" | "@@iterator" => f64::from_bits(
                        JSValue::pointer(
                            crate::collection_iter_object::js_set_values_iter_obj(set) as *mut u8,
                        )
                        .bits(),
                    ),
                    "entries" => f64::from_bits(
                        JSValue::pointer(
                            crate::collection_iter_object::js_set_entries_iter_obj(set) as *mut u8,
                        )
                        .bits(),
                    ),
                    "forEach" if !args.is_empty() => {
                        let this_arg = args
                            .get(1)
                            .copied()
                            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
                        crate::set::js_set_foreach(set, args[0], this_arg);
                        f64::from_bits(crate::value::TAG_UNDEFINED)
                    }
                    // Any other name: the tower's `call_undeclared_member`.
                    _ => return None,
                });
            }
        }
    }

    None
}
