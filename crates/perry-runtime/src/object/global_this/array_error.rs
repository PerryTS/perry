use super::*;

pub(crate) fn global_this_rest_array_values(rest: f64) -> Vec<f64> {
    let value = crate::value::JSValue::from_bits(rest.to_bits());
    if !value.is_pointer() {
        return Vec::new();
    }
    let arr = value.as_pointer::<crate::array::ArrayHeader>();
    if arr.is_null() {
        return Vec::new();
    }
    let len = crate::array::js_array_length(arr);
    (0..len)
        .map(|i| crate::array::js_array_get_f64(arr, i))
        .collect()
}

/// The call's arguments as a slice (`FN_REST_NATIVE_ARGS` bodies).
///
/// # Safety
/// `args` holds `len` values, or is null when `len` is 0.
#[inline]
pub(super) unsafe fn native_args<'a>(args: *const f64, len: usize) -> &'a [f64] {
    if args.is_null() || len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args, len)
    }
}

/// `hasOwnProperty.call(o, k)`: the target VALUE is the realm's
/// `Object.prototype.hasOwnProperty` (its info names that body), so the call is
/// that body with `this = o`. Asked of the callee on every call; nothing is
/// kept. An object or nullish `o` only: a primitive takes the intrinsic.
#[inline(always)]
pub(in crate::object) unsafe fn has_own_property_call(target: f64, args: &[f64]) -> Option<f64> {
    let closure =
        (target.to_bits() & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
    let info = (*closure).info.as_ref()?;
    if !std::ptr::eq(
        info.code,
        object_prototype_has_own_property_thunk as *const u8,
    ) {
        return None;
    }
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let this = args.first().copied().unwrap_or(undef);
    let bits = this.to_bits();
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG
        && bits != crate::value::TAG_UNDEFINED
        && bits != crate::value::TAG_NULL
    {
        return None;
    }
    let key = args.get(1).copied().unwrap_or(undef);
    Some(crate::object::object_ops::has_own::object_prototype_has_own_property(this, key))
}

/// `Function.prototype.call` as a value: takes its arguments in place
/// (`FN_REST_NATIVE_ARGS`, no rest array) and runs the one `call` body
/// (`run_function_intrinsic`) the method form runs, so both see the same
/// class-constructor TypeError, static bound-method receiver and native
/// construction aliases.
// Codegen names this body by its symbol to dispatch `f.call(..)` on the
// value found (`emit_call_lane`).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_function_prototype_call_body(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let target = f64::from_bits(this.bits());
    let args_ptr = if len == 0 { std::ptr::null() } else { args };
    // This body IS `Function.prototype.call`: a call site that read this
    // value calls it, so a closure target is entered here, whatever found it.
    // The plain call first, as the method form runs it.
    if let Some(result) =
        crate::object::native_call_method::run_function_intrinsic(target, "call", args_ptr, len)
    {
        return result;
    }
    let tb = target.to_bits();
    if tb & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr((tb & crate::value::POINTER_MASK) as usize)
    {
        let all = native_args(args, len);
        if let Some(value) = has_own_property_call(target, all) {
            return value;
        }
        if let Some(value) = crate::object::native_call_method::compiled_target_call(
            false,
            target,
            all.as_ptr(),
            all.len(),
        ) {
            return value;
        }
    }
    // A callable the intrinsic does not model (a native function handle).
    let args = native_args(args, len);
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let (this_arg, rest) = match args.split_first() {
        Some((first, rest)) => (*first, rest),
        None => (undef, &[][..]),
    };
    crate::closure::call_with_explicit_this(
        target,
        this_arg,
        rest,
        crate::closure::ReceiverBinding::Coerce,
    )
}

/// `Function.prototype.bind` as a real callable thunk. Reads the target
/// function from its `this` argument (set by `.call`/`.apply`/`Reflect.apply`),
/// flattens `(thisArg, ...boundArgs)` into one argument list, and delegates to
/// `js_function_bind` (which builds the BOUND_FUNCTION closure).
///
/// Previously `bind` was installed as a *no-op* proto method, so calling it as
/// a value — `Reflect.apply(Function.prototype.bind, fn, [thisArg])` or
/// `Function.prototype.bind.apply(fn, …)` — returned `undefined` instead of a
/// bound function. The `Function.prototype.call.bind(method)` uncurry idiom in
/// `call-bind-apply-helpers` (used by call-bound → side-channel → qs → Stripe)
/// hit exactly this: `Reflect.apply(bind, call, [fn])` yielded `undefined`.
pub(crate) unsafe extern "C" fn function_prototype_bind_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let target = f64::from_bits(this.bits());
    // `(thisArg, ...boundArgs)` is exactly the call's own argument list; the
    // `bind` body (the method form's) builds the bound function from it.
    let args_ptr = if len == 0 { std::ptr::null() } else { args };
    // This is the bind body already; its implementation owns the callable
    // brand check. Do not re-dispatch by name and classify the target twice.
    crate::closure::js_function_bind(target, args_ptr, len)
}

pub(crate) extern "C" fn global_this_set_timeout_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
    delay: f64,
    rest: f64,
) -> f64 {
    let callback = unsafe { crate::timer::js_timer_validate_callback(callback, 0) };
    let args = global_this_rest_array_values(rest);
    if args.is_empty() {
        crate::value::js_nanbox_pointer(crate::timer::js_set_timeout_callback(callback, delay))
    } else {
        crate::value::js_nanbox_pointer(unsafe {
            crate::timer::js_set_timeout_callback_args(
                callback,
                delay,
                args.as_ptr(),
                args.len() as i32,
            )
        })
    }
}

pub(crate) extern "C" fn global_this_clear_timeout_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::timer::js_clear_timeout_value(arg);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) extern "C" fn global_this_set_interval_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
    delay: f64,
    rest: f64,
) -> f64 {
    let callback = unsafe { crate::timer::js_timer_validate_callback(callback, 1) };
    let args = global_this_rest_array_values(rest);
    if args.is_empty() {
        crate::value::js_nanbox_pointer(crate::timer::setInterval(callback, delay))
    } else {
        crate::value::js_nanbox_pointer(unsafe {
            crate::timer::js_set_interval_callback_args(
                callback,
                delay,
                args.as_ptr(),
                args.len() as i32,
            )
        })
    }
}

