use super::*;

pub(crate) fn normalize_eval_this_body(body: &str) -> Option<String> {
    let mut src = body.trim().trim_end_matches(';').trim();
    for directive in ["\"use strict\"", "'use strict'"] {
        if let Some(rest) = src.strip_prefix(directive) {
            let rest = rest.trim_start();
            if let Some(after_semicolon) = rest.strip_prefix(';') {
                src = after_semicolon.trim().trim_end_matches(';').trim();
            }
        }
    }
    if matches!(src, "this" | "globalThis" | "typeof this") {
        Some(src.to_string())
    } else {
        None
    }
}

pub(crate) extern "C" fn typed_array_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor %TypedArray% requires 'new'")
}

pub(crate) extern "C" fn construct_only_builtin_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor requires 'new'")
}

/// `RegExp(pattern, flags)` called WITHOUT `new` — unlike Map/Set below,
/// RegExp IS callable: ECMA-262 22.2.4 makes the call form construct exactly
/// like `new RegExp(pattern, flags)`, with one identity shortcut — `RegExp(re)`
/// with an existing RegExp and undefined flags returns `re` unchanged.
///
/// The noop-thunk fallback returned `undefined` here, which is how lodash's
/// module init died: `runInContext` rebinds the global (`var RegExp =
/// context.RegExp`) and builds its native-function probe through the call form
/// (`var reIsNative = RegExp('^' + …)`) — the very next `reIsNative.test(...)`
/// threw "Cannot read properties of undefined". Construction mirrors the
/// dynamic-`new` RegExp arm in class_registry/construct.rs.
#[cfg(feature = "regex-engine")]
pub(crate) extern "C" fn regexp_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    pattern: f64,
    flags: f64,
) -> f64 {
    crate::value::js_nanbox_pointer(crate::regex::hooked::construct_call(pattern, flags) as i64)
}

/// Without the regex engine there is no RegExp to construct — keep the
/// pre-existing noop behavior rather than referencing a compiled-out ctor.
#[cfg(not(feature = "regex-engine"))]
pub(crate) extern "C" fn regexp_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _pattern: f64,
    _flags: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

// #4569: Map/Set/WeakMap/WeakSet/WeakRef are constructors — calling them
// without `new` is a TypeError (ECMA-262: an undefined newTarget throws). The
// bare-call form previously fell through to `global_this_builtin_noop_thunk`
// and silently returned `undefined`. (`new Map()` uses the separate
// construct-expression path and is unaffected.)
pub(crate) extern "C" fn map_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor Map requires 'new'")
}

// ECMA-262 28.2.1.1 step 1: `Proxy(...)` without `new` throws a TypeError.
pub(crate) extern "C" fn proxy_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor Proxy requires 'new'")
}

pub(crate) extern "C" fn set_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor Set requires 'new'")
}

pub(crate) extern "C" fn weak_map_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor WeakMap requires 'new'")
}

pub(crate) extern "C" fn weak_set_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor WeakSet requires 'new'")
}

pub(crate) extern "C" fn weak_ref_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor WeakRef requires 'new'")
}

pub(crate) extern "C" fn promise_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    super::super::object_ops::throw_object_type_error(b"Constructor Promise requires 'new'")
}

pub(crate) extern "C" fn global_this_url_pattern_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    input: f64,
    base: f64,
) -> f64 {
    crate::url_hooks::url_pattern_constructor_call(input, base)
}

/// `E(message, options)` called without `new` constructs as `new E(...)`
/// does (ECMA-262 20.5.6.1.1), the `{ cause }` option included.
fn error_constructor_call(kind: u32, message: f64, options: f64) -> f64 {
    let error = crate::error::js_error_new_kind_with_options_from_value(kind, message, options);
    crate::value::js_nanbox_pointer(error as i64)
}

pub(crate) extern "C" fn error_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
    options: f64,
) -> f64 {
    error_constructor_call(crate::error::ERROR_KIND_ERROR, message, options)
}

pub(crate) extern "C" fn type_error_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
    options: f64,
) -> f64 {
    error_constructor_call(crate::error::ERROR_KIND_TYPE_ERROR, message, options)
}

pub(crate) extern "C" fn range_error_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
    options: f64,
) -> f64 {
    error_constructor_call(crate::error::ERROR_KIND_RANGE_ERROR, message, options)
}

pub(crate) extern "C" fn reference_error_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
    options: f64,
) -> f64 {
    error_constructor_call(crate::error::ERROR_KIND_REFERENCE_ERROR, message, options)
}

