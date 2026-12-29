use super::*;

/// Call built-in method `method_name` of a native base on `object`'s native
/// backing, when `object` is a subclass instance that carries one beside its
/// JS object: a Web Fetch handle (`class X extends Request/Response`, body
/// methods only), a Temporal cell (`class X extends Temporal.<Type>`), or an
/// inherits-pattern alias handle (`http.Server.call(this, ...)`). `None` when
/// `object` has no such backing, so the caller's dispatch proceeds, and
/// `HANDLE_METHOD_NOT_RUN` when the backing ran no method of that name.
///
/// Reached from the by-name tower after every user-defined layer missed. The
/// prototype's own function (`Response.prototype.text`) finds the backing from
/// its `this` itself.
pub(crate) unsafe fn call_on_native_backing(
    object: f64,
    method_name: &str,
    args: &[f64],
) -> Option<f64> {
    if !JSValue::from_bits(object.to_bits()).is_pointer() {
        return None;
    }
    let raw = crate::value::js_nanbox_get_pointer(object) as usize;
    // A Request/Response backing answers only its body methods here (its other
    // members are accessors); every method of a Headers/Blob/File backing is a
    // method of the native value.
    let body_method =
        crate::object::field_get_set::is_fetch_subclass_body_method(method_name.as_bytes());
    // The backing probe reads a field (and may collect): keep `object` current.
    let scope = crate::gc::RuntimeHandleScope::new();
    let object_h = scope.root_nanbox_f64(object);
    let backing = crate::object::fetch_subclass_handle_id(raw);
    let object = object_h.get_nanbox_f64();
    let raw = crate::value::js_nanbox_get_pointer(object) as usize;
    if let Some(id) = backing {
        let backing_owns_method = body_method
            || crate::object::fetch_handle_kind_probe()
                .is_some_and(|probe| matches!(probe(id as usize), 3..=5));
        if backing_owns_method
            && let Some(dispatch) = super::super::class_handles::handle_method_dispatch()
        {
            return Some(dispatch(
                id,
                method_name.as_ptr(),
                method_name.len(),
                args.as_ptr(),
                args.len(),
            ));
        }
    }
    if let Some(cell) = crate::temporal::hooked::subclass_cell(raw) {
        return Some(crate::temporal::hooked::call_method(
            cell,
            method_name,
            args,
        ));
    }
    super::super::native_this_alias::alias_forward_method_call(object, method_name, args)
}

/// Is `method_name` no method of the native object behind `object`, the one
/// [`call_on_native_backing`] calls?
pub(crate) unsafe fn native_backing_lacks_method(object: f64, method_name: &str) -> bool {
    let raw = crate::value::js_nanbox_get_pointer(object) as usize;
    match crate::object::fetch_subclass_handle_id(raw) {
        Some(id) => super::super::class_handles::handle_lacks_method(id, method_name),
        None => super::super::native_this_alias::alias_lacks_method(object, method_name),
    }
}