pub(crate) extern "C" fn global_this_clear_interval_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::timer::js_clear_interval_value(arg);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) extern "C" fn global_this_set_immediate_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
    rest: f64,
) -> f64 {
    let callback = unsafe { crate::timer::js_timer_validate_callback(callback, 2) };
    let args = global_this_rest_array_values(rest);
    if args.is_empty() {
        crate::value::js_nanbox_pointer(crate::timer::js_set_immediate_callback(callback))
    } else {
        crate::value::js_nanbox_pointer(unsafe {
            crate::timer::js_set_immediate_callback_args(callback, args.as_ptr(), args.len() as i32)
        })
    }
}

pub(crate) extern "C" fn global_this_clear_immediate_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::timer::js_clear_immediate_value(arg);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) extern "C" fn global_this_queue_microtask_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    let callback = unsafe { crate::timer::js_timer_validate_callback(callback, 3) };
    crate::builtins::js_queue_microtask(callback);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Thunk for `Object.prototype.toString` exposed as a callable closure
/// value. Mirrors `Object.prototype.toString.call(x)` — returns the
/// `"[object Tag]"` string for the `this` receiver.
///
/// Tag detection uses the same coarse NaN-box / GC-type discrimination
/// the rest of the runtime relies on: arrays → `"[object Array]"`,
/// strings → `"[object String]"`, null/undefined → matching tags,
/// numbers/bools/functions → primitive/builtin tags, generic objects →
/// `"[object Object]"`.
///
/// Unblocks ramda's `_isArguments.js` IIFE which evaluates
/// `Object.prototype.toString.call(arguments)` at module-init time
/// — pre-fix the chained `Object.prototype.toString` read returned
/// `undefined`, so the `.call` access threw before the IIFE body ran.
pub(crate) extern "C" fn object_prototype_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    // Delegate to the canonical `js_object_to_string` so this callable form
    // (`const f = Object.prototype.toString; f.call(x)`) shares the full brand
    // table (Map/Set/WeakMap/Promise/RegExp/Symbol/BigInt/typed arrays/Date/
    // buffers/…). Previously this thunk duplicated a coarse discrimination that
    // mis-tagged typed arrays as `[object Number]` and everything beyond
    // Array/Error/Date as `[object Object]`.
    let this_bits = this.bits();
    unsafe { crate::object::js_object_to_string(f64::from_bits(this_bits)) }
}

pub(crate) extern "C" fn object_prototype_is_prototype_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    // Spec 20.1.3.3 step order: if V is not an Object, return false FIRST —
    // `Object.prototype.isPrototypeOf.call(undefined, 1)` is `false`, not a
    // TypeError. Symbols are POINTER_TAG'd in Perry but are primitives.
    let value_jsv = JSValue::from_bits(value.to_bits());
    if !value_jsv.is_pointer() || unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        return f64::from_bits(JSValue::bool(false).bits());
    }
    // Step 2, ToObject(this): `.call(null, obj)` / `.call(undefined, obj)`
    // must throw a TypeError, matching the sibling Object.prototype methods.
    let this_jsv = JSValue::from_bits(this_value.to_bits());
    if this_jsv.is_null() || this_jsv.is_undefined() {
        super::super::object_ops::throw_object_type_error(
            b"Object.prototype.isPrototypeOf called on null or undefined",
        );
    }
    f64::from_bits(
        JSValue::bool(unsafe { super::super::js_object_is_prototype_of_value(this_value, value) })
            .bits(),
    )
}

/// #4533: native error subclass constructors whose `[[Prototype]]` is `Error`
/// (their `.prototype.[[Prototype]]` already links to `Error.prototype`).
///
/// `SuppressedError` belongs here for the same reason the NativeErrors do —
/// ECMA-262 (explicit resource management) gives `%SuppressedError%` the
/// `[[Prototype]]` `%Error%` and `%SuppressedError.prototype%` the
/// `[[Prototype]]` `%Error.prototype%`. Omitting it did not merely lose
/// `Object.getPrototypeOf(SuppressedError.prototype) === Error.prototype`: once
/// `js_instanceof` started answering `x instanceof Error` from the instance's
/// RECORDED prototype chain (#9940), the missing link made that walk answer
/// `false` and short-circuit the `extends_builtin_error(CLASS_ID_SUPPRESSED_ERROR)`
/// registry fact that used to carry it, so `new SuppressedError(…) instanceof
/// Error` regressed to `false`.
pub(crate) fn is_native_error_subclass_constructor(name: &str) -> bool {
    matches!(
        name,
        "TypeError"
            | "RangeError"
            | "SyntaxError"
            | "ReferenceError"
            | "EvalError"
            | "URIError"
            | "AggregateError"
            | "SuppressedError"
    )
}

pub(crate) extern "C" fn date_prototype_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    // ECMA-262 21.4.4.41 Date.prototype.toString does `thisTimeValue(this)`,
    // which throws a TypeError when the receiver has no [[DateValue]] slot
    // (`Date.prototype.toString.call(0)`, `.call({})`, `Date.prototype.toString()`
    // with this === Date.prototype). test262 Date/prototype/toString/non-date-receiver.
    if !crate::date::is_date_value(this_value) {
        super::super::object_ops::throw_object_type_error(b"this is not a Date object.");
    }
    let string = crate::date_hook_slots::js_date_to_string(this_value);
    crate::value::js_nanbox_string(string as i64)
}

// Codegen names this body by its symbol: `hasOwnProperty.call(o, k)` that
// found this body and `Function.prototype.call`'s enters
// `js_has_own_in` (`emit_call_lane`).
#[unsafe(no_mangle)]
pub(crate) extern "C" fn object_prototype_has_own_property_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    super::super::object_ops::has_own::object_prototype_has_own_property(this_value, key)
}

pub(crate) extern "C" fn object_prototype_property_is_enumerable_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    super::super::js_object_property_is_enumerable(this_value, key)
}

// Annex B §B.2.2 Object.prototype accessor methods — real thunks so reflective
// access (`Object.prototype.__defineGetter__.call(o, k, fn)`, `typeof`) works,
// not just the direct `o.__defineGetter__(...)` native-dispatch path.
pub(crate) extern "C" fn object_prototype_define_getter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
    getter: f64,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, this_value),
        || super::super::js_object_define_getter(this_value, key, getter),
    )
}