pub(crate) extern "C" fn syntax_error_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
    options: f64,
) -> f64 {
    error_constructor_call(crate::error::ERROR_KIND_SYNTAX_ERROR, message, options)
}

pub(crate) extern "C" fn eval_error_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
    options: f64,
) -> f64 {
    error_constructor_call(crate::error::ERROR_KIND_EVAL_ERROR, message, options)
}

pub(crate) extern "C" fn uri_error_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
    options: f64,
) -> f64 {
    error_constructor_call(crate::error::ERROR_KIND_URI_ERROR, message, options)
}

/// `AggregateError(errors, message, options)` called without `new`
/// constructs as `new AggregateError(...)` does (ECMA-262 20.5.7.1.1).
pub(crate) extern "C" fn aggregate_error_constructor_call_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    errors: f64,
    message: f64,
    options: f64,
) -> f64 {
    let error = crate::error::js_aggregateerror_new_full(errors, message, options);
    crate::value::js_nanbox_pointer(error as i64)
}

/// Whether `value` is the %Function.prototype% intrinsic object. It is the
/// one ordinary-object-shaped value that is itself a Function: callable
/// (returns `undefined`), tagged `[object Function]`, but NOT a constructor.
///
/// #10497: answered by comparing against THIS realm's memoized intrinsic
/// address (`array::prototype_addr`'s `Function` row) — one TLS load, a header
/// probe for forwarding, and a compare. It used to re-resolve
/// `globalThis.Function` BY NAME and read its `prototype` dynamic property on
/// every call ("safer than holding a raw pointer across GC cycles"), and the
/// universal method dispatcher's own-override check reaches this through
/// `js_object_has_own` on every dispatched call: 5.4% of Perry's excess
/// instructions over Node across 14 packages (#11464). The raw-pointer
/// concern is what the memo's registered root scanner and forwarding-chain
/// healing already answer for `Array.prototype` / `Object.prototype` (#6981),
/// per thread so each `perry/thread` agent compares against its own realm
/// (#7988).
///
/// #10602: `js_new_function_construct` and `is_constructor_value` also ask on
/// every `new F()`; they now pay the compare instead of the lookup.
pub(crate) fn is_function_prototype_object_value(value: f64) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return false;
    }
    is_function_prototype_addr((value.to_bits() & crate::value::POINTER_MASK) as usize)
}

/// Whether the object at `addr` is the %Function.prototype% of its own realm:
/// the agent realm's memoized intrinsic, or the one a native host realm that
/// owns `addr` names (the agent's slot is empty or another realm's there, so
/// it alone would call a host realm's Function.prototype an ordinary object).
#[inline]
pub(crate) fn is_function_prototype_addr(addr: usize) -> bool {
    addr != 0
        && (addr == crate::array::function_prototype_addr()
            || crate::object::class_value::host_function_prototype(addr)
                .is_some_and(|proto| crate::value::js_nanbox_get_pointer(proto) as usize == addr))
}

/// This realm's intrinsic `%<name>.prototype%`, or `undefined` when `name`
/// declares no builtin with a prototype.
///
/// `name` names the INTRINSIC (ECMA-262 Realm [[Intrinsics]]), never the
/// writable `globalThis.<name>` binding: after `globalThis.Date = X`, a Date
/// still inherits from `%Date.prototype%`, not from `X.prototype`. Every
/// family answers from the realm's intrinsic cells
/// (`array::intrinsic_prototype_addr`); `%Object.prototype%` from its own
/// memo (it exists before the realm global), Buffer from its original
/// prototype.
pub(crate) fn builtin_prototype_value(name: &str) -> f64 {
    if name == "Buffer" {
        return crate::object::native_module::buffer_original_prototype_value();
    }
    let addr = if name == "Object" {
        // `%Object.prototype%` exists without the realm global: the pair is
        // built on first use, as for `%Object%` in [`builtin_constructor_value`].
        // The cached row alone answers 0 before `globalThis` is materialized.
        crate::object::ensure_object_intrinsics().1 as usize
    } else {
        match crate::object::BuiltinConstructorIdentity::for_name(name) {
            Some(identity) => crate::array::intrinsic_prototype_addr(identity),
            None => 0,
        }
    };
    if addr == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    crate::value::js_nanbox_pointer(addr as i64)
}

