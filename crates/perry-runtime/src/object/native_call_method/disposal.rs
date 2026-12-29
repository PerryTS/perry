use super::*;

const DISPOSE: &[u8] = b"__perry_dispose__";
const ASYNC_DISPOSE: &[u8] = b"__perry_async_dispose__";
const CHECK: &[u8] = b"__perry_using_check__";

/// The length of the shortest name [`using_call_name`] knows.
pub(super) const SHORTEST_NAME: usize = DISPOSE.len();

/// `name` as the static bytes of the same name, when a `using` declaration
/// calls it.
pub(super) fn using_call_name(name: &[u8]) -> Option<&'static [u8]> {
    [DISPOSE, ASYNC_DISPOSE, CHECK]
        .into_iter()
        .find(|known| *known == name)
}

/// #4795: the calls a `using` / `await using` declaration lowers to.
/// `x.__perry_using_check__(isAsync)` at the declaration rejects a resource
/// without a disposer before the block body runs (spec
/// `CreateDisposableResource`); `x.__perry_dispose__()` and
/// `x.__perry_async_dispose__()` run it. `None`: a disposer that is not under a
/// well-known symbol (the renamed method of a class, a native handle's own),
/// which the caller's dispatch finds by the name.
pub(super) unsafe fn try_using_call(
    object: f64,
    method_name: &[u8],
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    match method_name {
        DISPOSE => try_symbol_dispose_dispatch(object, false, args_ptr, args_len),
        ASYNC_DISPOSE => try_symbol_dispose_dispatch(object, true, args_ptr, args_len),
        CHECK => {
            let want_async =
                args_len > 0 && !args_ptr.is_null() && crate::value::js_is_truthy(*args_ptr) != 0;
            Some(js_using_check_disposable(object, want_async))
        }
        _ => None,
    }
}

/// #4795: resolve `obj[Symbol.dispose]` / `obj[Symbol.asyncDispose]` for the
/// `using`-disposal method names when the disposer is stored under the
/// well-known-symbol key (object literals, dynamically-assigned, and arrays,
/// typed arrays, maps, functions and other heap values that carry one).
/// Returns `None` (so the caller falls through to vtable / native-handle
/// dispatch) when `object` is not a heap value or has no symbol-keyed disposer.
unsafe fn try_symbol_dispose_dispatch(
    object: f64,
    want_async: bool,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    // Only heap values store symbol-keyed methods. Native handles and
    // primitives return None here and fall through to the existing dispatch.
    if !is_heap_resource(object) {
        return None;
    }
    // The symbol read can run a getter; the receiver is re-read from this root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = scope.root_nanbox_f64(object);
    let shorts: &[&str] = if want_async {
        &["asyncDispose", "dispose"]
    } else {
        &["dispose"]
    };
    for short in shorts {
        let sym = crate::symbol::well_known_symbol(short);
        if sym.is_null() {
            continue;
        }
        let sym_f64 = f64::from_bits(JSValue::pointer(sym as *const u8).bits());
        let method =
            crate::symbol::js_object_get_symbol_property(object_handle.get_nanbox_f64(), sym_f64);
        let mjsv = JSValue::from_bits(method.to_bits());
        if method.to_bits() != crate::value::TAG_UNDEFINED && !mjsv.is_null() && mjsv.is_pointer() {
            return Some(crate::closure::native_call_value_this(
                method,
                crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                args_ptr,
                args_len,
            ));
        }
    }
    None
}

/// Is `object` an object with a heap cell (ordinary object, array, typed array,
/// buffer, map, function, ...), rather than a primitive or a native handle id?
fn is_heap_resource(object: f64) -> bool {
    crate::value::addr_class::pointer_value_header(object.to_bits()).is_some()
        && crate::builtins::arithmetic::js_value_is_object(object)
}

