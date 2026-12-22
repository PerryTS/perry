use super::*;

pub(super) unsafe fn object_has_null_proto_flag(object: *const ObjectHeader) -> bool {
    crate::object::shapes::object_prototype_is_null(object)
}

/// Resolve `method_name` through an ORDINARY object's prototype chain and call
/// it with the receiver as `this` — Get, then Call, as for any method.
///
/// * `Some(Some(result))`: the chain holds the method; it was called.
/// * `Some(None)`: the receiver is an ordinary object whose chain ends in
///   `null` without the method; the caller falls through to the miss, which
///   throws "is not a function".
/// * `None`: the receiver is not an ordinary object with a modeled chain; the
///   caller answers for the receiver's kind.
/// An ordinary object: a heap `ObjectHeader` (plain object, class instance,
/// `Object.create(..)` result, Error, …) whose method lookup is this
/// dispatcher's own-property / class / prototype-chain walk. Primitives,
/// functions, classes, arrays, collections, buffers and handles are not.
pub(super) unsafe fn is_ordinary_object_receiver(object: f64) -> bool {
    let receiver = JSValue::from_bits(object.to_bits());
    if !receiver.is_pointer()
        || crate::object::class_value::class_ref_word(object.to_bits()).is_some()
    {
        return false;
    }
    let obj = receiver.as_pointer::<ObjectHeader>();
    if obj.is_null()
        || crate::value::addr_class::is_small_handle(obj as usize)
        || !is_valid_obj_ptr(obj as *const u8)
    {
        return false;
    }
    let gc_header = (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    crate::gc_type_is_object!((*gc_header).obj_type)
}

/// The address and type byte of a Promise, an Error, a typed array or a byte
/// view: the cells whose kind dispatchers answer a method by name, whatever
/// the cell's chain holds. Not a KeyObject or CryptoKey, whose byte cell has
/// no modeled prototype chain, and not a value an embedding host owns, whose
/// properties the host answers.
#[inline]
pub(crate) fn named_method_cell(object: f64) -> Option<(usize, u8)> {
    use crate::gc::{
        is_buffer_family_type, is_typed_array_type, GC_TYPE_BUFFER_CRYPTO_KEY,
        GC_TYPE_BUFFER_SECRET_KEY, GC_TYPE_ERROR, GC_TYPE_PROMISE,
    };
    let kind = crate::value::addr_class::pointer_value_header(object.to_bits())?.obj_type;
    let listed = matches!(kind, GC_TYPE_PROMISE | GC_TYPE_ERROR)
        || is_typed_array_type(kind)
        || (is_buffer_family_type(kind)
            && !matches!(kind, GC_TYPE_BUFFER_SECRET_KEY | GC_TYPE_BUFFER_CRYPTO_KEY));
    if !listed {
        return None;
    }
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active()
        && (super::super::global_this::host_binary_intrinsics::family(object).is_some()
            || super::super::global_this::host_error_intrinsics::owned_error(object).is_some())
    {
        return None;
    }
    let addr = (object.to_bits() & crate::value::POINTER_MASK) as usize;
    Some((addr, kind))
}

/// `Get(object, name)` for a cell of [`named_method_cell`], as one lookup;
/// `None` for any other receiver. `name` is a method name: no index, and no
/// own property the cell's header holds (`message`, `length`).
///
/// The own properties and the `[[Prototype]]` link live in one record of the
/// cell (a byte cell's bag, an Error's or Promise's meta), so a cell without
/// that record has neither; then the chain from the link, or from the kind's
/// intrinsic prototype.
///
/// # Safety
/// `object` holds a live value.
pub(crate) unsafe fn cell_method_get(
    object: &crate::gc::RuntimeHandle,
    name: &'static str,
) -> Option<f64> {
    use crate::gc::{
        GC_TYPE_BUFFER, GC_TYPE_BUFFER_ARRAY_BUFFER, GC_TYPE_BUFFER_DATA_VIEW, GC_TYPE_ERROR,
        GC_TYPE_PROMISE,
    };
    let (addr, kind) = named_method_cell(object.get_nanbox_f64())?;
    let bytes = !matches!(kind, GC_TYPE_PROMISE | GC_TYPE_ERROR);
    let has_record = if bytes {
        !crate::buffer::store::bag(addr).is_null()
    } else {
        crate::object::cell_meta::cell_meta_slot(addr).is_some_and(|slot| {
            let meta = *slot;
            !meta.is_null() && ((*meta).prototype != 0 || (*meta).expando != 0)
        })
    };
    let mut link = None;
    if has_record {
        let own = if bytes {
            crate::buffer::buffer_read_own_prop(addr, name)
        } else {
            use crate::object::exotic_expando::{exotic_get_own_property, ExoticKind};
            let exotic = if kind == GC_TYPE_ERROR {
                ExoticKind::Error
            } else {
                ExoticKind::Promise
            };
            exotic_get_own_property(addr, exotic, name, object.get_nanbox_f64())
        };
        if own.is_some() {
            return own;
        }
        // No own property: no getter ran, so `addr` is still the receiver.
        link = crate::object::prototype_chain::object_static_prototype(addr);
    }
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let intrinsic = crate::object::builtin_prototype_value;
    let proto = match link {
        Some(crate::value::TAG_NULL) => return Some(undefined),
        Some(bits) => f64::from_bits(bits),
        // A view on another cell's bytes has bit 5 set beside its brand.
        None => match kind {
            GC_TYPE_PROMISE => intrinsic("Promise"),
            GC_TYPE_ERROR => crate::object::prototype_helpers::error_kind_prototype_value(
                (*(addr as *const crate::error::ErrorHeader)).error_kind,
            )
            .unwrap_or(undefined),
            _ if crate::gc::is_typed_array_type(kind) => {
                intrinsic(crate::typedarray_hook_slots::name_for_kind(
                    crate::typedarray_hook_slots::element_kind(addr as *const _),
                ))
            }
            _ => intrinsic(match kind & !0x20 {
                GC_TYPE_BUFFER => "Buffer",
                GC_TYPE_BUFFER_DATA_VIEW => "DataView",
                GC_TYPE_BUFFER_ARRAY_BUFFER => "ArrayBuffer",
                _ => "SharedArrayBuffer",
            }),
        },
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(proto);
    // The canonical interned key: an allocation on its first use only.
    let key = crate::string::canonical_key(name.as_bytes());
    let key_value = crate::value::js_nanbox_string(key as i64);
    // The shapes of the chain answer a data property; a getter, a Proxy or a
    // holder no shape describes takes the complete `[[Get]]`.
    let value = crate::object::layout_probe::perry_probe_get_value(
        crate::object::shapes::ordinary_dir_addr(),
        proto.get_nanbox_u64(),
        key_value.to_bits(),
        crate::string::property_atom_hash(key),
    );
    if value.to_bits() != crate::value::TAG_HOLE {
        return Some(value);
    }
    Some(crate::proxy::js_reflect_get(
        proto.get_nanbox_f64(),
        key_value,
        object.get_nanbox_f64(),
    ))
}

/// `recv.m(..)` for a name `%Object.prototype%` defines, on a receiver of
/// [`named_method_cell`]: the method is the one the real lookup finds
/// (GetV, then Call), and the builtin runs only as the function found, entered
/// through its own body. `None` for any other name or receiver.
///
/// # Safety
/// `object` and the `args_len` values at `args_ptr` are live at the call.
pub(crate) unsafe fn call_object_proto_name(
    object: f64,
    key: &class_holder::MethodKey<'_>,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    let name = match key.bytes {
        b"hasOwnProperty" => "hasOwnProperty",
        b"isPrototypeOf" => "isPrototypeOf",
        b"propertyIsEnumerable" => "propertyIsEnumerable",
        b"toLocaleString" => "toLocaleString",
        b"toString" => "toString",
        b"valueOf" => "valueOf",
        b"__defineGetter__" => "__defineGetter__",
        b"__defineSetter__" => "__defineSetter__",
        b"__lookupGetter__" => "__lookupGetter__",
        b"__lookupSetter__" => "__lookupSetter__",
        _ => return None,
    };
    named_method_cell(object)?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let args: &[f64] = if args_len > 0 && !args_ptr.is_null() {
        std::slice::from_raw_parts(args_ptr, args_len)
    } else {
        &[]
    };
    let arg_handles = scope.root_nanbox_f64_slice(args);
    let method = scope.root_nanbox_f64(cell_method_get(&object, name)?);
    if !crate::object::value_is_callable(method.get_nanbox_f64()) {
        throw_member_not_a_function(key, "", name);
    }
    // The getter may have collected: the arguments are read from their roots.
    let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arg_handles);
    Some(crate::object::method_call::js_method_call_value(
        method.get_nanbox_f64(),
        object.get_nanbox_f64(),
        args.as_ptr(),
        args.len(),
    ))
}