/// This realm's intrinsic constructor `%<name>%`, or `undefined` when `name`
/// declares no builtin. The same realm entry as [`builtin_prototype_value`]:
/// after `globalThis.Promise = X`, "is `C` the builtin Promise" and "what is
/// a promise's inherited `constructor`" still answer `%Promise%`.
pub fn builtin_constructor_value(name: &str) -> f64 {
    let addr = match name {
        "Buffer" => return crate::object::native_module::buffer_constructor_value(),
        "Object" => crate::object::ensure_object_intrinsics().0 as usize,
        _ => match crate::object::BuiltinConstructorIdentity::for_name(name) {
            Some(identity) => crate::array::intrinsic_constructor_addr(identity),
            None => 0,
        },
    };
    if addr == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    crate::value::js_nanbox_pointer(addr as i64)
}

/// #5902: is `value` literally `Array.prototype[method]`?
///
/// The array-like engine treats *any* borrowed builtin closure stored in an
/// own slot as a borrowed **Array** builtin (`classify_own_slot`), which is
/// only true when the borrow actually came off `Array.prototype`.
/// `obj.concat = String.prototype.concat` stores a non-constructable builtin
/// closure too, so it was misread and ran the array algorithm — returning
/// `[obj, "two", undefined]` where the spec (and the working
/// `String.prototype.concat.call(obj, …)` form) gives `"onetwoundefined"`.
///
/// Compared by closure FUNCTION POINTER, not by closure identity: reading
/// `Array.prototype.concat` can hand back a freshly reified closure, but every
/// reification of the same builtin shares one code address. A func ptr is a
/// code address rather than a heap pointer, so nothing here is GC-visible and
/// no root scanner is required.
pub(crate) fn is_array_prototype_method_value(value: f64, method: &str) -> bool {
    let slot = crate::value::JSValue::from_bits(value.to_bits());
    if !slot.is_pointer() {
        return false;
    }
    let slot_ptr = slot.as_pointer::<crate::closure::ClosureHeader>();
    if slot_ptr.is_null() {
        return false;
    }
    let slot_fp = crate::closure::get_valid_func_ptr(slot_ptr);
    if slot_fp.is_null() {
        return false;
    }

    let proto = builtin_prototype_value("Array");
    let proto_bits = proto.to_bits();
    if (proto_bits >> 48) != 0x7FFD {
        return false;
    }
    let proto_ptr = (proto_bits & crate::value::POINTER_MASK) as *const super::super::ObjectHeader;
    if proto_ptr.is_null() {
        return false;
    }
    // The name's atom when it has one, else a string: the name is a call
    // site's text, which may be runtime data, so no atom is minted for it.
    let name = method.as_bytes();
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    let key = match crate::string::atom_lookup(name, hash) {
        // SAFETY: the table answers with a live string.
        Some(atom) if unsafe { crate::string::is_property_atom(atom) } => {
            atom as *mut crate::StringHeader
        }
        _ => crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32),
    };
    let canonical = super::super::js_object_get_field_by_name_f64(proto_ptr, key);
    let canonical_jv = crate::value::JSValue::from_bits(canonical.to_bits());
    if !canonical_jv.is_pointer() {
        return false;
    }
    let canonical_ptr = canonical_jv.as_pointer::<crate::closure::ClosureHeader>();
    if canonical_ptr.is_null() {
        return false;
    }
    let canonical_fp = crate::closure::get_valid_func_ptr(canonical_ptr);
    !canonical_fp.is_null() && canonical_fp == slot_fp
}

pub(crate) extern "C" fn webcrypto_illegal_constructor_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::fs::validate::throw_type_error_with_code(
        "Illegal constructor",
        "ERR_ILLEGAL_CONSTRUCTOR",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_webcrypto_illegal_constructor() -> f64 {
    crate::fs::validate::throw_type_error_with_code(
        "Illegal constructor",
        "ERR_ILLEGAL_CONSTRUCTOR",
    )
}

pub(crate) extern "C" fn global_this_crypto_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    super::super::native_module::webcrypto_namespace()
}

/// `get performance` (node's `defineReplaceableLazyAttribute`): the value the
/// setter stored once it ran (captures 0 and 1), else the realm's one
/// `performance` object, born by this first read. The receiver is ignored.
pub(crate) extern "C" fn global_this_performance_getter_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if crate::closure::js_closure_get_capture_bits(closure, 0) == crate::value::TAG_TRUE {
        return f64::from_bits(crate::closure::js_closure_get_capture_bits(closure, 1));
    }
    crate::perf_hook_slots::performance_namespace()
}