pub(crate) extern "C" fn object_prototype_define_setter_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
    setter: f64,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, this_value),
        || super::super::js_object_define_setter(this_value, key, setter),
    )
}

pub(crate) extern "C" fn object_prototype_lookup_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    super::super::js_object_lookup_getter(this_value, key)
}

pub(crate) extern "C" fn object_prototype_lookup_setter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    key: f64,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    super::super::js_object_lookup_setter(this_value, key)
}

pub(crate) extern "C" fn error_prototype_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    let this_jsv = crate::value::JSValue::from_bits(this_value.to_bits());
    // ECMA-262 20.5.3.4 step 2: `If Type(O) is not Object, throw a TypeError`.
    // A Symbol is a POINTER_TAG value (registered-symbol id), so it slips past
    // the `is_pointer` gate — reject it explicitly (test262 Error/prototype/
    // toString/invalid-receiver, which drives undefined/null/1/true/string/
    // Symbol through `.call`).
    if !this_jsv.is_pointer()
        || this_jsv.is_null()
        || this_jsv.is_undefined()
        || unsafe { crate::symbol::js_is_symbol(this_value) } != 0
    {
        super::super::object_ops::throw_object_type_error(
            b"Error.prototype.toString called on non-object",
        );
    }
    let raw = crate::value::js_nanbox_get_pointer(this_value) as *const u8;
    if raw.is_null() || !crate::object::is_valid_obj_ptr(raw) {
        super::super::object_ops::throw_object_type_error(
            b"Error.prototype.toString called on non-object",
        );
    }

    // Each property read allocates its key; the receiver is re-read after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this_value);
    // Node's internal errors override `toString` with `Name [CODE]: message`.
    let gc_header = unsafe { raw.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader };
    let code = if unsafe { (*gc_header).obj_type } == crate::gc::GC_TYPE_ERROR {
        crate::node_submodules::error_code_for_error(raw.cast())
    } else {
        None
    };
    let name = error_to_string_property(this.get_nanbox_f64(), b"name", "Error");
    let message = error_to_string_property(this.get_nanbox_f64(), b"message", "");
    let result = if let Some(code) = code {
        format!("{name} [{code}]: {message}")
    } else if name.is_empty() {
        message
    } else if message.is_empty() {
        name
    } else {
        format!("{name}: {message}")
    };
    let s = crate::string::js_string_from_bytes(result.as_ptr(), result.len() as u32);
    crate::value::js_nanbox_string(s as i64)
}

fn error_to_string_property(this_value: f64, key: &'static [u8], default: &str) -> String {
    let key_ptr = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let obj = crate::value::js_nanbox_get_pointer(this_value) as *const ObjectHeader;
    let value = crate::object::js_object_get_field_by_name_f64(obj, key_ptr);
    let value_jsv = crate::value::JSValue::from_bits(value.to_bits());
    if value_jsv.is_undefined() {
        return default.to_string();
    }
    // ECMA-262 20.5.3.4 step 6/10: `msg`/`name` are coerced with ToString,
    // which throws a TypeError for a Symbol (test262 Error/prototype/toString/
    // tostring-message-throws-symbol). `js_jsvalue_to_string` otherwise renders
    // `Symbol(desc)` and swallows the throw.
    crate::builtins::reject_symbol_to_string(value);
    let string = crate::value::js_jsvalue_to_string(value);
    unsafe { string_header_to_owned(string) }
}

unsafe fn string_header_to_owned(ptr: *const crate::StringHeader) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    let len = (*ptr).byte_len as usize;
    String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
}

pub(crate) extern "C" fn object_prototype_value_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    unsafe { super::super::js_object_default_value_of(this_value) }
}

pub(crate) extern "C" fn object_prototype_to_locale_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_value = f64::from_bits(this.bits());
    unsafe { super::super::js_object_prototype_to_locale_string(this_value) }
}

/// Spec `CreateListFromArrayLike`'s implementation-defined cap on the
/// generic index-walk (Node/V8 throw a `RangeError` — "Maximum call stack
/// size exceeded" or "Invalid array length" depending on magnitude — well
/// before honoring a huge `length`). Chosen generously above any legitimate
/// argument list while still bounding the loop/allocation below.
const MAX_GENERIC_ARRAY_LIKE_LENGTH: i64 = 1_000_000;

fn throw_apply_range_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg))
}

unsafe fn function_apply_args(args_array: f64) -> Vec<f64> {
    let value = JSValue::from_bits(args_array.to_bits());
    if value.is_undefined() || value.is_null() {
        return Vec::new();
    }
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        if !crate::builtins::arithmetic::js_value_is_object(args_array) {
            throw_type_error_message(b"CreateListFromArrayLike called on non-object");
        }
        // Indexed accessors can collect even on an actual Array. The generic
        // engine roots every preceding result across each following Get.
        return generic_array_like_to_vec(args_array);
    }
    // IsArray follows a Proxy's target, but the Proxy value is not an
    // ArrayHeader. CreateListFromArrayLike must observe its length/index get
    // traps (and revoked-proxy errors) through ordinary property access.
    if crate::proxy_hooks::proxy_is_proxy(args_array) == 1 {
        return generic_array_like_to_vec(args_array);
    }

    // An arguments OBJECT is array-like but fails the IsArray check below —
    // unpack it via its registry (`fn.apply(this, arguments)`).
    if value.is_pointer() {
        let raw = (value.bits() & crate::value::POINTER_MASK) as usize;
        if let Some(values) =
            super::super::arguments_object_to_vec(raw as *const super::super::ObjectHeader)
        {
            return values;
        }
    }
    let is_array = JSValue::from_bits(crate::array::js_array_is_array(args_array).to_bits());
    // A Proxy of an array is an array-like read through its traps.
    if is_array.is_bool() && is_array.as_bool() && !value.is_handle() {
        let arr = if value.is_pointer() {
            value.as_pointer::<crate::array::ArrayHeader>()
        } else if (args_array.to_bits() >> 48) == 0 {
            args_array.to_bits() as *const crate::array::ArrayHeader
        } else {
            std::ptr::null()
        };
        if arr.is_null() {
            return Vec::new();
        }
        let len = crate::array::js_array_length(arr) as usize;
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            out.push(f64::from_bits(
                crate::array::js_array_get(arr, i as u32).bits(),
            ));
        }
        return out;
    }
    // Spec `CreateListFromArrayLike` (7.3.24) step 2: a non-nullish,
    // non-object `argArray` is a `TypeError` — a Symbol/Number/String/
    // Boolean/BigInt was passed directly to `.apply` (test262
    // apply/argarray-not-object). Nullish was already handled above; a real
    // Array and an arguments object were handled above too, so anything left
    // that isn't an Object must be a primitive. A `Symbol` is POINTER_TAG'd
    // like a real heap object, so `!value.is_pointer()` alone doesn't catch
    // it — check `js_is_symbol` explicitly.
    if !crate::builtins::arithmetic::js_value_is_object(args_array) {
        throw_type_error_message(b"CreateListFromArrayLike called on non-object");
    }
    generic_array_like_to_vec(args_array)
}