/// Does `object` (a heap value) expose a callable disposer? Checks the
/// well-known-symbol keys, the renamed class-method names, and the class
/// vtable. `want_async` additionally accepts `[Symbol.asyncDispose]` /
/// `__perry_async_dispose__` (with the spec sync fallback).
unsafe fn has_dispose_method(object: f64, want_async: bool) -> bool {
    // The symbol reads can run getters; the receiver is re-read from this root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = scope.root_nanbox_f64(object);
    // Symbol-keyed disposers (object literals, dynamic assignment).
    let syms: &[&str] = if want_async {
        &["asyncDispose", "dispose"]
    } else {
        &["dispose"]
    };
    for short in syms {
        let sym = crate::symbol::well_known_symbol(short);
        if sym.is_null() {
            continue;
        }
        let sym_f64 = f64::from_bits(JSValue::pointer(sym as *const u8).bits());
        let m =
            crate::symbol::js_object_get_symbol_property(object_handle.get_nanbox_f64(), sym_f64);
        let mjsv = JSValue::from_bits(m.to_bits());
        if m.to_bits() != crate::value::TAG_UNDEFINED && !mjsv.is_null() && mjsv.is_pointer() {
            return true;
        }
    }
    // String-keyed / vtable disposers (class instances). The renamed class
    // method `[Symbol.dispose]` → `__perry_dispose__` lives in the vtable.
    let names: &[&str] = if want_async {
        &["__perry_async_dispose__", "__perry_dispose__"]
    } else {
        &["__perry_dispose__"]
    };
    for name in names {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        // Only ordinary objects have string-keyed fields and a class id here.
        let Some(obj) = object_ptr_from_value(object_handle.get_nanbox_f64()) else {
            return false;
        };
        let class_id = crate::object::class_registry::member_class_id((*obj).class_id);
        if !key.is_null() {
            let v = js_object_get_field_by_name(obj as *const ObjectHeader, key);
            if !v.is_undefined() && !v.is_null() {
                return true;
            }
        }
        if class_id != 0 && crate::object::class_method_slot_value(class_id, name).is_some() {
            return true;
        }
    }
    false
}

/// #4795: dispatch a `DisposableStack` / `AsyncDisposableStack` instance method
/// reached through the generic (dynamic) call path. Returns `None` for
/// non-stack receivers / unknown methods so the caller continues normal
/// dispatch.
pub(super) unsafe fn try_disposable_stack_method_dispatch(
    object: f64,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    use crate::disposable::{CLASS_ID_ASYNC_DISPOSABLE_STACK, CLASS_ID_DISPOSABLE_STACK};
    let obj = object_ptr_from_value(object)?;
    let class_id = crate::object::class_registry::member_class_id((*obj).class_id);
    let is_async = class_id == CLASS_ID_ASYNC_DISPOSABLE_STACK;
    if class_id != CLASS_ID_DISPOSABLE_STACK && !is_async {
        return None;
    }
    let arg0 = if args_len > 0 && !args_ptr.is_null() {
        *args_ptr
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    };
    let arg1 = if args_len > 1 && !args_ptr.is_null() {
        *args_ptr.add(1)
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    };
    let r = match method_name {
        "use" if is_async => crate::disposable::js_async_disposable_stack_use(obj, arg0),
        "use" => crate::disposable::js_disposable_stack_use(obj, arg0),
        "adopt" => crate::disposable::js_disposable_stack_adopt(obj, arg0, arg1),
        "defer" => crate::disposable::js_disposable_stack_defer(obj, arg0),
        "move" => crate::disposable::js_disposable_stack_move(obj),
        "dispose" if !is_async => crate::disposable::js_disposable_stack_dispose(obj),
        "disposeAsync" if is_async => {
            crate::disposable::js_async_disposable_stack_dispose_async(obj)
        }
        "@@__perry_wk_dispose" if !is_async => crate::disposable::js_disposable_stack_dispose(obj),
        "@@__perry_wk_asyncDispose" if is_async => {
            crate::disposable::js_async_disposable_stack_dispose_async(obj)
        }
        _ => return None,
    };
    Some(r)
}

/// #4795: validate a `using` / `await using` initializer at declaration time.
/// `null` / `undefined` are accepted (no-op disposal). Any other non-object,
/// or an object lacking a callable `[Symbol.dispose]` / `[Symbol.asyncDispose]`,
/// throws `TypeError`. Native runtime handles (timers, sqlite, …) that expose
/// dispose through name dispatch are accepted.
unsafe fn js_using_check_disposable(object: f64, want_async: bool) -> f64 {
    let jsv = JSValue::from_bits(object.to_bits());
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    if jsv.is_null() || jsv.is_undefined() {
        return undef;
    }
    let throw_not_object = |kind: &str| -> ! {
        let msg = format!("Value used in a `using` declaration is not an object: {kind}");
        let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(s))
    };
    // Non-object primitives (number / boolean / string / bigint) are never
    // disposable. Strings are string-tagged (not pointer-tagged) and fall here.
    if !jsv.is_pointer() {
        throw_not_object("primitive");
    }
    let raw = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    if crate::symbol::is_registered_symbol(raw) {
        throw_not_object("symbol");
    }
    if is_heap_resource(object) {
        if has_dispose_method(object, want_async) {
            return undef;
        }
        let sym = if want_async {
            "Symbol.asyncDispose"
        } else {
            "Symbol.dispose"
        };
        let msg = format!("The value used in a `using` declaration must have a {sym} method");
        let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(s))
    }
    // Pointer-shaped but not a heap value (native runtime handle). These
    // dispatch dispose through `js_native_call_method` name handling; accept.
    undef
}