/// Is `pair` (an accessor slot's pair word) the realm's declared
/// `performance` pair whose getter still answers the performance object:
/// `get performance`'s closure, no `set performance` having stored a value
/// in its shared state (capture 0)? Reads two words; runs no code.
///
/// # Safety
/// `pair` is the slot value of an accessor key.
pub(crate) unsafe fn performance_getter_is_declared(pair: u64) -> bool {
    let Some(acc) = crate::object::accessor_pair::pair_of_value(pair) else {
        return false;
    };
    if acc.raw_get != 0 || acc.static_get != 0 || !crate::closure::is_closure_bits(acc.get) {
        return false;
    }
    let closure = (acc.get & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
    let thunk: extern "C" fn(*const crate::closure::ClosureHeader, crate::closure::JsThis) -> f64 =
        global_this_performance_getter_thunk;
    (*closure).code() == thunk as *const u8
        && crate::closure::js_closure_get_capture_bits(closure, 0) != crate::value::TAG_TRUE
}

/// `set performance`: node's setter stores the value in the pair's shared
/// state (the getter's captures), whatever its receiver.
pub(crate) extern "C" fn global_this_performance_setter_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let getter = crate::closure::js_closure_get_capture_bits(closure, 0);
    if crate::value::JSValue::from_bits(getter).is_pointer() {
        let getter = (getter & crate::value::POINTER_MASK) as *mut crate::closure::ClosureHeader;
        crate::closure::js_closure_set_capture_bits(getter, 1, value.to_bits());
        crate::closure::js_closure_set_capture_bits(getter, 0, crate::value::TAG_TRUE);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn require_webcrypto_this(this: crate::closure::JsThis) -> f64 {
    let this_value = f64::from_bits(this.bits());
    let jv = crate::value::JSValue::from_bits(this_value.to_bits());
    if jv.is_pointer() {
        let obj = jv.as_pointer::<ObjectHeader>();
        if !obj.is_null()
            && unsafe { (*obj).class_id } == super::super::native_module::NATIVE_MODULE_CLASS_ID
            && unsafe { super::super::native_module::read_native_module_name(obj) }
                .is_some_and(|name| name == "crypto.webcrypto")
        {
            return this_value;
        }
    }
    crate::fs::validate::throw_type_error_with_code(
        "Value of \"this\" must be of type Crypto",
        "ERR_INVALID_THIS",
    )
}

pub(crate) extern "C" fn webcrypto_get_random_values_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    array: f64,
) -> f64 {
    require_webcrypto_this(this);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    unsafe {
        super::super::native_module_crypto_random::random_fill_sync(array, undefined, undefined)
    }
}

/// #10523: the receiver is already brand-checked, so go straight to
/// perry-stdlib's crypto dispatcher (the same `("crypto.webcrypto", _)` arm
/// `js_native_call_method` ends at) instead of re-resolving `randomUUID` by
/// name through the whole native-call tower on every UUID.
pub(crate) extern "C" fn webcrypto_random_uuid_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    require_webcrypto_this(this);
    let ptr = crate::value::JS_NATIVE_CRYPTO_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    unsafe {
        let dispatch: crate::value::JsNativeCryptoDispatchFn = std::mem::transmute(ptr);
        dispatch(
            b"randomUUID".as_ptr(),
            "randomUUID".len(),
            std::ptr::null(),
            0,
        )
    }
}

pub(crate) extern "C" fn webcrypto_subtle_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    require_webcrypto_this(this);
    super::super::native_module::subtle_crypto_namespace()
}

fn cryptokey_receiver_addr(this: crate::closure::JsThis) -> Option<usize> {
    let this_bits = this.bits();
    let this_jsv = crate::value::JSValue::from_bits(this_bits);
    let raw = if this_jsv.is_pointer() {
        (this_bits & crate::value::POINTER_MASK) as usize
    } else if this_bits >> 48 == 0
        && this_bits > 0x10000
        && crate::buffer::header_is_owned(this_bits as usize)
    {
        // #10694: a raw word must be allocator-owned before the brand read.
        this_bits as usize
    } else {
        return None;
    };
    crate::buffer::crypto_key_meta(raw).map(|_| raw)
}

fn cryptokey_brand_error() -> ! {
    super::super::object_ops::throw_object_type_error(
        b"Value of CryptoKey getter must be an instance of CryptoKey",
    )
}

fn cryptokey_property_getter(this: crate::closure::JsThis, key: &[u8]) -> f64 {
    let addr = cryptokey_receiver_addr(this).unwrap_or_else(|| cryptokey_brand_error());
    unsafe {
        super::super::crypto_key_property_value(addr, key)
            .map(|value| f64::from_bits(value.bits()))
            .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
    }
}

