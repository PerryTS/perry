use super::*;
use crate::feature_hooks::Hook;

pub(super) type Dispatch = unsafe fn(
    &crate::gc::RuntimeHandleScope,
    &crate::gc::RuntimeHandle,
    &[crate::gc::RuntimeHandle],
    f64,
    &str,
    *const i8,
    usize,
    *const f64,
    usize,
) -> Option<f64>;

/// perry installs string dispatch unless no dynamic receiver can name a string
/// method (`optimized_libs::features`); without it a `String.prototype`
/// function reached anyway throws a `TypeError`.
static DISPATCH: Hook<Dispatch> = Hook::empty();

pub(crate) fn install() {
    crate::perry_install_once!({
        DISPATCH.set(dispatch_installed);
    });
}

pub(super) unsafe fn dispatch_string(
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

unsafe fn dispatch_installed(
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
    // Issue #514 followup: string method dispatch on any-typed receivers.
    // When `(s: any).at(-1)` / `.slice(1)` / etc. lower through the
    // dispatch tower and `s` actually holds a string, we need to route
    // to the matching `js_string_*` runtime helper. Without this, the
    // primitive-method TypeError catch-all (issue #510 fix below) fires
    // for every legitimate string method call on a `(s: any)` parameter,
    // breaking hono's `mergePath` template-literal logic that mixes
    // `s?.[0]` (handled by `js_dyn_index_get`, issue #514) with
    // `s?.at(-1)` and `s?.slice(1)`. Static call sites for typed string
    // receivers continue to use the inline `js_string_*` paths in
    // `lower_string_method.rs`; this dispatch only catches fallthroughs
    // where codegen couldn't statically prove the type.
    let string_receiver = if jsval.is_string() || jsval.is_short_string() {
        Some(object_handle.get_nanbox_f64())
    } else if crate::builtins::boxed_primitive_to_string_tag(object_handle.get_nanbox_f64())
        == Some("String")
    {
        // A String wrapper is an ordinary object: its own keys and its own
        // `[[Prototype]]` decide the method (`Call(Get(w, name), w, args)`),
        // so only the builtin itself continues to the native arms below.
        let args = refreshed_args();
        if let Some(value) = crate::object::builtin_proto::redirect_call(
            object_handle.get_nanbox_f64(),
            method_name.as_bytes(),
            args.as_ptr(),
            args.len(),
        ) {
            return Some(value);
        }
        crate::builtins::boxed_primitive_payload(object_handle.get_nanbox_f64())
            .map(|(_, payload)| payload)
    } else {
        None
    };
    if let Some(string_receiver) = string_receiver {
        let s_ptr = crate::value::js_get_string_pointer_unified(string_receiver)
            as *const crate::StringHeader;
        if !s_ptr.is_null() {
            // NOTE: user-defined `String.prototype` methods on primitive string
            // receivers are routed through the `primitive_kind` fallback below
            // (after native string-method dispatch). Intercepting here, *before*
            // native dispatch, re-enters `js_native_call_method` via the #4100
            // brand-check re-dispatch thunk installed on `String.prototype`
            // (e.g. `replace`), causing unbounded recursion.
            let s_handle = root_scope.root_string_ptr(s_ptr);
            let receiver_string = || s_handle.get_raw_const_ptr::<crate::StringHeader>();
            let arg_at = |i: usize| -> Option<f64> {
                if i < args_len {
                    arg_handles.get(i).map(|handle| handle.get_nanbox_f64())
                } else {
                    None
                }
            };
            // Index/position args follow `ToIntegerOrInfinity` (ToNumber, then
            // truncate, clamping ±Infinity to i32 bounds) so a boolean
            // (`slice(false, true)` → 0,1), numeric string (`"2"`), or `{ valueOf
            // }` object coerces like Node instead of being read as NaN→0. Plain
            // numbers/int32 take the fast path inside the helper. A missing arg
            // is 0 (the per-method default end/length is applied by the arm).
            let arg_i32 = |i: usize| -> i32 {
                match arg_at(i) {
                    Some(v) => crate::string::js_string_index_to_i32(v),
                    None => 0,
                }
            };
            match method_name {
                "toCryptoKey" if crate::buffer::asymmetric_key_meta(s_ptr as usize).is_some() => {
                    let ptr = crate::value::JS_NATIVE_WEBCRYPTO_DISPATCH
                        .load(std::sync::atomic::Ordering::SeqCst);
                    if ptr.is_null() {
                        return Some(f64::from_bits(JSValue::undefined().bits()));
                    }
                    let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
                        std::mem::transmute(ptr);
                    let key_value = f64::from_bits(JSValue::string_ptr(s_ptr as *mut _).bits());
                    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
                    let dispatch_args = [
                        key_value,
                        arg_at(0).unwrap_or(undefined),
                        arg_at(1).unwrap_or(undefined),
                        arg_at(2).unwrap_or(undefined),
                    ];
                    return Some(dispatch(
                        b"keyObjectToCryptoKey".as_ptr(),
                        "keyObjectToCryptoKey".len(),
                        dispatch_args.as_ptr(),
                        dispatch_args.len(),
                    ));
                }
                "export"
                    if crate::buffer::asymmetric_key_meta(s_ptr as usize).is_some()
                        && arg_at(0).is_some_and(|options| {
                            super::super::buffer_dispatch::buffer_secret_export_format(options)
                                .as_deref()
                                == Some("jwk")
                        }) =>
                {
                    // `format: "jwk"` builds a plain JWK object; the PEM-backed
                    // surrogate cannot express it, so the stdlib encoder owns it.
                    let ptr = crate::value::JS_NATIVE_WEBCRYPTO_DISPATCH
                        .load(std::sync::atomic::Ordering::SeqCst);
                    if ptr.is_null() {
                        return Some(f64::from_bits(JSValue::undefined().bits()));
                    }
                    let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
                        std::mem::transmute(ptr);
                    // Reading `options.format` can run a getter, so take the
                    // rooted receiver rather than the pre-call `s_ptr`.
                    let key_value =
                        f64::from_bits(JSValue::string_ptr(receiver_string() as *mut _).bits());
                    let dispatch_args = [key_value];
                    return Some(dispatch(
                        b"keyObjectExportJwk".as_ptr(),
                        "keyObjectExportJwk".len(),
                        dispatch_args.as_ptr(),
                        dispatch_args.len(),
                    ));
                }
                "export"
                    if crate::buffer::asymmetric_key_meta(s_ptr as usize)
                        .is_some_and(|(_, asym_type)| matches!(asym_type, 3 | 4)) =>
                {
                    // An Ed25519 / X25519 KeyObject holds a surrogate string,
                    // not PEM; the stdlib encoder writes node's PKCS#8 / SPKI.
                    let ptr = crate::value::JS_NATIVE_WEBCRYPTO_DISPATCH
                        .load(std::sync::atomic::Ordering::SeqCst);
                    if ptr.is_null() {
                        return Some(f64::from_bits(JSValue::undefined().bits()));
                    }
                    let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
                        std::mem::transmute(ptr);
                    let key_value =
                        f64::from_bits(JSValue::string_ptr(receiver_string() as *mut _).bits());
                    let dispatch_args = [key_value];
                    return Some(dispatch(
                        b"keyObjectExportPem".as_ptr(),
                        "keyObjectExportPem".len(),
                        dispatch_args.as_ptr(),
                        dispatch_args.len(),
                    ));
                }
                "export" if crate::buffer::asymmetric_key_meta(s_ptr as usize).is_some() => {
                    // Minimal asymmetric KeyObject-surrogate export surface.
                    // The native crypto layer stores the other asymmetric
                    // keys as PEM heap strings. For the high-value Node parity
                    // shape (`format: "pem"`), the stored string is already
                    // the exported representation.
                    // Export ordinary bytes, not the marked key receiver. Own
                    // the rooted string's payload across the fresh allocation
                    // so GC cannot invalidate a borrowed heap slice.
                    let bytes =
                        crate::string::OwnedStringBytes::copy_from_header(receiver_string());
                    let bytes = bytes.as_bytes();
                    let exported =
                        crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
                    return Some(f64::from_bits(JSValue::string_ptr(exported).bits()));
                }
                "equals" if crate::buffer::asymmetric_key_meta(s_ptr as usize).is_some() => {
                    let other = if args_len == 0 || args_ptr.is_null() {
                        f64::from_bits(crate::value::TAG_UNDEFINED)
                    } else {
                        unsafe { *args_ptr }
                    };
                    let other_addr = crate::value::addr_class::object_ref_addr(other);
                    if other_addr != 0 && crate::buffer::is_secret_key(other_addr) {
                        return Some(f64::from_bits(JSValue::bool(false).bits()));
                    }
                    let other_ptr = crate::value::js_get_string_pointer_unified(other)
                        as *const crate::StringHeader;
                    if other_ptr.is_null()
                        || crate::buffer::asymmetric_key_meta(other_ptr as usize).is_none()
                    {
                        crate::validators::throw_invalid_arg_type(
                            "otherKeyObject",
                            "an instance of KeyObject",
                            other,
                        );
                    }
                    let eq = crate::string::js_string_equals(s_ptr, other_ptr) != 0;
                    return Some(f64::from_bits(JSValue::bool(eq).bits()));
                }
                "at" => {
                    // ToIntegerOrInfinity(pos) can run user `valueOf` and move the
                    // receiver: coerce first, then read the rooted receiver.
                    let pos = arg_i32(0);
                    return Some(crate::string::js_string_at(receiver_string(), pos));
                }
                // `str[Symbol.iterator]()` returns a real String iterator object
                // (codepoint-aware, surrogate pairs collapse to one element) so
                // `Object.getPrototypeOf(''[Symbol.iterator]())` resolves to
                // `%StringIteratorPrototype%` and generic `.next()` drivers work.
                "Symbol.iterator" | "@@iterator" => {
                    return Some(crate::string::string_values_iter(receiver_string()));
                }
                "charAt" => {
                    let pos = arg_i32(0);
                    let result = crate::string::js_string_char_at(receiver_string(), pos);
                    if result.is_null() {
                        return Some(f64::from_bits(JSValue::undefined().bits()));
                    }
                    return Some(f64::from_bits(JSValue::string_ptr(result).bits()));
                }
                "charCodeAt" => {
                    let pos = arg_i32(0);
                    return Some(crate::string::js_string_char_code_at(
                        receiver_string(),
                        pos,
                    ));
                }
                // #9761: `codePointAt` had a `String.prototype` thunk but no
                // arm here, so it was the ONE method name the compiled
                // claude-code TUI drove into the primitive-method FALLBACK:
                // 99,008 calls per 400-character reply, each of which looked
                // `globalThis.String` up, cloned the prototype closure to
                // rebind `this`, and — because the callee is sloppy — ran
                // `ToObject` on the receiver, minting a `String` wrapper with
                // its own index property. Grapheme-aware text measurement
                // calls it once per character, so a missing arm here is a
                // per-character wrapper. It is the sibling of `charCodeAt`
                // one line up and reads the same receiver the same way.
                "codePointAt" => {
                    let pos = arg_i32(0);
                    return Some(crate::string::js_string_code_point_at(
                        receiver_string(),
                        pos,
                    ));
                }
                "slice" => {
                    // Coerce args first (`arg_i32` may run user `valueOf` and move
                    // the receiver under GC), then re-fetch the rooted receiver.
                    // An `undefined` end means `len` (spec), not `ToInteger(0)`.
                    let start = if args_len >= 1 { arg_i32(0) } else { 0 };
                    let end_arg = match arg_at(1) {
                        Some(v) if !JSValue::from_bits(v.to_bits()).is_undefined() => {
                            Some(arg_i32(1))
                        }
                        _ => None,
                    };
                    let s = receiver_string();
                    let len_i32 = unsafe { (*s).byte_len } as i32;
                    let end = end_arg.unwrap_or(len_i32);
                    let result = crate::string::js_string_slice(s, start, end);
                    if result.is_null() {
                        return Some(f64::from_bits(JSValue::undefined().bits()));
                    }
                    return Some(f64::from_bits(JSValue::string_ptr(result).bits()));
                }
                "toString" | "valueOf" => return Some(string_receiver),
                // Issue #519 follow-up: hono's matcher.js does
                // `path2.match(matcher[0])` where `path2` is a string and
                // `matcher[0]` is a regex. The HIR optimistic
                // `Expr::StringMatch` lowering only fires when the regex
                // arg is a literal or a static `RegExp`-typed Ident — for
                // a `Member` or `Element` access (matcher[0]) it falls
                // through to the dynamic dispatch, which then ended up at
                // the issue #510 catch-all (`(string).match is not a
                // function`) because no runtime arm handled `match`.
                "match" | "matchAll" => {
                    // Missing arg ⇒ `undefined` (→ empty `/(?:)/` regex).
                    let _pattern_val =
                        arg_at(0).unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
                    #[cfg(feature = "regex-engine")]
                    {
                        let pattern_val = _pattern_val;
                        if method_name == "matchAll" {
                            return Some(crate::regex::hooked::js_string_match_all_js(
                                object_handle.get_nanbox_f64(),
                                pattern_val,
                            ));
                        }
                        return Some(crate::regex::hooked::js_string_match_js(
                            object_handle.get_nanbox_f64(),
                            pattern_val,
                        ));
                    }
                    // Engine gated off: a route the compiler did not see (#16108).
                    #[cfg(not(feature = "regex-engine"))]
                    crate::regex::engine_absent(method_name);
                }
                "search" => {
                    let _regex_val =
                        arg_at(0).unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
                    #[cfg(feature = "regex-engine")]
                    {
                        return Some(crate::regex::hooked::js_string_search_js(
                            object_handle.get_nanbox_f64(),
                            _regex_val,
                        ));
                    }
                    // Engine gated off: see the `match` arm.
                    #[cfg(not(feature = "regex-engine"))]
                    crate::regex::engine_absent("search");
                }
                // Refs #421 — common string methods on any-typed receivers.
                // Hono's compiled JS (and most npm packages with stripped TS
                // types) does `request.url.indexOf("/")` where `url` is in
                // any-typed position because the type annotation on
                // `(request) =>` was erased at bundle time. Without these
                // arms, the v0.5.593 catch-all throws `(string).indexOf is
                // not a function`. Each arm extracts the search-string
                // argument and calls the existing `js_string_*` runtime
                // helper. Static call sites for typed string receivers keep
                // their inline paths in `lower_string_method.rs` and don't
                // come through this dispatcher.
                "concat" => {
                    let acc_handle = root_scope.root_string_ptr(receiver_string());
                    for i in 0..args_len {
                        let value = arg_at(i)
                            .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
                        let result = crate::string::js_string_concat_value(
                            acc_handle.get_raw_const_ptr::<crate::StringHeader>(),
                            value,
                        );
                        acc_handle.set_raw_const_ptr(result as *const crate::StringHeader);
                    }
                    let result = acc_handle.get_raw_const_ptr::<crate::StringHeader>()
                        as *mut crate::StringHeader;
                    return Some(f64::from_bits(JSValue::string_ptr(result).bits()));
                }
                "indexOf" => {
                    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
                    return Some(
                        super::super::string_proto_thunks::string_proto_index_of_thunk(
                            std::ptr::null(),
                            crate::closure::JsThis::from_f64(f64::from_bits(
                                JSValue::string_ptr(receiver_string().cast_mut()).bits(),
                            )),
                            arg_at(0).unwrap_or(undefined),
                            arg_at(1).unwrap_or(undefined),
                        ),
                    );
                }
                "includes" | "lastIndexOf" | "startsWith" | "endsWith" => {
                    let search_arg_to_string = |method_id: i32| -> *const crate::StringHeader {
                        let value = arg_at(0)
                            .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
                        crate::string::js_string_search_value_to_string(value, method_id)
                            as *const crate::StringHeader
                    };
                    let needle_raw = match method_name {
                        "includes" => search_arg_to_string(0),
                        "startsWith" => search_arg_to_string(1),
                        "endsWith" => search_arg_to_string(2),
                        // indexOf / lastIndexOf apply `ToString(searchString)` with
                        // no RegExp TypeError: `s.indexOf(undefined)` searches for
                        // "undefined", `s.indexOf({toString(){…}})` uses the result.
                        _ => {
                            let value = arg_at(0)
                                .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
                            crate::value::js_jsvalue_to_string(value) as *const crate::StringHeader
                        }
                    };
                    // ToString above may run user code (object `toString`/`valueOf`)
                    // and move either string under GC — root the needle and re-read
                    // the receiver before the byte-level helpers below.
                    let needle_h = if needle_raw.is_null() {
                        None
                    } else {
                        Some(root_scope.root_string_ptr(needle_raw))
                    };
                    if needle_h.is_none() {
                        // Match Node: `s.indexOf(undefined)` → -1, includes → false.
                        return Some(match method_name {
                            "lastIndexOf" => -1.0_f64,
                            "includes" | "startsWith" | "endsWith" => {
                                f64::from_bits(JSValue::bool(false).bits())
                            }
                            _ => f64::from_bits(JSValue::undefined().bits()),
                        });
                    }
                    // ToNumber(position) — the second observable coercion, AFTER
                    // ToString(searchString) (§22.1.3.9/§22.1.3.11 step order): a
                    // `{ valueOf }` position runs user code and its throw
                    // propagates (test262 lastIndexOf S15.5.4.8_A4_T2). `arg_i32` routes through the same
                    // `ToNumber`;
                    // `lastIndexOf` keeps the raw f64 because its NaN → end /
                    // clamping semantics live in the `_from` helper.
                    let pos_num = match method_name {
                        "lastIndexOf" if args_len >= 2 => Some(crate::builtins::js_number_coerce(
                            arg_at(1)
                                .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits())),
                        )),
                        "includes" | "startsWith" if args_len >= 2 => Some(arg_i32(1) as f64),
                        "endsWith" if args_len >= 2 => Some(arg_i32(1) as f64),
                        _ => None,
                    };
                    // Both coercions above can run user code and move either
                    // string under GC — extract the raw pointers only now, from
                    // their roots.
                    let needle = needle_h
                        .as_ref()
                        .map(|h| h.get_raw_const_ptr::<crate::StringHeader>())
                        .unwrap_or(std::ptr::null());
                    let s_ptr = receiver_string();
                    // Integer-returning methods MUST return raw `i as f64` (not
                    // NaN-boxed INTERNAL_WORD_TAG) — otherwise downstream comparisons
                    // like `idx < url.length` fail because NaN-boxed values
                    // are NaN and any comparison with NaN returns false. The
                    // typed string-method path in `lower_string_method.rs`
                    // uses `sitofp` (signed-int-to-float) for the same reason.
                    // Boolean-returning methods stay as TAG_TRUE/FALSE since
                    // codegen's `js_is_truthy` and explicit `=== true/false`
                    // checks both unbox these tags correctly (and Node's
                    // `Array.prototype.includes` etc. on plain values
                    // already use this representation).
                    return Some(match method_name {
                        "includes" => {
                            let from = pos_num.unwrap_or(0.0) as i32;
                            let i = crate::string::js_string_index_of_from(s_ptr, needle, from);
                            f64::from_bits(JSValue::bool(i >= 0).bits())
                        }
                        "lastIndexOf" => match pos_num {
                            Some(pos) => {
                                crate::string::js_string_last_index_of_from(s_ptr, needle, pos, 1)
                                    as f64
                            }
                            None => crate::string::js_string_last_index_of(s_ptr, needle) as f64,
                        },
                        "startsWith" => {
                            let at = pos_num.unwrap_or(0.0) as i32;
                            let b = crate::string::js_string_starts_with_at(s_ptr, needle, at);
                            f64::from_bits(JSValue::bool(b != 0).bits())
                        }
                        "endsWith" => {
                            let at = match pos_num {
                                Some(p) => p as i32,
                                None => (unsafe { (*s_ptr).byte_len }) as i32,
                            };
                            let b = crate::string::js_string_ends_with_at(s_ptr, needle, at);
                            f64::from_bits(JSValue::bool(b != 0).bits())
                        }
                        _ => f64::from_bits(JSValue::undefined().bits()),
                    });
                }
                "toUpperCase" => {
                    let r = crate::string::js_string_to_upper_case(s_ptr);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "toLowerCase" => {
                    let r = crate::string::js_string_to_lower_case(s_ptr);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "trim" => {
                    let r = crate::string::js_string_trim(s_ptr);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "trimStart" | "trimLeft" => {
                    let r = crate::string::js_string_trim_start(s_ptr);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "trimEnd" | "trimRight" => {
                    let r = crate::string::js_string_trim_end(s_ptr);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "substring" => {
                    // An `undefined` end means `len` (spec), not `ToInteger(0)`.
                    let start = if args_len >= 1 { arg_i32(0) } else { 0 };
                    let end_arg = match arg_at(1) {
                        Some(v) if !JSValue::from_bits(v.to_bits()).is_undefined() => {
                            Some(arg_i32(1))
                        }
                        _ => None,
                    };
                    let s = receiver_string();
                    let len_i32 = unsafe { (*s).byte_len } as i32;
                    let end = end_arg.unwrap_or(len_i32);
                    let r = crate::string::js_string_substring(s, start, end);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "substr" => {
                    // Legacy substr(start, length): negative start counts from
                    // the end, the 2nd arg is a length, and an `undefined`
                    // length means "rest of string". `js_string_substr` runs
                    // ToIntegerOrInfinity on the raw values itself (start before
                    // length), so pass them through un-coerced (#2897).
                    let undefined = f64::from_bits(JSValue::undefined().bits());
                    let start_val = arg_at(0).unwrap_or(undefined);
                    let length_val = arg_at(1).unwrap_or(undefined);
                    let s = receiver_string();
                    let r = crate::string::js_string_substr(s, start_val, length_val);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "toLocaleLowerCase" => {
                    let locales =
                        arg_at(0).unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
                    let r =
                        crate::string::js_string_to_locale_lower_case(receiver_string(), locales);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "toLocaleUpperCase" => {
                    let locales =
                        arg_at(0).unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
                    let r =
                        crate::string::js_string_to_locale_upper_case(receiver_string(), locales);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "repeat" => {
                    let n = arg_at(0).unwrap_or(0.0);
                    let r = crate::string::js_string_repeat(s_ptr, n);
                    if r.is_null() {
                        return Some(f64::from_bits(JSValue::undefined().bits()));
                    }
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "split" => {
                    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
                    return Some(crate::string::js_string_split_js(
                        object_handle.get_nanbox_f64(),
                        arg_at(0).unwrap_or(undefined),
                        arg_at(1).unwrap_or(undefined),
                    ));
                }
                "replace" | "replaceAll" => {
                    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
                    let receiver = object_handle.get_nanbox_f64();
                    let search = arg_at(0).unwrap_or(undefined);
                    let replacement = arg_at(1).unwrap_or(undefined);
                    return Some(if method_name == "replaceAll" {
                        crate::regex::hooked::js_string_replace_all_js(
                            receiver,
                            search,
                            replacement,
                        )
                    } else {
                        crate::regex::hooked::js_string_replace_js(receiver, search, replacement)
                    });
                }
                // Methods with only a codegen fast path (no native arm) — needed
                // so generic-`this` reflective calls (`String.prototype.padStart.
                // call(boxed, …)`, routed through `string_proto_thunks` after
                // coercing `this` to a string) and `(s: any).padStart(…)` dynamic
                // dispatch resolve to the runtime helper instead of the TypeError
                // catch-all.
                "padStart" | "padEnd" => {
                    let undefined = f64::from_bits(JSValue::undefined().bits());
                    // §22.1.3.17 StringPaddingBuiltinsImpl operation order:
                    // `ToLength(maxLength)` runs FIRST and observably — a
                    // `{ valueOf }` maxLength executes user code (whose throw
                    // propagates), a Symbol throws TypeError. Passing the raw
                    // NaN-boxed arg straight to the helper read any object as
                    // NaN → target 0 → receiver returned unpadded with its
                    // `valueOf` never invoked, and coerced the fill string
                    // BEFORE the length (test262 padStart/padEnd
                    // observable-operations.js).
                    let target_len =
                        crate::builtins::js_number_coerce(arg_at(0).unwrap_or(undefined));
                    // Spec step order again: when no padding is needed
                    // (intMaxLength ≤ receiver length) the method returns
                    // before `ToString(fillString)`, so a fill-side throw must
                    // not fire. Mirror the helper's `to_length` clamping
                    // (NaN/negative → 0, fractions truncate toward zero).
                    let cur_len = unsafe { (*receiver_string()).utf16_len } as f64;
                    let pad_handle = if target_len.is_nan() || target_len.trunc() <= cur_len {
                        None
                    } else {
                        // ToString(fillString): `undefined`/absent → null ptr so
                        // the helper defaults to " "; a Symbol fill throws; a
                        // `{ toString }` object runs user code (root the result
                        // — the receiver re-reads through its handle below).
                        let raw = crate::string::js_string_pad_fill(arg_at(1).unwrap_or(undefined));
                        if raw.is_null() {
                            None
                        } else {
                            Some(root_scope.root_string_ptr(raw))
                        }
                    };
                    let pad = pad_handle
                        .as_ref()
                        .map(|h| h.get_raw_const_ptr::<crate::StringHeader>())
                        .unwrap_or(std::ptr::null());
                    let s = receiver_string();
                    let r = if method_name == "padStart" {
                        crate::string::js_string_pad_start(s, target_len, pad)
                    } else {
                        crate::string::js_string_pad_end(s, target_len, pad)
                    };
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "normalize" => {
                    let form =
                        arg_at(0).unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
                    let r = crate::string::js_string_normalize(receiver_string(), form);
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                "localeCompare" => {
                    // ToString(that) is required even for undefined ("undefined").
                    // Root it — `js_string_resolve_collator_args` below runs user code.
                    let other_raw = crate::builtins::js_string_coerce(
                        arg_at(0).unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits())),
                    );
                    let other_h = root_scope.root_string_ptr(other_raw);
                    // `locales` (2nd) + `options` (3rd) resolved exactly as
                    // `Construct(%Collator%, «locales, options»)` would, each option
                    // read once, BEFORE either string address is taken: the reads
                    // run user code (#12539). The comparison gets the resolved
                    // `numeric` flag and reads no JS value.
                    let numeric = if arg_at(1).is_some() || arg_at(2).is_some() {
                        let undef = f64::from_bits(JSValue::undefined().bits());
                        let loc = arg_at(1).unwrap_or(undef);
                        let opts = arg_at(2).unwrap_or(undef);
                        Some(crate::string::js_string_resolve_collator_args(loc, opts))
                    } else {
                        None
                    };
                    let s = receiver_string();
                    let other = other_h.get_raw_const_ptr::<crate::StringHeader>();
                    // Returns a plain f64 (-1/0/1) — NOT NaN-tagged.
                    return Some(match numeric {
                        Some(numeric) => {
                            crate::string::js_string_locale_compare_resolved(s, other, numeric)
                        }
                        None => crate::string::js_string_locale_compare(s, other),
                    });
                }
                "isWellFormed" => {
                    return Some(crate::string::js_string_is_well_formed(receiver_string()));
                }
                "toWellFormed" => {
                    let r = crate::string::js_string_to_well_formed(receiver_string());
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                // Annex B §B.2.2 HTML wrapper methods. No-arg tag wrappers;
                // the receiver body is never escaped.
                "big" | "blink" | "bold" | "fixed" | "italics" | "small" | "strike" | "sub"
                | "sup" => {
                    let s = receiver_string();
                    let r = match method_name {
                        "big" => crate::string::js_string_big(s),
                        "blink" => crate::string::js_string_blink(s),
                        "bold" => crate::string::js_string_bold(s),
                        "fixed" => crate::string::js_string_fixed(s),
                        "italics" => crate::string::js_string_italics(s),
                        "small" => crate::string::js_string_small(s),
                        "strike" => crate::string::js_string_strike(s),
                        "sub" => crate::string::js_string_sub(s),
                        "sup" => crate::string::js_string_sup(s),
                        _ => unreachable!(),
                    };
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                // Annex B §B.2.2 HTML wrappers that take an attribute value;
                // a missing arg coerces `undefined` -> "undefined", and `"`
                // in the value is escaped to `&quot;`.
                "anchor" | "link" | "fontcolor" | "fontsize" => {
                    let value = crate::builtins::js_string_coerce(
                        arg_at(0).unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits())),
                    );
                    let value_h = root_scope.root_string_ptr(value);
                    let s = receiver_string();
                    let v = value_h.get_raw_const_ptr::<crate::StringHeader>();
                    let r = match method_name {
                        "anchor" => crate::string::js_string_anchor(s, v),
                        "link" => crate::string::js_string_link(s, v),
                        "fontcolor" => crate::string::js_string_fontcolor(s, v),
                        "fontsize" => crate::string::js_string_fontsize(s, v),
                        _ => unreachable!(),
                    };
                    return Some(f64::from_bits(JSValue::string_ptr(r).bits()));
                }
                _ => {} // not a handled string method — fall through to TypeError catch-all
            }
        }
    }

    None
}