/// The builtin `Object.prototype.hasOwnProperty` /
/// `Object.prototype.propertyIsEnumerable` applied to `object`.
pub(super) fn call_builtin_object_proto_method(
    object: f64,
    method_name: &str,
    args: &[f64],
) -> f64 {
    let key = args
        .first()
        .copied()
        .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
    if method_name == "hasOwnProperty" {
        super::object_ops::js_object_has_own(object, key)
    } else {
        super::js_object_property_is_enumerable(object, key)
    }
}

pub(super) unsafe fn call_ordinary_receiver_inherited_method(
    object_handle: &crate::gc::RuntimeHandle,
    method_name: &str,
    arg_handles: &[crate::gc::RuntimeHandle],
) -> Option<Option<f64>> {
    call_ordinary_receiver_inherited_method_unless(object_handle, method_name, arg_handles, None)
}

/// [`call_ordinary_receiver_inherited_method`], except that a resolved method
/// whose body is `native` is not called: `None` is returned and the caller
/// answers with that very builtin itself (no rebound closure per call).
pub(super) unsafe fn call_ordinary_receiver_inherited_method_unless(
    object_handle: &crate::gc::RuntimeHandle,
    method_name: &str,
    arg_handles: &[crate::gc::RuntimeHandle],
    native: Option<fn(*const u8) -> bool>,
) -> Option<Option<f64>> {
    if !is_ordinary_object_receiver(object_handle.get_nanbox_f64()) {
        return None;
    }
    // The thread's canonical interned key: no allocation per call.
    let key_ptr =
        crate::string::canonical_key(method_name.as_bytes()) as *const crate::StringHeader;
    if key_ptr.is_null() {
        return None;
    }
    let receiver = object_handle.get_nanbox_f64();
    let obj = JSValue::from_bits(receiver.to_bits()).as_pointer::<ObjectHeader>();
    let inherited = super::prototype_chain::resolve_inherited_field(obj as usize, key_ptr)
        .or_else(|| super::field_get_set::ordinary_object_prototype_property_value(obj, key_ptr));
    if let Some(method) = inherited {
        let method = f64::from_bits(method.bits());
        if let Some(is_native) = native {
            let addr = (method.to_bits() & crate::value::POINTER_MASK) as usize;
            if JSValue::from_bits(method.to_bits()).is_pointer()
                && crate::closure::is_closure_ptr(addr)
                && is_native((*(addr as *const crate::closure::ClosureHeader)).code())
            {
                return None;
            }
        }
        if crate::collection_iter::is_callable(method) {
            let receiver = object_handle.get_nanbox_f64();
            let bound = crate::closure::clone_closure_rebind_this(method.to_bits(), receiver);
            let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(arg_handles);
            return Some(Some(crate::closure::native_call_value_this(
                f64::from_bits(bound),
                crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            )));
        }
        return None;
    }
    if object_has_null_proto_flag(obj)
        || super::prototype_chain::prototype_chain_ends_in_null_before_object_prototype(
            obj as usize,
        )
    {
        return Some(None);
    }
    None
}