pub(crate) extern "C" fn cryptokey_algorithm_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    cryptokey_property_getter(this, b"algorithm")
}

pub(crate) extern "C" fn cryptokey_extractable_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    cryptokey_property_getter(this, b"extractable")
}

pub(crate) extern "C" fn cryptokey_type_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    cryptokey_property_getter(this, b"type")
}

pub(crate) extern "C" fn cryptokey_usages_getter_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    cryptokey_property_getter(this, b"usages")
}

/// #10427: `globalThis.crypto.<method>` is a property READ, resolved fresh
/// on every access through `vt_get_own_field` (there is no real `ObjectHeader`
/// backing `globalThis.crypto` for the read to land an own slot on — see
/// `crypto.webcrypto`'s NATIVE_MODULE_CLASS_ID namespace). Plain
/// `js_closure_alloc` mints a brand-new `ClosureHeader` on every call, so
/// `crypto.randomUUID === crypto.randomUUID` was `false` and every read
/// allocated. `js_closure_alloc_singleton` (the same func-ptr-keyed cache PR
/// #10630 traced the closure-identity contract back to) returns the SAME
/// closure for the same `func_ptr` every time — the func_ptr IS the method
/// identity here since these thunks take no captures.
pub(crate) fn webcrypto_method_value(property_name: &str) -> Option<f64> {
    let (info, arity) = match property_name {
        "getRandomValues" => (
            crate::fn_info!(webcrypto_get_random_values_thunk, 1; with_declared(1)),
            1,
        ),
        "randomUUID" => (
            crate::fn_info!(webcrypto_random_uuid_thunk, 0; with_declared(0)),
            0,
        ),
        _ => return None,
    };
    Some(webcrypto_singleton_method(info, property_name, arity))
}

/// #10523: decorate a Web Crypto method's singleton closure (`name`,
/// `length`) only when it is first minted. Redoing it on every read allocated
/// a name string and reinstalled the `name` descriptor each time, which was
/// most of what `crypto.randomUUID ? crypto.randomUUID() : …` spent in Perry.
fn webcrypto_singleton_method(
    func_ptr: *const crate::closure::JsFunctionInfo,
    name: &str,
    length: u32,
) -> f64 {
    if let Some(closure) = crate::closure::singleton_closure_if_cached(func_ptr) {
        return crate::value::js_nanbox_pointer(closure as i64);
    }
    let closure = crate::closure::js_closure_alloc_singleton(func_ptr);
    if closure.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    super::super::native_module::set_bound_native_closure_name(closure, name);
    // The name install allocates; re-read the GC-rewritten singleton slot.
    let closure = crate::closure::singleton_closure_if_cached(func_ptr).unwrap_or(closure);
    super::super::native_module::set_builtin_closure_length(closure as usize, length);
    crate::value::js_nanbox_pointer(closure as i64)
}

/// The KEM method's body info (a rest body) and its `.length`.
fn subtle_crypto_method_spec(
    property_name: &str,
) -> Option<(*const crate::closure::JsFunctionInfo, u32)> {
    match property_name {
        "encapsulateBits" => Some((
            crate::fn_info!(subtle_crypto_encapsulate_bits_thunk, 1; with_rest(0)),
            2,
        )),
        "decapsulateBits" => Some((
            crate::fn_info!(subtle_crypto_decapsulate_bits_thunk, 1; with_rest(0)),
            3,
        )),
        "encapsulateKey" => Some((
            crate::fn_info!(subtle_crypto_encapsulate_key_thunk, 1; with_rest(0)),
            5,
        )),
        "decapsulateKey" => Some((
            crate::fn_info!(subtle_crypto_decapsulate_key_thunk, 1; with_rest(0)),
            6,
        )),
        _ => None,
    }
}

/// Same per-read allocation defect as `webcrypto_method_value` above, for
/// `crypto.subtle`'s KEM methods (`encapsulateBits` and friends — the rest of
/// SubtleCrypto's surface is already cached via `bound_native_callable_export_value`,
/// see #10427's PR body for which paths were and weren't affected).
pub(crate) fn subtle_crypto_method_value(property_name: &str) -> Option<f64> {
    let (func_ptr, length) = subtle_crypto_method_spec(property_name)?;
    Some(webcrypto_singleton_method(func_ptr, property_name, length))
}

