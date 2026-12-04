//! `String.prototype` generic-`this` method thunks.
//!
//! These methods are observable as function *values*
//! (`String.prototype.charAt.call(receiver, i)`, `__obj.charAt = String.
//! prototype.charAt; __obj.charAt(i)`) and per ECMA-262 §22.1.3 each begins
//! with `RequireObjectCoercible(this)` followed by `ToString(this)` — so a
//! boxed `new Boolean(false)` receiver coerces to `"false"`, a `{ toString }`
//! object coerces via its method, and a `null`/`undefined` receiver throws a
//! `TypeError`.
//!
//! Without a real thunk these were installed as the shared
//! `global_this_builtin_noop_thunk`; a reflective `.call(receiver)` then
//! re-dispatched *by name on the receiver's own type* (a boolean has no
//! `charAt`), throwing `(boolean).charAt is not a function`. The direct, typed
//! `"abc".charAt(1)` fast path (codegen `lower_string_method.rs`) and the
//! any-typed-string dispatch arm in `native_call_method.rs` are unaffected —
//! they never read `String.prototype`.

use super::*;

/// Methods routed through real thunks. Kept in lock-step with the HIR
/// `.call`/`.apply` fold exclusion (`is_string_prototype_generic_method`) so the
/// reflective path actually reaches these thunks instead of being rewritten to
/// `receiver.<method>()`.
pub(super) fn install_string_proto_methods(
    builtin_name: &str,
    proto_obj: *mut ObjectHeader,
) -> bool {
    if builtin_name != "String" {
        return false;
    }
    use super::global_this::install_proto_method as ipm;
    ipm(
        proto_obj,
        "at",
        crate::fn_info!(#[realm(String.prototype.at)] export crate::object::string_proto_thunks::string_proto_at_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
    ipm(
        proto_obj,
        "charAt",
        crate::fn_info!(#[realm(String.prototype.charAt)] export crate::object::string_proto_thunks::string_proto_char_at_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
    ipm(
        proto_obj,
        "charCodeAt",
        crate::fn_info!(#[realm(String.prototype.charCodeAt)] export crate::object::string_proto_thunks::string_proto_char_code_at_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
    ipm(
        proto_obj,
        "codePointAt",
        crate::fn_info!(#[realm(String.prototype.codePointAt)] export crate::object::string_proto_thunks::string_proto_code_point_at_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
    install_string_iterator_symbol(proto_obj);
    install_generic_string_proto_methods(proto_obj);
    true
}

/// Every other `String.prototype` method that is RequireObjectCoercible +
/// ToString on `this` (i.e. all of them except the brand-checked `toString`/
/// `valueOf`). Each is installed as the single `string_proto_generic_thunk`,
/// which reads its own method name off the closure and re-dispatches to the
/// typed string-method tower after coercing `this`. The `(name, spec_length)`
/// pairs mirror the per-method `.length` (read back by `.length` /
/// `getOwnPropertyDescriptor`). Kept in lock-step with the HIR
/// `.call`/`.apply` fold exclusion (`is_string_prototype_generic_method`) so
/// the reflective path reaches the thunk instead of being folded to
/// `receiver.<m>()` (which would dispatch on the receiver's own type).
#[rustfmt::skip] const GENERIC_STRING_PROTO_METHODS: &[(&str, u32)] = &[
    // Annex B §B.2.2 HTML wrappers. Attribute-taking ones (anchor/link/
    // fontcolor/fontsize) have spec `.length` 1; the no-arg tag wrappers 0.
    ("anchor", realm_string_prototype_anchor_metadata!(length)),
    ("big", 0),
    ("blink", 0),
    ("bold", 0),
    ("fixed", 0),
    ("fontcolor", realm_string_prototype_fontcolor_metadata!(length)),
    ("fontsize", realm_string_prototype_fontsize_metadata!(length)),
    ("italics", 0),
    ("link", realm_string_prototype_link_metadata!(length)),
    ("small", 0),
    ("strike", 0),
    ("sub", 0),
    ("sup", 0),
    ("concat", realm_string_prototype_concat_metadata!(length)),
    ("endsWith", realm_string_prototype_endswith_metadata!(length)),
    ("includes", realm_string_prototype_includes_metadata!(length)),
    ("indexOf", realm_string_prototype_indexof_metadata!(length)),
    ("isWellFormed", 0),
    ("lastIndexOf", realm_string_prototype_lastindexof_metadata!(length)),
    ("localeCompare", realm_string_prototype_localecompare_metadata!(length)),
    ("match", 1),
    ("matchAll", 1),
    ("normalize", 0),
    ("padEnd", realm_string_prototype_padend_metadata!(length)),
    ("padStart", realm_string_prototype_padstart_metadata!(length)),
    ("repeat", realm_string_prototype_repeat_metadata!(length)),
    ("replace", 2),
    ("replaceAll", 2),
    ("search", 1),
    ("slice", realm_string_prototype_slice_metadata!(length)),
    ("split", 2),
    ("startsWith", realm_string_prototype_startswith_metadata!(length)),
    ("substr", realm_string_prototype_substr_metadata!(length)),
    ("substring", realm_string_prototype_substring_metadata!(length)),
    ("toLocaleLowerCase", 0),
    ("toLocaleUpperCase", 0),
    ("toLowerCase", 0),
    ("toUpperCase", 0),
    ("toWellFormed", 0),
    ("trim", 0),
    ("trimEnd", 0),
    ("trimStart", 0),
];

fn install_generic_string_proto_methods(proto_obj: *mut ObjectHeader) {
    for (name, spec_length) in GENERIC_STRING_PROTO_METHODS.iter().copied() {
        #[cfg(feature = "regex-engine")]
        if matches!(
            name,
            "match" | "search" | "matchAll" | "replace" | "replaceAll" | "split"
        ) {
            let fp = match name {
                "match" => {
                    crate::fn_info!(#[realm(String.prototype.match, births = [RegExp])] export crate::object::string_proto_thunks::string_proto_match_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
                }
                "matchAll" => {
                    crate::fn_info!(#[realm(String.prototype.matchAll, births = [RegExp])] export crate::object::string_proto_thunks::string_proto_match_all_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
                }
                "replace" => {
                    crate::fn_info!(#[realm(String.prototype.replace)] export crate::object::string_proto_thunks::string_proto_replace_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN))
                }
                "replaceAll" => {
                    crate::fn_info!(#[realm(String.prototype.replaceAll)] export crate::object::string_proto_thunks::string_proto_replace_all_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN))
                }
                "split" => {
                    crate::fn_info!(#[realm(String.prototype.split)] export crate::object::string_proto_thunks::string_proto_split_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN))
                }
                _ => {
                    crate::fn_info!(#[realm(String.prototype.search)] export crate::object::string_proto_thunks::string_proto_search_thunk, 1; with_declared(1), with_flags(crate::closure::FN_BUILTIN))
                }
            };
            super::global_this::install_proto_method(proto_obj, name, fp, spec_length);
            continue;
        }

        if name == "indexOf" {
            super::global_this::install_proto_method(
                proto_obj,
                name,
                crate::fn_info!(#[realm(String.prototype.indexOf, spec = {length = 1}, emit = metadata(realm_string_prototype_indexof_metadata))] export crate::object::string_proto_thunks::string_proto_index_of_thunk, 2; with_declared(2), with_flags(crate::closure::FN_BUILTIN)),
                spec_length,
            );
            continue;
        }

        // The thunk takes the call's arguments in place (`FN_REST_NATIVE_ARGS`).
        super::global_this::install_proto_method_rest_with_length(
            proto_obj,
            name,
            crate::fn_info!(#[realm(realm_decl! { String.prototype.big; String.prototype.blink; String.prototype.bold; String.prototype.fixed; String.prototype.isWellFormed; String.prototype.italics; String.prototype.normalize; String.prototype.small; String.prototype.strike; String.prototype.sub; String.prototype.sup; String.prototype.toLocaleLowerCase; String.prototype.toLocaleUpperCase; String.prototype.toLowerCase; String.prototype.toUpperCase; String.prototype.toWellFormed; String.prototype.trim; String.prototype.trimEnd; String.prototype.anchor, spec = {length = 1}, emit = metadata(realm_string_prototype_anchor_metadata); String.prototype.concat, spec = {length = 1}, emit = metadata(realm_string_prototype_concat_metadata); String.prototype.endsWith, spec = {length = 1}, emit = metadata(realm_string_prototype_endswith_metadata); String.prototype.fontcolor, spec = {length = 1}, emit = metadata(realm_string_prototype_fontcolor_metadata); String.prototype.fontsize, spec = {length = 1}, emit = metadata(realm_string_prototype_fontsize_metadata); String.prototype.includes, spec = {length = 1}, emit = metadata(realm_string_prototype_includes_metadata); String.prototype.lastIndexOf, spec = {length = 1}, emit = metadata(realm_string_prototype_lastindexof_metadata); String.prototype.link, spec = {length = 1}, emit = metadata(realm_string_prototype_link_metadata); String.prototype.localeCompare, spec = {length = 1}, emit = metadata(realm_string_prototype_localecompare_metadata); String.prototype.padEnd, spec = {length = 1}, emit = metadata(realm_string_prototype_padend_metadata); String.prototype.padStart, spec = {length = 1}, emit = metadata(realm_string_prototype_padstart_metadata); String.prototype.repeat, spec = {length = 1}, emit = metadata(realm_string_prototype_repeat_metadata); String.prototype.slice, spec = {length = 2}, emit = metadata(realm_string_prototype_slice_metadata); String.prototype.startsWith, spec = {length = 1}, emit = metadata(realm_string_prototype_startswith_metadata); String.prototype.substr, spec = {length = 2}, emit = metadata(realm_string_prototype_substr_metadata); String.prototype.substring, spec = {length = 2}, emit = metadata(realm_string_prototype_substring_metadata); String.prototype.trimStart, alias = String.prototype.trimLeft; })] export native_args crate::object::string_proto_thunks::string_proto_generic_thunk, 0; with_flags(crate::closure::FN_BUILTIN)),
            spec_length,
        );
    }
    // Annex B: `trimLeft`/`trimRight` are the SAME function objects as
    // `trimStart`/`trimEnd` — `String.prototype.trimLeft === trimStart` and
    // `String.prototype.trimLeft.name === "trimStart"` — so alias the already-
    // installed property value rather than installing a second thunk (whose
    // closure would carry the name `trimLeft` and re-dispatch correctly but
    // fail the reference-equality and `.name` checks). The generic thunk reads
    // its own name off the closure, so the aliased call still trims the right
    // side. test262 `annexB/built-ins/String/.../trim{Left,Right}` (#5346).
    for (alias, canonical) in [("trimLeft", "trimStart"), ("trimRight", "trimEnd")] {
        let key = crate::string::js_string_from_bytes(canonical.as_ptr(), canonical.len() as u32);
        let value = super::js_object_get_field_by_name_f64(proto_obj, key);
        super::global_this::install_proto_method_alias(proto_obj, alias, value);
    }
}

/// Generic `String.prototype` method thunk. Performs `RequireObjectCoercible(
/// this)` + `ToString(this)` then re-dispatches to the typed string-method
/// tower (`js_native_call_method`) with the coerced string as the receiver, so
/// a boxed `new String("x")` / `new Boolean(false)` / `{ toString }` receiver
/// works and a `null`/`undefined`/`Symbol` receiver throws a `TypeError`. One
/// thunk backs every method in `GENERIC_STRING_PROTO_METHODS`; it reads its
/// own method name off the closure. It takes the call's arguments in place
/// (`FN_REST_NATIVE_ARGS`); reading the name and coercing `this` can collect,
/// so the arguments are rooted before either and read back afterwards.
pub(super) unsafe extern "C" fn string_proto_generic_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let roots = scope.root_nanbox_f64_slice(if len == 0 || args.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args, len) }
    });
    // Copy the method name to an owned String — `string_this_or_throw` may run
    // user `toString`/`valueOf` (allocates, can move the closure's name string
    // under GC), so a borrow into the header would dangle.
    let name_val = crate::closure::closure_get_dynamic_prop(closure as usize, "name");
    let name_hdr = crate::builtins::js_string_coerce(name_val);
    let name: String = unsafe { super::has_own_helpers::str_from_string_header(name_hdr) }
        .map(|s| s.to_string())
        .unwrap_or_default();
    let s = string_this_or_throw(this, &name);
    let s_val = f64::from_bits(crate::value::JSValue::string_ptr(s).bits());
    let args: Vec<f64> = roots.iter().map(|root| root.get_nanbox_f64()).collect();
    let (args_ptr, args_len) = if args.is_empty() {
        (std::ptr::null::<f64>(), 0)
    } else {
        (args.as_ptr(), args.len())
    };
    unsafe {
        super::native_call_method::js_native_call_method(
            s_val,
            name.as_ptr() as *const i8,
            name.len(),
            args_ptr,
            args_len,
        )
    }
}

/// Install `String.prototype[Symbol.iterator]` as a real, reflectable function
/// value (`{ writable: true, enumerable: false, configurable: true }`, `name`
/// `"[Symbol.iterator]"`, `length` 0). The thunk applies RequireObjectCoercible
/// + ToString to `this` and returns a codepoint-aware String iterator. Mirrors
/// the Map/Set iterator exposure (#4576).
fn install_string_iterator_symbol(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    let iter = crate::symbol::well_known_symbol("iterator");
    if iter.is_null() {
        return;
    }
    let func_ptr = crate::fn_info!(#[realm("String.prototype[\"@@iterator\"]", effects = { coerce(this, ToPrimitive); returns(fresh("%StringIteratorPrototype%")) })] export crate::object::string_proto_thunks::string_proto_symbol_iterator_thunk, 0; with_declared(0));
    let closure = crate::closure::js_closure_alloc(func_ptr, 0);
    if closure.is_null() {
        return;
    }
    super::native_module::set_bound_native_closure_name(closure, "[Symbol.iterator]");
    super::native_module::set_builtin_closure_length(closure as usize, 0);
    super::native_module::set_builtin_closure_non_constructable(closure as usize);
    super::set_builtin_property_attrs(
        closure as usize,
        "name".to_string(),
        super::PropertyAttrs::new(false, false, true),
    );
    super::set_builtin_property_attrs(
        closure as usize,
        "length".to_string(),
        super::PropertyAttrs::new(false, false, true),
    );
    let method_value = crate::value::js_nanbox_pointer(closure as i64);
    unsafe {
        crate::symbol::js_object_set_symbol_property(
            crate::value::js_nanbox_pointer(proto_obj as i64),
            f64::from_bits(crate::value::JSValue::pointer(iter as *const u8).bits()),
            method_value,
        );
    }
    crate::symbol::set_symbol_property_attrs(
        proto_obj as usize,
        iter as usize,
        super::PropertyAttrs::new(true, false, true),
    );
}

fn throw_string_proto_nullish(method: &str) -> ! {
    let msg = format!("String.prototype.{method} called on null or undefined");
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

/// `RequireObjectCoercible(this)` + `ToString(this)` for the generic-`this`
/// String.prototype methods. `this` is the receiver argument passed by
/// `.call`/`.apply`/property dispatch. `null`/`undefined` throw `TypeError`;
/// everything else (a primitive string, a boxed `String`/`Boolean`/`Number`
/// object, a `{ toString }` object) coerces via the shared `js_string_coerce`,
/// which runs user `toString`/`valueOf`.
fn string_this_or_throw(
    this: crate::closure::JsThis,
    method: &str,
) -> *mut crate::string::StringHeader {
    let this = f64::from_bits(this.bits());
    let jv = crate::value::JSValue::from_bits(this.to_bits());
    if jv.is_undefined() || jv.is_null() {
        throw_string_proto_nullish(method);
    }
    // ToString(Symbol) is a TypeError (abstract `ToString`, ECMA-262 §7.1.17) —
    // `String.prototype.codePointAt.call(Symbol(), 1)` must throw, not stringify
    // to `"Symbol(...)"`. Symbols are NaN-boxed pointers, so guard before the
    // generic `js_string_coerce` (which would render the description).
    if unsafe { crate::symbol::js_is_symbol(this) } != 0 {
        crate::collection_iter::throw_type_error("Cannot convert a Symbol value to a string");
    }
    // Host ToString differs from main only for an object receiver (realm
    // ToPrimitive); strings and other primitives skip the host check.
    #[cfg(feature = "native-host-objects")]
    if jv.is_pointer() && !jv.is_any_string() && crate::gc::host_active() {
        let string = super::global_this::host_string_intrinsics::to_string(this);
        return crate::value::js_get_string_pointer_unified(string) as *mut crate::StringHeader;
    }
    crate::builtins::js_string_coerce(this)
}

/// `ToString(this)`, then `ToIntegerOrInfinity(pos)`: the receiver and index
/// of the character-access methods. A Number `pos` converts without user
/// code, so the string stays a plain local. Any other `pos` takes the rooted
/// path.
#[inline(always)]
fn string_receiver_and_index<R>(
    this: crate::closure::JsThis,
    pos: f64,
    method: &str,
    f: impl FnOnce(*mut crate::string::StringHeader, i32) -> R,
) -> R {
    if crate::value::JSValue::from_bits(pos.to_bits()).is_number() {
        let s = string_this_or_throw(this, method);
        return f(s, crate::string::js_string_index_to_i32(pos));
    }
    string_receiver_and_converted_index(this, pos, method, f)
}

/// The receiver's `ToString` can run user code that collects and moves an
/// object `pos`; `pos`'s `valueOf`/`toString` can collect and move the
/// receiver string. Each stays in a runtime handle across the other's call.
/// The string is read back after the last conversion and handed to `f`, which
/// reads its unit before it allocates the result.
#[inline(never)]
fn string_receiver_and_converted_index<R>(
    this: crate::closure::JsThis,
    pos: f64,
    method: &str,
    f: impl FnOnce(*mut crate::string::StringHeader, i32) -> R,
) -> R {
    let scope = crate::gc::RuntimeHandleScope::new();
    let pos = scope.root_nanbox_f64(pos);
    let s = scope.root_string_ptr(string_this_or_throw(this, method));
    let idx = crate::string::js_string_index_to_i32(pos.get_nanbox_f64());
    s.with_mut_ptr(|s| f(s, idx))
}

pub(super) extern "C" fn string_proto_char_at_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    pos: f64,
) -> f64 {
    string_receiver_and_index(this, pos, "charAt", |s, idx| {
        let r = crate::string::js_string_char_at(s, idx);
        f64::from_bits(crate::value::JSValue::string_ptr(r).bits())
    })
}

pub(super) extern "C" fn string_proto_char_code_at_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    pos: f64,
) -> f64 {
    string_receiver_and_index(this, pos, "charCodeAt", |s, i| {
        crate::string::js_string_char_code_at(s, i)
    })
}

pub(super) extern "C" fn string_proto_code_point_at_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    pos: f64,
) -> f64 {
    string_receiver_and_index(this, pos, "codePointAt", |s, i| {
        crate::string::js_string_code_point_at(s, i)
    })
}

pub(super) extern "C" fn string_proto_at_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    index: f64,
) -> f64 {
    string_receiver_and_index(this, index, "at", |s, i| crate::string::js_string_at(s, i))
}

pub(super) extern "C" fn string_proto_symbol_iterator_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let s = string_this_or_throw(this, "[Symbol.iterator]");
    crate::string::string_values_iter(s)
}

#[cfg(feature = "regex-engine")]
extern "C" fn string_proto_match_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::regex::hooked::js_string_match_js(this.as_f64(), arg)
}
#[cfg(feature = "regex-engine")]
extern "C" fn string_proto_search_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::regex::hooked::js_string_search_js(this.as_f64(), arg)
}

#[cfg(feature = "regex-engine")]
extern "C" fn string_proto_match_all_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    crate::regex::hooked::js_string_match_all_js(this.as_f64(), arg)
}

#[cfg(feature = "regex-engine")]
extern "C" fn string_proto_replace_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    search: f64,
    replacement: f64,
) -> f64 {
    crate::regex::hooked::js_string_replace_js(this.as_f64(), search, replacement)
}
#[cfg(feature = "regex-engine")]
extern "C" fn string_proto_replace_all_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    search: f64,
    replacement: f64,
) -> f64 {
    crate::regex::hooked::js_string_replace_all_js(this.as_f64(), search, replacement)
}

#[cfg(feature = "regex-engine")]
extern "C" fn string_proto_split_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    separator: f64,
    limit: f64,
) -> f64 {
    crate::regex::hooked::js_string_split_js(this.as_f64(), separator, limit)
}

/// Fixed register ABI for indexOf, shared by reflective and method-site calls.
/// Coercions keep the spec order and read all movable operands from roots.
pub(super) extern "C" fn string_proto_index_of_thunk(
    _: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    search: f64,
    position: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let search = scope.root_nanbox_f64(search);
    let position = scope.root_nanbox_f64(position);
    let string = string_this_or_throw(this, "indexOf");
    let string = scope.root_string_ptr(string);
    let needle = crate::value::js_jsvalue_to_string(search.get_nanbox_f64());
    if needle.is_null() {
        return -1.0;
    }
    let needle = scope.root_string_ptr(needle);
    let from = crate::string::js_string_index_to_i32(position.get_nanbox_f64());
    string.with_const_ptr(|string_ptr| {
        needle.with_const_ptr(|needle_ptr| {
            crate::string::js_string_index_of_from(string_ptr, needle_ptr, from)
        })
    }) as f64
}

// Native methods bind their dispatch key in an immutable body, independent of
// writable function.name. Standalone installation retains its existing ABI.
#[cfg(feature = "native-host-objects")]
fn native_generic(this: crate::closure::JsThis, rest: f64, name: &'static str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    let rest = scope.root_nanbox_f64(rest);
    let source = string_this_or_throw(
        crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
        name,
    );
    let source = scope.root_string_ptr(source);
    let args = super::global_this::global_this_rest_array_values(rest.get_nanbox_f64());
    let args = scope.root_nanbox_f64_slice(&args);
    let refreshed = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    unsafe {
        super::native_call_method::string_native_method(
            source.with_const_ptr::<crate::StringHeader, _>(|p| {
                crate::value::js_nanbox_string(p as i64)
            }),
            name,
            &refreshed,
        )
        .unwrap_or_else(|| super::throw_object_type_error(b"Missing native String method body"))
    }
}

#[cfg(feature = "native-host-objects")]
macro_rules! native_string_methods {
    ($(($name:literal, $body:ident, $length:literal)),* $(,)?) => {
        $(extern "C" fn $body(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis, rest: f64,
        ) -> f64 { native_generic(this, rest, $name) })*
        pub(crate) fn native_generic_specs() -> Vec<(&'static str, &'static crate::closure::JsFunctionInfo, u32)> {
            const FLAGS: u32 = crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
            vec![$(($name, unsafe { &*crate::fn_info!($body, 1; with_rest(0), with_flags(FLAGS)) }, $length)),*]
        }
    }
}
#[cfg(feature = "native-host-objects")]
native_string_methods! {
    ("anchor", native_string_anchor, 1),
    ("big", native_string_big, 0),
    ("blink", native_string_blink, 0),
    ("bold", native_string_bold, 0),
    ("fixed", native_string_fixed, 0),
    ("fontcolor", native_string_fontcolor, 1),
    ("fontsize", native_string_fontsize, 1),
    ("italics", native_string_italics, 0),
    ("link", native_string_link, 1),
    ("small", native_string_small, 0),
    ("strike", native_string_strike, 0),
    ("sub", native_string_sub, 0),
    ("sup", native_string_sup, 0),
    ("concat", native_string_concat, 1),
    ("endsWith", native_string_ends_with, 1),
    ("includes", native_string_includes, 1),
    ("isWellFormed", native_string_is_well_formed, 0),
    ("lastIndexOf", native_string_last_index_of, 1),
    ("localeCompare", native_string_locale_compare, 1),
    ("normalize", native_string_normalize, 0),
    ("padEnd", native_string_pad_end, 1),
    ("padStart", native_string_pad_start, 1),
    ("repeat", native_string_repeat, 1),
    ("slice", native_string_slice, 2),
    ("startsWith", native_string_starts_with, 1),
    ("substr", native_string_substr, 2),
    ("substring", native_string_substring, 2),
    ("toLocaleLowerCase", native_string_to_locale_lower_case, 0),
    ("toLocaleUpperCase", native_string_to_locale_upper_case, 0),
    ("toLowerCase", native_string_to_lower_case, 0),
    ("toUpperCase", native_string_to_upper_case, 0),
    ("toWellFormed", native_string_to_well_formed, 0),
    ("trim", native_string_trim, 0),
    ("trimEnd", native_string_trim_end, 0),
    ("trimStart", native_string_trim_start, 0),
}

#[cfg(feature = "native-host-objects")]
pub(crate) fn native_specs() -> Vec<(&'static str, &'static crate::closure::JsFunctionInfo, u32)> {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
    let mut specs = native_generic_specs();
    macro_rules! add {
        ($name:literal,$body:ident,$arity:tt,$length:literal) => {
            specs.push((
                $name,
                unsafe {
                    &*crate::fn_info!($body, $arity; with_declared($arity), with_flags(FLAGS))
                },
                $length,
            ));
        };
    }
    add!("at", string_proto_at_thunk, 1, 1);
    add!("charAt", string_proto_char_at_thunk, 1, 1);
    add!("charCodeAt", string_proto_char_code_at_thunk, 1, 1);
    add!("codePointAt", string_proto_code_point_at_thunk, 1, 1);
    add!("indexOf", string_proto_index_of_thunk, 2, 1);
    #[cfg(feature = "regex-engine")]
    {
        add!("match", string_proto_match_thunk, 1, 1);
        add!("matchAll", string_proto_match_all_thunk, 1, 1);
        add!("replace", string_proto_replace_thunk, 2, 2);
        add!("replaceAll", string_proto_replace_all_thunk, 2, 2);
        add!("search", string_proto_search_thunk, 1, 1);
        add!("split", string_proto_split_thunk, 2, 2);
    }
    specs
}

#[cfg(test)]
#[path = "string_proto_thunks_tests.rs"]
mod tests;