fn throw_type_error_message(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// Generic `CreateListFromArrayLike` (spec 7.3.24) for an `argArray` that is
/// neither an arguments object nor a real Array — notably a Proxy or plain
/// object with a numeric `length` and indexed properties. Reads `length` via
/// `Get` (ToNumber-coerced, clamped to `ToLength`), then reads each index
/// `0..length` via `Get` in order. `js_get_property` is the generic
/// dynamic-property-get entry point (Proxy-trap aware, throws through on
/// failure) also used by codegen for computed member access — so a throwing
/// `length`/indexed `Get` trap propagates as the abrupt completion the spec
/// requires (test262 built-ins/Function/prototype/apply/get-index-abrupt),
/// instead of being silently swallowed into an empty list.
///
/// `args_array` and every collected element are rooted in a
/// `RuntimeHandleScope` for the duration of the walk: each `js_get_property`
/// call can run arbitrary JS (a getter, a Proxy trap) that may trigger a GC
/// cycle, and a plain `Vec<f64>` accumulator lives on the Rust heap — outside
/// the conservative stack scanner's reach — so an already-collected heap
/// pointer would go stale under a moving/evacuating cycle without explicit
/// rooting.
pub(crate) unsafe fn generic_array_like_to_vec(args_array: f64) -> Vec<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let array_handle = scope.root_nanbox_f64(args_array);
    let len_key = b"length";
    let len_val = crate::value::js_get_property(
        array_handle.get_nanbox_f64(),
        len_key.as_ptr() as i64,
        len_key.len() as i64,
    );
    // Spec `ToLength` runs `ToIntegerOrInfinity`, which itself runs
    // `ToNumber` — and `ToNumber(BigInt)` is a `TypeError`, not an implicit
    // narrowing conversion (test262 length-property-is-bigint-value).
    let len_num = crate::builtins::js_number_coerce(len_val);
    let len = if len_num.is_nan() {
        0
    } else {
        let n = len_num.trunc();
        if n <= 0.0 {
            0
        } else if n > 9_007_199_254_740_991.0 {
            9_007_199_254_740_991_i64
        } else {
            n as i64
        }
    };
    if len > MAX_GENERIC_ARRAY_LIKE_LENGTH {
        throw_apply_range_error(b"Maximum call stack size exceeded");
    }
    let mut handles = Vec::with_capacity(len as usize);
    for i in 0..len {
        let key = i.to_string();
        let v = crate::value::js_get_property(
            array_handle.get_nanbox_f64(),
            key.as_ptr() as i64,
            key.len() as i64,
        );
        handles.push(scope.root_nanbox_f64(v));
    }
    crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&handles)
}

/// Codegen entry for a statically known proxy's `call` / `apply` invocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_function_apply_proxy(
    target: f64,
    receiver: f64,
    args_array: f64,
) -> f64 {
    function_apply_proxy(target, receiver, args_array)
}

// Generated code is the only caller of this exported bridge; retain it in
// the reduced-runtime bitcode build as well as ordinary static archives.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_FUNCTION_APPLY_PROXY: unsafe extern "C" fn(f64, f64, f64) -> f64 =
    js_function_apply_proxy;

/// Shared by builtin method-value invocation and direct `.apply` dispatch.
pub(crate) unsafe fn function_apply_proxy(target: f64, receiver: f64, args_array: f64) -> f64 {
    if !crate::proxy::is_callable_function(target) {
        crate::closure::throw_not_callable();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    // Validate and snapshot CreateListFromArrayLike before invoking the trap.
    // The proxy bridge roots the values and builds a fresh Array, including
    // for nullish (empty) argument lists.
    let args = function_apply_args(args_array);
    crate::proxy_hooks::call_proxy_value_with_this(
        target.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
        &args,
    )
}

// Codegen names this body by its symbol to dispatch `f.apply(..)` on the
// value found (`emit_apply_lane`).
#[unsafe(no_mangle)]
pub(crate) extern "C" fn function_prototype_apply_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    this_arg: f64,
    args_array: f64,
) -> f64 {
    unsafe {
        let target = f64::from_bits(this.bits());
        // The one `apply` body the method form runs.
        let pair = [this_arg, args_array];
        if let Some(result) = crate::object::native_call_method::run_function_intrinsic(
            target,
            "apply",
            pair.as_ptr(),
            pair.len(),
        ) {
            return result;
        }
        // A callable the intrinsic does not model (a native function handle).
        // Building the list can run user code, so the callee and receiver are
        // held across it.
        let scope = crate::gc::RuntimeHandleScope::new();
        let target_h = scope.root_nanbox_f64(target);
        let this_h = scope.root_nanbox_f64(this_arg);
        let args = function_apply_args(args_array);
        crate::closure::call_with_explicit_this(
            target_h.get_nanbox_f64(),
            this_h.get_nanbox_f64(),
            &args,
            crate::closure::ReceiverBinding::Coerce,
        )
    }
}