#[cfg(test)]
mod tests {
    use super::super::super::native_module::{builtin_closure_length, set_builtin_closure_length};

    fn closure_addr(value: f64) -> usize {
        (value.to_bits() & crate::value::POINTER_MASK) as usize
    }

    // #10523: a repeat read hands back the same singleton WITHOUT decorating
    // it again (the tampered length survives; the old per-read install reset
    // it), and a re-minted singleton is decorated afresh.
    #[test]
    fn webcrypto_methods_are_decorated_once_per_singleton() {
        for (name, length, read) in [
            (
                "randomUUID",
                0,
                super::webcrypto_method_value as fn(&str) -> Option<f64>,
            ),
            ("getRandomValues", 1, super::webcrypto_method_value),
            ("encapsulateBits", 2, super::subtle_crypto_method_value),
        ] {
            crate::closure::test_clear_singleton_closure_caches();
            let first = read(name).unwrap();
            assert_eq!(
                builtin_closure_length(closure_addr(first)),
                Some(length),
                "{name}"
            );
            set_builtin_closure_length(closure_addr(first), 99);
            let second = read(name).unwrap();
            assert_eq!(second.to_bits(), first.to_bits(), "{name} identity");
            assert_eq!(
                builtin_closure_length(closure_addr(first)),
                Some(99),
                "{name} redecorated"
            );
            crate::closure::test_clear_singleton_closure_caches();
            let reminted = read(name).unwrap();
            assert_eq!(
                builtin_closure_length(closure_addr(reminted)),
                Some(length),
                "{name}"
            );
        }
    }

    // #10602: the header pre-check is sound only while %Function.prototype%
    // stays an ordinary object; if it ever became a closure the predicate
    // would silently answer `false` for it and `new Function.prototype()`
    // would stop throwing. Pin both halves of that contract.
    #[test]
    fn function_prototype_is_an_ordinary_object_and_closures_are_not_it() {
        let _lock = crate::gc::global_side_table_test_lock();
        let scope = crate::gc::RuntimeHandleScope::new();
        let proto = scope.root_nanbox_f64(super::builtin_prototype_value("Function"));
        let header = unsafe {
            crate::value::addr_class::try_read_gc_header(closure_addr(proto.get_nanbox_f64()))
        }
        .expect("Function.prototype must be a heap object");
        assert_eq!(header.obj_type, crate::gc::GC_TYPE_OBJECT);
        assert!(super::is_function_prototype_object_value(
            proto.get_nanbox_f64()
        ));

        let function_ctor = scope.root_nanbox_f64(crate::object::builtin_value_core("Function"));
        assert!(!super::is_function_prototype_object_value(
            function_ctor.get_nanbox_f64()
        ));
        let object_proto = scope.root_nanbox_f64(super::builtin_prototype_value("Object"));
        assert!(!super::is_function_prototype_object_value(
            object_proto.get_nanbox_f64()
        ));
    }

    // #10497: the predicate and `builtin_prototype_value("Function")` answer
    // from the per-realm memo now. Pin that the memo names exactly the object
    // the by-name walk they replaced finds — `globalThis.Function.prototype`
    // read through the constructor's dynamic `prototype` property — so a wrong
    // row (Array's, Object's, or nothing) cannot pass as "fast".
    #[test]
    fn function_prototype_memo_is_the_by_name_intrinsic() {
        let _lock = crate::gc::global_side_table_test_lock();
        let scope = crate::gc::RuntimeHandleScope::new();
        let ctor = scope.root_nanbox_f64(crate::object::builtin_value_core("Function"));
        let walked = scope.root_nanbox_f64(crate::closure::closure_get_dynamic_prop(
            closure_addr(ctor.get_nanbox_f64()),
            "prototype",
        ));
        assert!(
            crate::value::JSValue::from_bits(walked.get_nanbox_u64()).is_pointer(),
            "the by-name walk must find a real Function.prototype, or the \
             comparison below is vacuous"
        );
        assert_eq!(
            super::builtin_prototype_value("Function").to_bits(),
            walked.get_nanbox_u64()
        );
        assert_eq!(
            crate::array::function_prototype_addr(),
            closure_addr(walked.get_nanbox_f64())
        );
        assert!(super::is_function_prototype_object_value(
            walked.get_nanbox_f64()
        ));
        assert_ne!(
            crate::array::function_prototype_addr(),
            crate::array::object_prototype_addr()
        );
        assert_ne!(
            crate::array::function_prototype_addr(),
            crate::array::array_prototype_addr()
        );
    }
}