pub(super) unsafe fn call_object_to_string_method(object: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = scope.root_nanbox_f64(object);
    let receiver = object_handle.get_nanbox_f64();
    let obj_ptr = object_ptr_from_value(receiver)?;
    let key = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
    let key_handle = scope.root_string_ptr(key);
    let key_ptr = key_handle.get_raw_const_ptr::<crate::StringHeader>();
    let method = js_object_get_field_by_name(obj_ptr as *const ObjectHeader, key_ptr);
    if method.is_undefined() {
        if own_key_present(obj_ptr, key_ptr) || object_has_null_proto_flag(obj_ptr) {
            throw_object_to_string_not_function();
        }
        return None;
    }
    if method.is_null() {
        throw_object_to_string_not_function();
    }
    let method_bits = method.bits();
    if (method_bits & 0xFFFF_0000_0000_0000) != crate::value::POINTER_TAG {
        throw_object_to_string_not_function();
    }
    let method_ptr = (method_bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if !crate::closure::is_closure_ptr(method_ptr) {
        throw_object_to_string_not_function();
    }
    // Re-read: the key allocation and the method read can move the receiver.
    let receiver = object_handle.get_nanbox_f64();
    let bound = crate::closure::clone_closure_rebind_this(method_bits, receiver);
    Some(crate::closure::native_call_value_this(
        f64::from_bits(bound),
        crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
        std::ptr::null(),
        0,
    ))
}

pub(crate) unsafe fn js_object_default_value_of(receiver: f64) -> f64 {
    let jsval = JSValue::from_bits(receiver.to_bits());
    if jsval.is_undefined() || jsval.is_null() {
        throw_object_value_of_nullish_receiver();
    }
    if let Some((_, payload)) = crate::builtins::boxed_primitive_payload(receiver) {
        return payload;
    }
    // Spec 20.1.3.7: `Object.prototype.valueOf` returns ToObject(this). A
    // primitive receiver (`Object.prototype.valueOf.call(true)`) yields its
    // wrapper object (`typeof` must report "object"), not the primitive.
    // Object receivers (including the fused boxed-wrapper arm above, which
    // serves the `Object(5).valueOf()` Number.prototype.valueOf resolution)
    // pass through unchanged.
    if !jsval.is_pointer() {
        return crate::object::js_object_coerce(receiver);
    }
    receiver
}

unsafe fn invoke_receiver_to_string(receiver: f64) -> f64 {
    // `builtin_proto_user_value` may call an accessor and collect. Keep the
    // receiver rooted before that lookup and reload it for every later use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(receiver);
    let receiver = &receiver_h;
    let jsval = JSValue::from_bits((receiver.get_nanbox_f64()).to_bits());
    // Symbols are POINTER-tagged, so `!jsval.is_pointer()` would be false for
    // them. Check the symbol registry before the pointer guard.
    let is_symbol = crate::symbol::js_is_symbol(receiver.get_nanbox_f64()) != 0;
    if !jsval.is_pointer() || is_symbol {
        // `Invoke(receiver, "toString")` resolves the method on a primitive's
        // prototype chain and calls it with the original primitive as `this`.
        // A user-patched prototype method (including an accessor result) must
        // therefore win over the native fallback.
        let builtin_name: &[u8] = if jsval.is_bool() {
            b"Boolean"
        } else if jsval.is_number() {
            b"Number"
        } else if jsval.is_bigint() {
            b"BigInt"
        } else if jsval.is_any_string() {
            b"String"
        } else if is_symbol {
            b"Symbol"
        } else {
            b""
        };
        if !builtin_name.is_empty() {
            if let Some(patched) =
                super::builtin_proto_user_value(builtin_name, "toString", receiver.get_nanbox_f64())
            {
                // The accessor result is live across sloppy-this coercion and
                // closure cloning, both allocation points.
                let patched_h = scope.root_nanbox_u64(patched.bits());
                if let Some(result) = call_primitive_closure_value(
                    receiver.get_nanbox_f64(),
                    JSValue::from_bits(patched_h.get_nanbox_u64()),
                    std::ptr::null(),
                    0,
                ) {
                    return result;
                }
                // `Invoke` must call the value returned by `GetV`. A present
                // non-callable property throws rather than silently selecting
                // the native fallback (#5901).
                throw_object_to_string_not_function();
            }
        }
        return js_native_call_method(
            receiver.get_nanbox_f64(),
            b"toString".as_ptr() as *const i8,
            "toString".len(),
            std::ptr::null(),
            0,
        );
    }
    if let Some(result) = call_object_to_string_method(receiver.get_nanbox_f64()) {
        return result;
    }
    // `Invoke(O, "toString")`: a receiver the by-name field read does not
    // answer (an error, an array, any builtin with its own header) still
    // resolves `toString` on its [[Prototype]] chain (`Error.prototype`,
    // `Array.prototype`), as every other method call does.
    js_native_call_method(
        receiver.get_nanbox_f64(),
        b"toString".as_ptr() as *const i8,
        "toString".len(),
        std::ptr::null(),
        0,
    )
}

/// The body of `%Object.prototype.toLocaleString%`.
///
/// Keep this separate from [`js_object_default_to_locale_string`], which is
/// the source-level `value.toLocaleString()` dispatcher. Redispatching that
/// method from inside its own built-in thunk finds the same own property on
/// `Object.prototype` (or on an object that aliases the built-in) and recurses
/// until the native stack overflows. ECMA-262 requires only an invocation of
/// the receiver's `toString` here.
pub(crate) unsafe fn js_object_prototype_to_locale_string(receiver: f64) -> f64 {
    let jsval = JSValue::from_bits(receiver.to_bits());
    if jsval.is_undefined() || jsval.is_null() {
        throw_object_to_locale_string_nullish_receiver();
    }
    invoke_receiver_to_string(receiver)
}

pub(crate) unsafe fn js_object_default_to_locale_string(receiver: f64) -> f64 {
    let jsval = JSValue::from_bits(receiver.to_bits());
    if jsval.is_undefined() || jsval.is_null() {
        throw_object_to_locale_string_nullish_receiver();
    }
    let key = class_holder::MethodKey::bytes(b"toLocaleString");
    if let Some(result) = call_object_proto_name(receiver, &key, std::ptr::null(), 0) {
        return result;
    }
    // #2808: numbers use `Number.prototype.toLocaleString` (thousands
    // separators), so a number element / receiver formats as `1,000.5` rather
    // than the bare `toString` form. Locale/option-aware grouping is not yet
    // modeled — the default-locale grouping matches Node's en-US output for
    // the common integer/decimal cases.
    if jsval.is_number() {
        let s = crate::date::js_number_to_locale_string(jsval.as_number());
        return f64::from_bits(JSValue::string_ptr(s).bits());
    }
    // #2808: a Date value uses `Date.prototype.toLocaleString` (date+time
    // rendering) rather than `[object Date]`.
    if crate::date::is_date_value(receiver) {
        let ts = crate::date::date_cell_timestamp(receiver);
        let s = crate::date_hook_slots::js_date_to_locale_string(ts);
        return f64::from_bits(JSValue::string_ptr(s).bits());
    }
    // #5580: a `Temporal.*` value formats via its own `toLocaleString` (a
    // calendar-aware, type-specific rendering plus the spec's calendar-mismatch
    // `RangeError`) rather than the `[object Object]` default.  Calls that
    // carry locale/options args bypass `Expr::DateToLocaleString` and reach
    // the Temporal dispatch via the generic method-call path (which preserves
    // args).  Only the zero-arg form arrives here; dispatch it with an empty
    // slice so the Temporal method applies its type-appropriate defaults.
    if crate::temporal::is_temporal_value(receiver) {
        return crate::temporal::hooked::call_method(receiver, "toLocaleString", &[]);
    }
    // #7428: a BigInt receiver must format through
    // `BigInt.prototype.toLocaleString`, i.e. with the DEFAULT locale's digit
    // grouping — `(12345678901234567890n).toLocaleString()` is
    // `"12,345,678,901,234,567,890"`, not the bare digits.
    //
    // Without this arm a BigInt falls through to the generic tail below, whose
    // job is Object.prototype.toLocaleString's "Invoke(O, 'toString')" — and
    // `BigInt.prototype.toString` has no grouping. That tail is correct for the
    // receivers it is written for; a BigInt simply is not one of them, the same
    // way a number and a Date are handled above rather than left to it.
    //
    // Only the ZERO-ARG form reaches here at all: codegen lowers
    // `x.toLocaleString()` to `Expr::DateToLocaleString`, while any call
    // carrying locales/options goes down the generic method-call path to
    // `bigint_proto_to_locale_string_thunk`. That asymmetry is why the explicit
    // `toLocaleString(undefined)` was already correct while the bare call was
    // not — the two forms never met.
    if jsval.is_bigint() {
        let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
        if let Some(s) = crate::intl::hooked::bigint_to_locale_string(receiver, undef, undef) {
            return f64::from_bits(JSValue::string_ptr(s).bits());
        }
    }
    // Primitive receivers (including pointer-tagged Symbols) inherit the
    // Object method but resolve `toString` on their own prototype chain.
    if !jsval.is_pointer() || crate::symbol::js_is_symbol(receiver) != 0 {
        return invoke_receiver_to_string(receiver);
    }
    // #8139: an ARRAY receiver. The HIR folds the zero-arg
    // `x.toLocaleString()` on ANY receiver to `Expr::DateToLocaleString`
    // (`lower/expr_call/url_date_instance.rs`), so this function answers every
    // such call. (A typed array or byte view was answered by the lookup above.)
    // `js_native_call_method` is NOT an option here: its `common_methods`
    // `toLocaleString` arm calls straight back into this function.
    if jsval.is_pointer() {
        let addr = jsval.as_pointer::<u8>() as usize;
        if crate::value::addr_class::is_above_handle_band(addr) {
            let obj_type = crate::value::addr_class::try_read_gc_header(addr)
                .map(|header| header.obj_type)
                .unwrap_or(0);
            if crate::gc_type_is_array!(obj_type) || obj_type == crate::gc::GC_TYPE_LAZY_ARRAY {
                let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
                let s = crate::array::js_array_to_locale_string(
                    addr as *const crate::array::ArrayHeader,
                    undef,
                    undef,
                );
                return f64::from_bits(JSValue::string_ptr(s).bits());
            }
        }
    }

    // An own `toLocaleString` closure wins over the default rendering —
    // notably `%TypedArray%.prototype.toLocaleString()` invoked as a method ON
    // the prototype object itself must run the installed brand-check thunk
    // (which throws for the non-TypedArray receiver, test262
    // toLocaleString/invoked-as-method).
    {
        let own = crate::object::js_object_get_own_field_or_undef(
            receiver,
            b"toLocaleString".as_ptr(),
            14,
        );
        let own_value = JSValue::from_bits(own.to_bits());
        if let Some(result) = call_primitive_closure_value(receiver, own_value, std::ptr::null(), 0)
        {
            return result;
        }
    }
    invoke_receiver_to_string(receiver)
}

/// #4546: codegen entry point for `value.toLocaleString()` when the
/// receiver's static type is unknown (plain object, string, boolean) — the
/// `Expr::DateToLocaleString` LLVM arm used to mis-route every non-number
/// receiver to `js_date_to_locale_string`, yielding a 1970-epoch
/// "Invalid Date" string. Dispatches on the runtime tag (number → grouping,
/// Date → date string, object → custom/`[object Object]`). Returns an
/// already-NaN-boxed value.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_to_locale_string(receiver: f64) -> f64 {
    unsafe { js_object_default_to_locale_string(receiver) }
}