/// #4101: `Function.prototype.toString` as a real callable thunk. Takes the
/// receiver as its `this` argument (set by `.call`/`.apply`'s runtime arm), then:
///   • throws a `TypeError` when `this` is not callable (the spec brand check
///     deferred from #4098 — `Function.prototype.toString.call({})`), and
///   • otherwise returns the function's reconstructed source text.
/// A dedicated thunk (rather than the shared no-op) so the brand check is
/// scoped to `Function.prototype.toString` and never fires for the lenient
/// `Object.prototype.toString` (which keeps its own real thunk).
pub(crate) extern "C" fn function_prototype_to_string_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_bits = this.bits();
    let this_jsv = JSValue::from_bits(this_bits);
    let raw = if this_jsv.is_pointer() {
        (this_bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else {
        0
    };
    if raw == 0 || !crate::closure::is_closure_ptr(raw) {
        // A Proxy whose target is callable is itself callable; its source is
        // never introspectable, so the spec mandates the NativeFunction form.
        let this_val = f64::from_bits(this_bits);
        if crate::proxy_hooks::proxy_is_proxy(this_val) == 1
            && crate::proxy_hooks::proxy_wraps_callable(this_val)
        {
            let s = "function () { [native code] }";
            let str_ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            return f64::from_bits(JSValue::string_ptr(str_ptr).bits());
        }
        // A class constructor (a class function object) is a function
        // value; #9413 retains its source text at compile time, so answer with
        // that and keep the NativeFunction form only for classes with none.
        if let Some(cid) = super::super::native_module::class_ref_id(this_val) {
            let s = super::super::class_registry::class_ref_to_string(cid);
            let str_ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            return f64::from_bits(JSValue::string_ptr(str_ptr).bits());
        }
        // A per-evaluation class object (`ClassExprFresh`) is a function too.
        if let Some(source) = super::super::field_get_set::class_object_source_text(this_val) {
            let str_ptr = crate::string::js_string_from_bytes(source.as_ptr(), source.len() as u32);
            return f64::from_bits(JSValue::string_ptr(str_ptr).bits());
        }
        super::super::object_ops::throw_object_type_error(
            b"Function.prototype.toString requires that 'this' be a Function",
        );
    }
    let s = crate::node_vm::function_source_for_closure(raw);
    let str_ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(JSValue::string_ptr(str_ptr).bits())
}

/// Thunk for `Array.prototype.slice` exposed as a real callable closure
/// value. Takes the array receiver as its `this` argument (set by
/// `Function.prototype.call`/`.apply`'s runtime arm in
/// `js_native_call_method`) and forwards ordinary array-like objects to the
/// generic engine or real arrays to the shared dense slice-value helper.
///
/// Coerces start/end through the shared array slice helper, with
/// `undefined` mapping to `0` for start and end-of-array for end — matching
/// `Array.prototype.slice`'s ECMA-262 defaults.
///
/// Unblocks the `Array.prototype.slice.call(list, …)` pattern that
/// ramda's curry/variadic helpers use heavily (refs `_curry1`,
/// `_curry2`, and every variadic op like `addIndex`/`addIndexRight`/
/// `useWith`/`unapply`/`flip`/`call`). Without this, `Array.prototype.slice`
/// read off the singleton's empty proto object as `undefined` and the
/// chained `.call` access threw
/// `Cannot read properties of undefined (reading 'call')` at module init.
fn slice_uses_generic_engine(this: crate::closure::JsThis, addr: usize) -> bool {
    // Boxed receivers prove their own GC head; raw module-init words retain
    // the tracked admission before any header read.
    let kind = crate::value::addr_class::pointer_value_header(this.bits())
        .map(|header| header.obj_type)
        .or_else(|| unsafe {
            crate::value::addr_class::try_read_tracked_gc_header(addr)
                .map(|header| header.as_ref().obj_type)
        });
    kind.is_some_and(|kind| {
        crate::gc::is_byte_family_type(kind) || kind == crate::gc::GC_TYPE_SYMBOL
    })
}

pub(crate) extern "C" fn array_prototype_slice_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    start_val: f64,
    end_val: f64,
) -> f64 {
    use crate::value::JSValue;
    let this_bits = this.bits();
    let this_jsv = JSValue::from_bits(this_bits);
    let arr_ptr = if this_jsv.is_pointer() {
        this_jsv.as_pointer::<crate::array::ArrayHeader>()
    } else {
        // A primitive or nullish `this`: ToObject, then the generic body
        // reads `length` and the indexed elements off the wrapper.
        return crate::array::js_arraylike_slice(this.as_f64(), start_val, 1, end_val, 1);
    };
    // A borrowed builtin (`obj.slice = Array.prototype.slice; obj.slice()`)
    // reaches this thunk rather than the HIR ArrayLikeMethod path. Keep the
    // original object intact so LengthOfArrayLike and the result-length guard
    // run before indexed reads; normalizing it would first materialize the
    // entire receiver and narrow a length above u32::MAX. Real arrays,
    // arguments objects, and typed arrays retain the species-aware dense path
    // below.
    if let Some(recv) = crate::array::non_array_object_receiver(arr_ptr) {
        return crate::array::js_arraylike_slice(recv, start_val, 1, end_val, 1);
    }
    // A typed array / Buffer / DataView receiver is not an Array: its
    // ArraySpeciesCreate is ArrayCreate, so `Array.prototype.slice.call(u8)`
    // yields a plain Array of the element values (not a typed-array copy).
    if slice_uses_generic_engine(this, arr_ptr as usize) {
        return crate::array::js_arraylike_slice(
            f64::from_bits(this_bits),
            start_val,
            1,
            end_val,
            1,
        );
    }
    let result = unsafe {
        if let Some(arr) =
            crate::object::arguments_object_to_array(arr_ptr as *const crate::object::ObjectHeader)
        {
            crate::array::js_array_slice_values(arr, start_val, end_val)
        } else {
            crate::array::js_array_slice_values(arr_ptr, start_val, end_val)
        }
    };
    f64::from_bits(crate::value::js_nanbox_pointer(result as i64).to_bits())
}