/// #3662: classify a `Function.prototype.{apply,call,bind}` receiver. Returns
/// `true` when the receiver is *definitively not callable* — any primitive
/// (`undefined`/`null`/number/bool/string/bigint/symbol) or a recognized
/// ordinary heap object — so the spec brand check must throw a `TypeError`.
/// An *ambiguous* pointer (e.g. a native-callable value that isn't a real
/// closure) returns `false` so the caller keeps its prior conservative
/// behavior, mirroring the additive collection-thunk approach in #3662.
pub(crate) unsafe fn fn_proto_receiver_not_callable(object: f64) -> bool {
    let jsval = JSValue::from_bits(object.to_bits());
    if !jsval.is_pointer() {
        return true; // primitive — never callable
    }
    let raw = (object.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    if crate::closure::is_closure_ptr(raw) {
        return false; // a real closure is callable
    }
    if crate::object::is_function_prototype_object_value(object) {
        return false; // an ordinary object to the runtime, but it has a [[Call]]
    }
    // A recognized ordinary object (plain object, array, Map, …) is not
    // callable. Unrecognized pointers stay ambiguous (return false).
    is_valid_obj_ptr(raw as *const u8)
}

/// #3662: throw the spec `TypeError` for a `Function.prototype.{apply,call,
/// bind}` invoked on a non-callable `this`. Test262's brand-check tests assert
/// only the error *type*; the wording mirrors V8/Node (`bind` has its own
/// distinct message). Never returns.
#[cold]
pub(super) fn throw_fn_proto_not_callable(method: &str) -> ! {
    let message = if method == "bind" {
        "Bind must be called on a function".to_string()
    } else {
        format!("Function.prototype.{method} was called on a value that is not a function")
    };
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// [`throw_fn_proto_not_callable`] naming the receiver as node does:
/// `Function.prototype.call was called on 5, which is a number and not a
/// function`. A primitive is described by its ToString (a Symbol by its
/// descriptive string), an object by its class tag; neither runs user code.
#[cold]
#[inline(never)]
pub(crate) unsafe fn throw_fn_proto_not_callable_on(method: &str, value: f64) -> ! {
    let text = |s: *const crate::StringHeader| {
        String::from_utf8_lossy(std::slice::from_raw_parts(
            crate::string::string_data(s),
            (*s).byte_len as usize,
        ))
        .into_owned()
    };
    let jsval = JSValue::from_bits(value.to_bits());
    let kind = text(crate::builtins::js_value_typeof(value));
    let (shown, which) = if jsval.is_undefined() || jsval.is_null() {
        let v = if jsval.is_null() { "null" } else { "undefined" };
        (v.to_string(), v.to_string())
    } else if kind == "object" || kind == "function" {
        let tag = if crate::array::js_array_is_array(value).to_bits() == crate::value::TAG_TRUE {
            "[object Array]"
        } else {
            "[object Object]"
        };
        (tag.to_string(), format!("an {kind}"))
    } else if kind == "symbol" {
        (
            text(crate::symbol::js_symbol_to_string(value) as *const crate::StringHeader),
            "a symbol".to_string(),
        )
    } else {
        (
            text(crate::value::js_jsvalue_to_string(value)),
            format!("a {kind}"),
        )
    };
    let message = format!(
        "Function.prototype.{method} was called on {shown}, which is {which} and not a function"
    );
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// Dispatch `receiver.<method>(args)` straight through the class vtable,
/// bypassing any own data property of the same name. Returns `None` when the
/// receiver is not a class instance whose prototype chain defines `method`, so
/// the caller falls back to the ordinary by-name lookup.
///
/// Used by bound-method VALUE dispatch (`dispatch_bound_method`): a method
/// captured at READ time (`const f = obj.m`) must keep invoking that method even
/// after `obj.m` is reassigned — the ubiquitous `this.m = this.m.bind(this)`
/// pattern. Re-resolving by name would find the own (bound) property and recurse
/// until the call-depth guard returns the null object.
pub(crate) unsafe fn try_dispatch_instance_method_value(
    receiver: f64,
    method_name_ptr: *const i8,
    method_name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if method_name_ptr.is_null() || method_name_len == 0 {
        return None;
    }
    let jsval = JSValue::from_bits(receiver.to_bits());
    if !jsval.is_pointer() {
        return None;
    }
    let raw = crate::value::js_nanbox_get_pointer(receiver) as usize;
    if crate::value::addr_class::is_handle_band(raw) {
        return None;
    }
    let ptr = raw as *const ObjectHeader;
    // `js_object_get_class_id` returns 0 for anything that isn't a user class
    // instance (null/non-pointer, Set/Map/Regex headers, closures, namespaces).
    let class_id = crate::object::object_member_class_id(ptr);
    if class_id == 0 || !crate::object::shapes::receiver_has_class_identity(ptr) {
        // Literal/native-module methods follow ordinary value dispatch.
        // The receiver's identity proves no class holder needs materializing.
        return None;
    }
    let name = std::str::from_utf8(std::slice::from_raw_parts(
        method_name_ptr as *const u8,
        method_name_len,
    ))
    .ok()?;
    let (func_ptr, param_count, has_synthetic_arguments, has_rest) =
        crate::object::class_registry::class_method_slot_target(class_id, name)?;
    Some(crate::object::class_registry::call_vtable_method(
        func_ptr,
        receiver.to_bits() as i64,
        args_ptr,
        args_len,
        param_count,
        has_synthetic_arguments,
        has_rest,
    ))
}