/// Shared implementation for `Object.prototype.isPrototypeOf`.
pub(crate) unsafe fn js_object_is_prototype_of_value(receiver: f64, target: f64) -> bool {
    // The receiver (and every link in the target's `[[Prototype]]` chain) is
    // compared by raw heap address. Exotic-typed prototype objects —
    // `Array.prototype` is itself a GC_TYPE_ARRAY, `Uint8Array.prototype` a
    // typed-array proto — are NOT `GC_TYPE_OBJECT`, so resolving them with
    // `object_ptr_from_value` (which only accepts GC_TYPE_OBJECT) returned
    // `None` and the walk bailed. #4549: use the raw GC pointer instead.
    let heap_addr = |v: f64| -> Option<usize> {
        gc_pointer_and_type_from_value(v).map(|(ptr, _)| ptr as usize)
    };
    let receiver_addr = match heap_addr(receiver) {
        Some(addr) => addr,
        None => return false,
    };

    if crate::date::is_date_value(target) {
        let proto = crate::object::builtin_prototype_value("Date");
        if let Some(proto_addr) = heap_addr(proto) {
            return proto_addr == receiver_addr;
        }
        return false;
    }

    // A RegExp's `[[Prototype]]` chain is `RegExp.prototype → Object.prototype`.
    // The dedicated RegExp cell has no registered class prototype, so the
    // generic class-id walk below misses it (which is why
    // `RegExp.prototype.isPrototypeOf(re)` returned false). Handle it directly.
    {
        let tv = JSValue::from_bits(target.to_bits());
        if tv.is_pointer()
            && crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
                (tv.as_pointer::<u8>()) as i64,
            ))
            .is_some()
        {
            for name in ["RegExp", "Object"] {
                let proto = crate::object::builtin_prototype_value(name);
                if let Some(proto_addr) = heap_addr(proto) {
                    if proto_addr == receiver_addr {
                        return true;
                    }
                }
            }
            return false;
        }
    }

    let target_jsval = JSValue::from_bits(target.to_bits());
    if !target_jsval.is_pointer() && gc_pointer_and_type_from_value(target).is_none() {
        return false;
    }

    if let Some(target_ptr) = object_ptr_from_value(target) {
        let has_instance_prototype =
            crate::object::prototype_chain::object_static_prototype(target_ptr as usize).is_some();
        if target_ptr as usize == receiver_addr {
            return false;
        }
        // A `new Func()` instance snapshots the function's current
        // `.prototype` via the object prototype side table. Honor that
        // per-instance chain before consulting the synthetic class map,
        // because later `Func.prototype = other` must not rewrite older
        // instances.
        if !has_instance_prototype {
            let mut cid = crate::object::js_object_get_class_id(target_ptr as *const ObjectHeader);
            let mut depth = 0usize;
            let mut visited: [u32; 32] = [0; 32];
            while cid != 0 && depth < visited.len() {
                if visited[..depth].contains(&cid) {
                    break;
                }
                visited[depth] = cid;

                let proto_obj = crate::object::class_registry::class_prototype_object(cid);
                let mut next_cid = 0;
                if !proto_obj.is_null() {
                    if proto_obj as usize == receiver_addr {
                        return true;
                    }
                    next_cid =
                        crate::object::js_object_get_class_id(proto_obj as *const ObjectHeader);
                }

                if next_cid != 0 && next_cid != cid {
                    cid = next_cid;
                    depth += 1;
                    continue;
                }

                match crate::object::class_registry::get_parent_class_id(cid) {
                    Some(parent_id) if parent_id != 0 && parent_id != cid => {
                        cid = parent_id;
                        depth += 1;
                    }
                    _ => break,
                }
            }
        }
    } else {
        let (_, target_gc_type) = match gc_pointer_and_type_from_value(target) {
            Some(info) => info,
            None => return false,
        };
        // #4549: arrays and typed arrays are objects whose `[[Prototype]]`
        // chain is modeled (`Array.prototype` → `Object.prototype`,
        // `Uint8Array.prototype` → `%TypedArray%.prototype` →
        // `Object.prototype`), so they must reach the generic walk below.
        // `Array.prototype.isPrototypeOf([1, 2])` and `Object.prototype.isPrototypeOf([])`
        // answer `true`.
        // #4554: ArrayBuffer / SharedArrayBuffer use BufferHeader storage
        // without a GcHeader for small buffers, but they still have a modeled
        // prototype chain via `js_object_get_prototype_of`.
        if target_gc_type != crate::gc::GC_TYPE_CLOSURE
            && target_gc_type != crate::gc::GC_TYPE_ERROR
            && crate::gc_type_is_not_array!(target_gc_type)
            && !crate::gc::is_typed_array_type(target_gc_type)
            && !crate::gc::is_buffer_family_type(target_gc_type)
        {
            return false;
        }
    }

    let mut current = target;
    for _ in 0..32 {
        let current_addr = heap_addr(current);
        let proto = crate::object::js_object_get_prototype_of(current);
        let proto_jsval = JSValue::from_bits(proto.to_bits());
        if proto_jsval.is_null() || proto_jsval.is_undefined() {
            break;
        }
        let proto_addr = match heap_addr(proto) {
            Some(addr) => addr,
            None => break,
        };
        if current_addr == Some(proto_addr) {
            break;
        }
        if proto_addr == receiver_addr {
            return true;
        }
        current = proto;
    }

    false
}