/// Real callable thunks for the generic `Array.prototype` mutators
/// (`pop`/`shift`/`reverse` — no positional args; `push`/`unshift`/`splice` —
/// variadic). Each takes the call-site receiver as its `this` argument (set by
/// the own-field dispatch and `Function.prototype.call`/`.apply`) and forwards
/// to the shared engine, which mutates a real array via the dense helpers or a
/// plain array-like object via live `Get`/`Set`/`Delete`. Without these, the
/// methods were noop-backed (`global_this_builtin_noop_thunk`), so a borrowed
/// reference (`obj.pop = Array.prototype.pop; obj.pop()` or
/// `Array.prototype.pop.call(obj)`) returned `undefined` / looped.
/// `Array.prototype.values` / `Array.prototype[Symbol.iterator]` (#7760).
///
/// `values` used to be installed by `install_noop_proto_methods`, so it existed
/// and did nothing, and `Array.prototype[Symbol.iterator]` was not an own
/// property at all — `js_object_get_symbol_property` synthesized a
/// receiver-bound method on every read. Two consequences, both spec violations:
///
///   * `Object.getOwnPropertyDescriptor(Array.prototype, Symbol.iterator)` was
///     `undefined`, and the symbol was absent from `getOwnPropertySymbols`,
///     while every other builtin prototype (Map/Set/String/%TypedArray%) had a
///     real descriptor.
///   * saving and restoring the method — `const o = p[Symbol.iterator]; …;
///     p[Symbol.iterator] = o` — left a closure bound to the PROTOTYPE, so the
///     restored iterator threw `next is not a function`. That is the ordinary
///     patch-and-restore idiom, and it also made the whole family untestable
///     against the node oracle (#7542).
///
/// Reading `this` at CALL time is the fix for the second: the value is one
/// function, and `Array.prototype.values.call(arr)` / a restored slot both
/// iterate the receiver they are given.
pub(crate) extern "C" fn array_prototype_values_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    let this = this.as_f64();
    crate::array::array_values_iter(this)
}

pub(crate) extern "C" fn array_prototype_flat_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    depth: f64,
) -> f64 {
    crate::array::js_arraylike_flat(this.as_f64(), depth)
}

/// Real thunks for `Array.prototype.{flatMap,toReversed,toSorted,with,keys,
/// entries}` as values (`Array.prototype.flatMap.call(arrayLike, f)`,
/// `Reflect.apply`). They were no-op thunks that re-dispatched the method by
/// name on `this`, which finds nothing on a non-Array receiver: "flatMap is
/// not a function" for a plain array-like and an empty object for a Proxy.
/// Each runs the spec-generic body on its `this`, which reads a real Array
/// through its dense lanes and anything else through `[[Get]]`.
fn array_proto_generic_read(this: crate::closure::JsThis, method: &str, args: &[f64]) -> f64 {
    // Nothing allocates before the generic body roots its receiver and
    // arguments, so the thunk's own values are passed straight through.
    let this = this.as_f64();
    crate::array::dispatch_arraylike_read_method(this, method, args.as_ptr(), args.len())
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

pub(crate) extern "C" fn array_prototype_to_reversed_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    array_proto_generic_read(this, "toReversed", &[])
}

pub(crate) extern "C" fn array_prototype_to_sorted_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    comparator: f64,
) -> f64 {
    array_proto_generic_read(this, "toSorted", &[comparator])
}

pub(crate) extern "C" fn array_prototype_with_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    index: f64,
    value: f64,
) -> f64 {
    array_proto_generic_read(this, "with", &[index, value])
}

/// `Array.prototype.toSpliced(start, skipCount, ...items)` as a value and on
/// every receiver the call site does not lower to `js_array_to_spliced`.
pub(crate) extern "C" fn array_prototype_to_spliced_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let args = unsafe { native_args(args, argc) };
    array_proto_generic_read(this, "toSpliced", args)
}

pub(crate) extern "C" fn array_prototype_keys_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    array_proto_generic_read(this, "keys", &[])
}

pub(crate) extern "C" fn array_prototype_entries_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    array_proto_generic_read(this, "entries", &[])
}

pub(crate) extern "C" fn array_prototype_pop_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    let this = this.as_f64();
    // A method site can already have resolved this head. Enter the public
    // pop body directly on that layout; it retains all descriptor, hole,
    // prototype-index and integrity guards. Other receivers keep normalization.
    let bits = this.to_bits();
    if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG {
        let addr = (bits & crate::value::POINTER_MASK) as usize;
        if let Some(header) = unsafe { crate::value::addr_class::try_read_gc_header(addr) } {
            if crate::gc_type_is_array!(header.obj_type)
                && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            {
                let array = addr as *mut crate::array::ArrayHeader;
                return crate::array::js_array_pop_f64(array);
            }
        }
    }
    crate::array::array_proto_mutator(this, "pop", std::ptr::null(), 0)
}
pub(crate) extern "C" fn array_prototype_shift_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    let this = this.as_f64();
    crate::array::array_proto_mutator(this, "shift", std::ptr::null(), 0)
}
pub(crate) extern "C" fn array_prototype_reverse_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    let this = this.as_f64();
    crate::array::array_proto_mutator(this, "reverse", std::ptr::null(), 0)
}
/// Keep borrowed variadic arguments in mutable native cells across user
/// setters and traps. The upstream native-list ABI avoids rest Arrays; Moving GC rewrites the cells the shared
/// mutator reads, including when an array-like receiver runs user code.
unsafe fn array_variadic_mutator(
    this: crate::closure::JsThis,
    method: &str,
    args: *const f64,
    len: usize,
) -> f64 {
    use std::cell::UnsafeCell;
    use std::mem::MaybeUninit;
    let values = native_args(args, len);
    let mut stack = [const { MaybeUninit::<UnsafeCell<f64>>::uninit() }; 16];
    let heap;
    let cells: &[UnsafeCell<f64>] = if values.len() <= stack.len() {
        for (slot, value) in stack.iter_mut().zip(values) {
            // GC_STORE_AUDIT(STACK): Writes initialize local MaybeUninit<UnsafeCell<f64>> stack array. Every populated cell is registered by RuntimeHandleScope.root_nanbox_cell before array_proto_mutator can run user setters/traps; scope drops before backing cells (array_error.rs909-935).
            slot.write(UnsafeCell::new(*value));
        }
        std::slice::from_raw_parts(stack.as_ptr().cast(), values.len())
    } else {
        heap = values
            .iter()
            .map(|v| UnsafeCell::new(*v))
            .collect::<Vec<_>>();
        &heap
    };
    // The scope must drop before the cells do.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    for cell in cells {
        scope.root_nanbox_cell(cell);
    }
    crate::array::array_proto_mutator(
        receiver.get_nanbox_f64(),
        method,
        cells.as_ptr().cast(),
        cells.len(),
    )
}

pub(crate) extern "C" fn array_prototype_push_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    // Preserve indexed Set before length Set, including their error order.
    // Reuse the ordinary dispatcher's spec body for the common one-item call
    // and the existing strict length Set for an empty argument list.
    let bits = this.bits();
    if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG {
        let addr = (bits & crate::value::POINTER_MASK) as usize;
        if let Some(header) = unsafe { crate::value::addr_class::try_read_gc_header(addr) } {
            if crate::gc_type_is_array!(header.obj_type) {
                let array = addr as *mut crate::array::ArrayHeader;
                // The ordinary dispatcher renders the rejected NEW index
                // before its spec helper's non-writable length check.
                let frozen = if header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0 {
                    header._reserved & crate::gc::OBJ_FLAG_FROZEN != 0
                } else {
                    crate::array::array_is_frozen(array)
                };
                if argc != 0 && frozen {
                    crate::array::throw_non_extensible_array_push(array);
                }
                if argc == 1 && !args.is_null() {
                    let array = crate::array::js_array_push_f64_spec(array, unsafe { *args });
                    return crate::array::js_array_length(array) as f64;
                }
                if argc == 0 {
                    let length = crate::array::js_array_length(array) as f64;
                    crate::array::js_array_set_length_strict(array, length);
                    return length;
                }
            }
        }
    }
    unsafe { array_variadic_mutator(this, "push", args, argc) }
}
pub(crate) extern "C" fn array_prototype_unshift_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    unsafe { array_variadic_mutator(this, "unshift", args, argc) }
}
pub(crate) extern "C" fn array_prototype_splice_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    unsafe { array_variadic_mutator(this, "splice", args, argc) }
}
pub(crate) extern "C" fn array_prototype_sort_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    comparator: f64,
) -> f64 {
    let this = this.as_f64();
    crate::array::js_arraylike_sort(this, comparator)
}
/// `fill` / `copyWithin` were noop-backed until #6908, so a Proxy receiver
/// (`p.fill(9)` — the method resolves through `Get(proxy, "fill")` to this
/// prototype thunk) and borrowed references silently returned `undefined`.
/// Each routes to the value-generic engine, which takes the dense helper for
/// real arrays, the trap loop for proxies, the live-`Get`/`Set` loop for
/// array-like objects, and ToObject-throws on nullish receivers. A supplied-
/// but-`undefined` trailing argument is normalized to "absent" here (for
/// `fill.start` the ToIntegerOrInfinity coercion makes them equivalent; for
/// the `end` params the spec resolves `undefined` to `len`).
pub(crate) extern "C" fn array_prototype_fill_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let this = this.as_f64();
    let args = unsafe { native_args(args, argc) };
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let value = args.first().copied().unwrap_or(undefined);
    let (has_start, start) = match args.get(1) {
        Some(v) => (1, *v),
        None => (0, 0.0),
    };
    let (has_end, end) = match args.get(2) {
        Some(v) if v.to_bits() != crate::value::TAG_UNDEFINED => (1, *v),
        _ => (0, 0.0),
    };
    crate::array::js_array_fill_generic(this, value, has_start, start, has_end, end)
}
pub(crate) extern "C" fn array_prototype_copy_within_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let this = this.as_f64();
    let args = unsafe { native_args(args, argc) };
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let target = args.first().copied().unwrap_or(undefined);
    let start = args.get(1).copied().unwrap_or(undefined);
    let (has_end, end) = match args.get(2) {
        Some(v) if v.to_bits() != crate::value::TAG_UNDEFINED => (1, *v),
        _ => (0, 0.0),
    };
    crate::array::js_arraylike_copy_within(this, target, start, has_end, end)
}

/// Real thunks for the generic `Array.prototype` iteration / search methods,
/// each routing the call-site receiver (`this`) through the
/// `js_arraylike_*` engine. These replace the previous noop thunks so a
/// reflective resolution — `Array.prototype.map.call(x, …)` through a stored
/// reference, or a method reached through an object whose [[Prototype]] chain
/// contains a real array (`foo.prototype = new Array(…)`; test262
/// filter/15.4.4.20-6-*, some/15.4.4.17-8-*) — runs the real algorithm
/// instead of returning garbage. The native argument-buffer ABI (like
/// `push`/`splice` above) keeps the call independent of the spec `.length`.
macro_rules! array_proto_arraylike_cb_thunk {
    ($name:ident, $engine:path) => {
        #[allow(non_snake_case)] // thunk name mirrors JS API surface
        pub(crate) extern "C" fn $name(
            _c: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            args: *const f64,
            argc: usize,
        ) -> f64 {
            let this = this.as_f64();
            let args = unsafe { native_args(args, argc) };
            let a = |i: usize| {
                args.get(i)
                    .copied()
                    .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
            };
            $engine(this, a(0), a(1))
        }
    };
}
array_proto_arraylike_cb_thunk!(
    array_proto_forEach_thunk,
    crate::array::js_arraylike_forEach
);
array_proto_arraylike_cb_thunk!(array_proto_map_thunk, crate::array::js_arraylike_map);
array_proto_arraylike_cb_thunk!(array_proto_filter_thunk, crate::array::js_arraylike_filter);
array_proto_arraylike_cb_thunk!(
    array_proto_flatMap_thunk,
    crate::array::js_arraylike_flatMap
);
array_proto_arraylike_cb_thunk!(array_proto_some_thunk, crate::array::js_arraylike_some);
array_proto_arraylike_cb_thunk!(array_proto_every_thunk, crate::array::js_arraylike_every);
array_proto_arraylike_cb_thunk!(array_proto_find_thunk, crate::array::js_arraylike_find);
array_proto_arraylike_cb_thunk!(
    array_proto_findIndex_thunk,
    crate::array::js_arraylike_findIndex
);
array_proto_arraylike_cb_thunk!(
    array_proto_findLast_thunk,
    crate::array::js_arraylike_findLast
);
array_proto_arraylike_cb_thunk!(
    array_proto_findLastIndex_thunk,
    crate::array::js_arraylike_findLastIndex
);

macro_rules! array_proto_arraylike_optarg_thunk {
    ($name:ident, $engine:path) => {
        #[allow(non_snake_case)] // thunk name mirrors JS API surface
        pub(crate) extern "C" fn $name(
            _c: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            args: *const f64,
            argc: usize,
        ) -> f64 {
            let this = this.as_f64();
            let args = unsafe { native_args(args, argc) };
            let a = |i: usize| {
                args.get(i)
                    .copied()
                    .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
            };
            $engine(this, a(0), (args.len() > 1) as i32, a(1))
        }
    };
}
array_proto_arraylike_optarg_thunk!(array_proto_reduce_thunk, reduce_engine);
array_proto_arraylike_optarg_thunk!(array_proto_reduceRight_thunk, reduce_right_engine);

// `js_arraylike_reduce*` take (recv, cb, has_init, init) — adapt arg order.
fn reduce_engine(recv: f64, cb: f64, has_init: i32, init: f64) -> f64 {
    crate::array::js_arraylike_reduce(recv, cb, has_init, init)
}
fn reduce_right_engine(recv: f64, cb: f64, has_init: i32, init: f64) -> f64 {
    crate::array::js_arraylike_reduceRight(recv, cb, has_init, init)
}

macro_rules! array_proto_arraylike_search_thunk {
    ($name:ident, $engine:path) => {
        #[allow(non_snake_case)] // thunk name mirrors JS API surface
        pub(crate) extern "C" fn $name(
            _c: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            args: *const f64,
            argc: usize,
        ) -> f64 {
            let this = this.as_f64();
            let args = unsafe { native_args(args, argc) };
            let a = |i: usize| {
                args.get(i)
                    .copied()
                    .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
            };
            $engine(this, a(0), a(1), (args.len() > 1) as i32)
        }
    };
}
array_proto_arraylike_search_thunk!(
    array_proto_indexOf_thunk,
    crate::array::js_arraylike_indexOf
);
array_proto_arraylike_search_thunk!(
    array_proto_lastIndexOf_thunk,
    crate::array::js_arraylike_lastIndexOf
);
array_proto_arraylike_search_thunk!(
    array_proto_includes_thunk,
    crate::array::js_arraylike_includes
);

pub(crate) extern "C" fn array_proto_at_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    idx: f64,
) -> f64 {
    let this = this.as_f64();
    crate::array::js_arraylike_at(this, idx)
}
pub(crate) extern "C" fn array_proto_join_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    sep: f64,
) -> f64 {
    let this = this.as_f64();
    crate::array::js_arraylike_join(this, sep)
}

/// Spec `Array.prototype.toString`: `ToObject(this)`, get the receiver's live
/// `join` property, call it when callable, and otherwise use the intrinsic
/// `Object.prototype.toString`. This must be a real thunk because keeping
/// `Array.prototype.toString.call(x)` reflective is what preserves the generic
/// receiver semantics; rewriting it to `x.toString()` loses the Array method.
pub(crate) extern "C" fn array_prototype_to_string_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this = this.as_f64();
    crate::value::array_prototype_to_string(this)
}

pub(crate) extern "C" fn array_prototype_concat_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    let this = this.as_f64();
    let args = unsafe { native_args(args, argc) };
    crate::array::js_arraylike_concat(this, args.as_ptr(), args.len() as i32)
}

#[cfg(test)]
mod apply_args_tests;
#[cfg(test)]
mod native_args_tests;

#[cfg(test)]
mod variadic_args_tests;

#[cfg(test)]
mod slice_typed_receiver_tests {
    /// `Array.prototype.slice.call(new Uint8Array([115, 116, 200]))` is an
    /// Array of the values (ECMA-262 ArraySpeciesCreate: a non-Array receiver
    /// gets ArrayCreate), so `[].concat(it)` spreads it.
    #[test]
    fn array_prototype_slice_of_a_typed_array_is_an_array() {
        let mut arr = crate::array::js_array_alloc(3);
        for v in [115.0, 116.0, 200.0] {
            arr = crate::array::js_array_push_f64(arr, v);
        }
        let typed = crate::typedarray::js_typed_array_new_from_array(1, arr);
        let this = crate::closure::JsThis::from_f64(f64::from_bits(
            crate::value::JSValue::pointer(typed as *const u8).bits(),
        ));
        let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
        let sliced = super::array_prototype_slice_thunk(std::ptr::null(), this, undef, undef);
        let ptr = crate::value::js_nanbox_get_pointer(sliced) as usize;
        let obj_type = unsafe {
            (*((ptr - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader)).obj_type
        };
        assert_eq!(
            obj_type,
            crate::gc::GC_TYPE_ARRAY,
            "slice of a typed array is an Array"
        );
        let out = ptr as *const crate::array::ArrayHeader;
        assert_eq!(unsafe { (*out).length }, 3);
        assert_eq!(crate::array::js_array_get_f64(out, 2), 200.0);
        let empty = crate::array::js_array_alloc(0);
        let args = [sliced];
        let spread = crate::array::js_array_concat_variadic(empty, args.as_ptr(), 1);
        assert_eq!(
            unsafe { (*spread).length },
            3,
            "concat spreads the sliced Array"
        );
    }
}

/// Check callability before CreateListFromArrayLike can run getters.
#[cfg(feature = "native-host-objects")]
pub(crate) unsafe fn native_function_proto_intrinsic(
    target: f64,
    which: &str,
    args: *const f64,
    len: usize,
) -> Option<f64> {
    if !crate::gc::host_active() || !matches!(which, "call" | "apply") {
        return None;
    }
    if !crate::object::value_is_callable(target) {
        crate::closure::throw_not_callable();
    }
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let input = native_args(args, len);
    let receiver = scope.root_nanbox_f64(input.first().copied().unwrap_or(undefined));
    let list = if which == "apply" {
        function_apply_args(input.get(1).copied().unwrap_or(undefined))
    } else {
        input.get(1..).unwrap_or(&[]).to_vec()
    };
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    Some(crate::object::host_global::call_function(
        target.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
        &list,
    ))
}
