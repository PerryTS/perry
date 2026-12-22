//! Value formatting for `console.log`/`util.inspect`-style output.
//!
//! Split out of the original monolithic `builtins.rs` (#topic: split-large-files).
//! Contains the shared circular-reference tracking, inspect-depth/showHidden
//! guards, `format_jsvalue` / `format_jsvalue_for_json`
//! recursion, plus `util.format` / `util.inspect` entry points.

#[cfg(feature = "ohos-napi")]
use super::println;
// #9188: the function-name/source registries live in `fn_metadata` now; the
// console formatter is the one reader left in this file.
use super::fn_metadata::registered_name_string;
use super::*;

mod array_buffer;
mod boxed_primitives;
mod collection_equality;
mod errors;
#[cfg(test)]
pub(crate) use boxed_primitives::test_boxed_primitive_allocation_count;
pub(crate) use boxed_primitives::{
    boxed_primitive_json_value, boxed_primitive_payload, boxed_primitive_to_string_tag,
    boxed_string_wrapper_utf16_len,
};
pub use boxed_primitives::{
    js_boxed_bigint_new, js_boxed_boolean_new, js_boxed_number_new, js_boxed_string_new,
    js_boxed_symbol_new,
};
#[cfg(feature = "native-host-objects")]
pub(crate) use boxed_primitives::{
    native_boolean_object, native_number_object, native_string_object,
};
mod array_layout;
pub(crate) use array_layout::format_view;
mod collections;
mod identity_equality;
mod prototype_equality;
mod strip_vt;
mod typed_array_equality;
mod url_search_params;
pub(crate) use url_search_params::custom_inspect_params;
mod util_format;
pub(crate) use util_format::install_json_format;
mod value_repr;
pub(crate) use value_repr::is_array_hole;

pub use strip_vt::js_util_strip_vt_control_characters;
pub use util_format::{js_util_format, js_util_format_with_options, js_util_inspect};

/// Returns true if the f64 value is negative zero (-0.0).
/// Uses bit pattern comparison so +0.0 and -0.0 are distinguished
/// (they compare equal with normal `==`).
#[inline]
pub(crate) fn is_negative_zero(n: f64) -> bool {
    n.to_bits() == 0x8000_0000_0000_0000u64
}

// Circular-reference tracking for `format_jsvalue` / `format_jsvalue_for_json`.
// Node's `util.inspect` detects cycles and prints `<ref *N>` at the head of
// the cycle plus `[Circular *N]` at the back-edge. We track:
//   - `stack`: pointer addresses currently mid-format (the ancestor chain)
//   - `ids`: pointer address → assigned ref ID (only populated for cyclic refs)
//   - `next_id`: monotonic ID counter, allocated lazily on first back-edge
// Reset at every top-level `format_jsvalue(_, 0)` call so each print starts
// fresh. See #1204.
#[derive(Default)]
struct CircularState {
    stack: Vec<usize>,
    ids: std::collections::HashMap<usize, usize>,
    next_id: usize,
}

impl CircularState {
    fn reset(&mut self) {
        self.stack.clear();
        self.ids.clear();
        self.next_id = 0;
    }
}

thread_local! {
    static INSPECT_CIRCULAR: std::cell::RefCell<CircularState> =
        std::cell::RefCell::new(CircularState::default());
}

/// Enter an object/array for formatting. Returns:
/// - `Err(id)` if `ptr_addr` is already on the ancestor stack — caller should
///   return `[Circular *id]` immediately (no push, no body).
/// - `Ok(())` after pushing `ptr_addr` — caller must call
///   `inspect_finish_circular(ptr_addr, body)` to pop + maybe prepend `<ref *N>`.
fn inspect_enter_circular(ptr_addr: usize) -> Result<(), usize> {
    INSPECT_CIRCULAR.with(|c| {
        let mut st = c.borrow_mut();
        if st.stack.contains(&ptr_addr) {
            if let Some(&id) = st.ids.get(&ptr_addr) {
                return Err(id);
            }
            st.next_id += 1;
            let id = st.next_id;
            st.ids.insert(ptr_addr, id);
            return Err(id);
        }
        st.stack.push(ptr_addr);
        Ok(())
    })
}

/// Pop `ptr_addr` from the ancestor stack and prepend `<ref *N> ` if a
/// back-edge to it was discovered during body formatting.
fn inspect_finish_circular(ptr_addr: usize, body: String) -> String {
    INSPECT_CIRCULAR.with(|c| {
        let mut st = c.borrow_mut();
        st.stack.pop();
        match st.ids.get(&ptr_addr).copied() {
            Some(id) => format!("<ref *{}> {}", id, body),
            None => body,
        }
    })
}

/// Format a finite, non-zero, non-integer-like f64 per ECMAScript
/// Number::toString: the same formatter as `String(n)` (`js_format_f64`).
/// Caller has already filtered NaN / ±Infinity / ±0 / integer-shaped values.
///
/// Rust's `{}` / `{:e}` also emit a shortest round-tripping decimal, but when
/// the two shortest candidates are equidistant they can pick the odd final
/// digit (`2 ** -25` printed `2.9802322387695313e-8`); ECMA-262 requires the
/// even one (`…312e-8`). `ryu-js` implements that tie-break together with the
/// |n| < 10^-6 / |n| >= 10^21 notation thresholds.
#[inline]
pub(crate) fn format_finite_number_js(value: f64) -> String {
    let mut buffer = ryu_js::Buffer::new();
    buffer.format_finite(value).to_owned()
}

/// 2^53 — the largest magnitude below which every integer is exactly
/// representable as an `f64`. `console.log` / inspect / `util.format('%d')` fast
/// paths print a whole number via a direct `as i64` cast for speed, but that is
/// only the shortest-round-trip decimal *below* this bound. At/above it several
/// integers map to one double, and the exact integer carries more significant
/// digits than V8's shortest decimal (`2**58` → `288230376151711740`, not
/// `…744`); such values must go through `format_finite_number_js`, whose Rust
/// `{}` is shortest-round-trip. Refs #6127.
pub(crate) const INT_EXACT_FASTPATH_LIMIT: f64 = 9_007_199_254_740_992.0;

/// Format a finite, integer-valued `f64` as V8 would: the fast `as i64` cast
/// below 2^53, else the shortest-round-trip formatter. Callers that have already
/// established `value.fract() == 0.0` (or truncated) use this to avoid the exact
/// vs. shortest divergence at large magnitudes. Refs #6127.
pub(crate) fn format_integral_f64(value: f64) -> String {
    if value.abs() < INT_EXACT_FASTPATH_LIMIT {
        (value as i64).to_string()
    } else {
        format_finite_number_js(value)
    }
}

fn format_util_number(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_string()
    } else if value.is_infinite() {
        if value.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        }
    } else if value == 0.0 {
        if value.is_sign_negative() {
            "-0".to_string()
        } else {
            "0".to_string()
        }
    } else {
        format_finite_number_js(value)
    }
}

/// Decode the textual content of any string-shaped JSValue (heap
/// `STRING_TAG` or inline `SHORT_STRING_TAG`) into a fresh `String`.
/// Returns `None` for non-string values. SSO values are decoded
/// inline via the value's NaN-box payload — no heap touch.
///
/// Centralizes the SSO-aware dispatch every print/format/coerce
/// path needs: pre-SSO (≤ v0.5.215), the `is_string()` check used
/// throughout this file rejected SSO so any short string returned
/// by `JSON.parse` (e.g. `"perry"` from `{"foo":"perry"}`) fell
/// through to the "regular number" branch and printed as `NaN`
/// (because SHORT_STRING_TAG bits are NaN bits).
pub(crate) fn jsvalue_string_content(value: f64) -> Option<String> {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let (ptr, len) = crate::string::str_bytes_from_jsvalue(value, &mut scratch)?;
    if ptr.is_null() {
        return Some(String::new());
    }
    unsafe {
        let bytes = std::slice::from_raw_parts(ptr, len as usize);
        Some(
            std::str::from_utf8(bytes)
                .unwrap_or("[invalid utf8]")
                .to_string(),
        )
    }
}
/// Format a BigInt JSValue as its Node literal form (digits + `n`),
/// e.g. `5n`, `-12345678901234567890n`. Returns `"0n"` on a null ptr
/// rather than panicking so the formatter stays infallible.
pub(crate) fn format_bigint_literal(val: f64) -> String {
    use crate::value::JSValue;
    let jv = JSValue::from_bits(val.to_bits());
    let ptr = jv.as_bigint_ptr();
    if ptr.is_null() {
        return "0n".to_string();
    }
    unsafe {
        let str_ptr = crate::bigint_hooks::js_bigint_to_string(ptr);
        if str_ptr.is_null() {
            return "0n".to_string();
        }
        let len = (*str_ptr).byte_len as usize;
        let data = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let bytes = std::slice::from_raw_parts(data, len);
        let num_str = std::str::from_utf8(bytes).unwrap_or("0");
        format!("{}n", num_str)
    }
}

// Per-thread override for the depth at which nested objects/arrays
// collapse to `[Object]` / `[Array]`. Defaults to Node's `util.inspect`
// default of 2. The `%o` format specifier raises this temporarily to
// Node's object-format depth of 4, while `%O` uses the current inspect
// options unchanged.
thread_local! {
    static INSPECT_DEPTH_LIMIT: std::cell::Cell<usize> = const { std::cell::Cell::new(2) };
}

pub(crate) fn inspect_depth_limit() -> usize {
    INSPECT_DEPTH_LIMIT.with(|c| c.get())
}

/// RAII guard that sets the per-thread inspect depth limit for the
/// lifetime of the guard and restores the previous value on drop.
pub(crate) struct InspectDepthLimitGuard(usize);

impl InspectDepthLimitGuard {
    pub(crate) fn new(limit: usize) -> Self {
        let prev = INSPECT_DEPTH_LIMIT.with(|c| c.replace(limit));
        Self(prev)
    }
}

impl Drop for InspectDepthLimitGuard {
    fn drop(&mut self) {
        INSPECT_DEPTH_LIMIT.with(|c| c.set(self.0));
    }
}

/// Format a JS function/closure for `console.log` / `util.inspect`. Returns
/// `[Function: <name>]` when codegen has registered a name for the
/// function pointer, otherwise `[Function (anonymous)]` (matching Node's
/// output for nameless closures). When the closure carries user-attached
/// own properties (`func.toString = …`, `func.x = 1`, etc.), append a
/// Node-style `{ key: value, … }` listing — without invoking any user
/// coercion hook. Built-in slots (`name`, `prototype`, `length`,
/// `arguments`, `caller`) are filtered out so the output matches Node's
/// `util.inspect` for `function f() {}; console.log(f)` (no decoration)
/// vs. `f.x = 1; console.log(f)` (decorated). See #1202 / #1203.
fn format_function_for_console(
    closure_ptr: *const crate::closure::ClosureHeader,
    depth: usize,
) -> String {
    if closure_ptr.is_null() {
        return "[Function (anonymous)]".to_string();
    }
    if let Some(class_id) = crate::object::class_value::class_closure_id(closure_ptr as usize) {
        if inspect_show_hidden() {
            return format_function_show_hidden(
                closure_ptr,
                value_repr::class_label_for_id(class_id),
                depth,
            );
        }
        return format_class_for_console(class_id, closure_ptr);
    }

    // Snapshot user-attached own properties and filter out the built-in
    // function slots that Node hides from `util.inspect`. Node prints
    // these only when the user reassigned them — but `prototype` and
    // `name` are runtime-allocated on every function, so always hiding
    // them yields parity for the common case (`f.x = 1`).
    let props = crate::closure::closure_dynamic_props_snapshot(closure_ptr as usize);

    // The function name: prefer the codegen-registered name keyed by the
    // function pointer (real named declarations), then fall back to the
    // closure's own `name` property. Bound native-module exports
    // (`child_process.ChildProcess`, `tty.ReadStream`, `events.EventEmitter`,
    // …) all share one `BOUND_METHOD_FUNC_PTR`, so they carry no per-pointer
    // registry name — their identity lives in the `name` prop set by
    // `set_bound_native_closure_name`. Reading it here makes them print
    // `[Function: ChildProcess]` instead of `[Function (anonymous)]`,
    // matching Node. #1856.
    let registry_name: Option<String> = unsafe {
        let func_ptr = (*closure_ptr).code();
        if func_ptr.is_null() {
            None
        } else {
            registered_name_string(&*(*closure_ptr).info).filter(|n| !n.is_empty())
        }
    };
    let kind = function_kind_name(closure_ptr);
    let label = match registry_name
        .or_else(|| {
            props
                .iter()
                .find(|(k, _)| k == "name")
                .and_then(|(_, v)| jsvalue_string_content(*v))
                .filter(|n| !n.is_empty())
        })
        .or_else(|| {
            // #10084: a `Function.prototype.bind` result's `.name` is built
            // lazily and so may be absent from both the func-ptr registry
            // (bound closures share the `BOUND_FUNCTION_FUNC_PTR` sentinel,
            // never registered with a per-instance name) and the `props`
            // snapshot above (taken before any read materialized it).
            // Synthesize (and cache) it the same way any other reader of
            // `.name` would.
            unsafe {
                ((*closure_ptr).code() == crate::closure::BOUND_FUNCTION_FUNC_PTR).then(|| {
                    jsvalue_string_content(crate::closure::bound_function_lazy_name(
                        closure_ptr as usize,
                    ))
                })
            }
            .flatten()
        }) {
        Some(name) => format!("[{kind}: {name}]"),
        None => format!("[{kind} (anonymous)]"),
    };
    if inspect_show_hidden() {
        return format_function_show_hidden(closure_ptr, label, depth);
    }

    let user_props: Vec<(String, f64)> = props
        .into_iter()
        .filter(|(k, _)| {
            !matches!(
                k.as_str(),
                "name" | "prototype" | "length" | "arguments" | "caller"
            )
        })
        .collect();
    if user_props.is_empty() {
        return label;
    }
    let mut parts: Vec<String> = Vec::with_capacity(user_props.len());
    for (k, v) in user_props {
        // `format_jsvalue` skips toString/Symbol.toPrimitive coercion
        // hooks — exactly what #1203 needs (Node MUST NOT call the
        // user's `toString` while inspecting).
        parts.push(format!("{}: {}", k, format_jsvalue(v, 1)));
    }
    function_props_body(label, parts, depth)
}

/// A generator function's `prototype` while it still inherits from the
/// intrinsic `%GeneratorPrototype%` (or the async one): Node names it
/// `Object [Generator]` and lists the inherited `Symbol.toStringTag` after
/// its own keys. `None` for any other value.
fn generator_prototype_object(value: f64, tag: &str, depth: usize) -> Option<String> {
    if !JSValue::from_bits(value.to_bits()).is_pointer() {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(value);
    let proto = crate::object::js_object_get_prototype_of(value).to_bits();
    let intrinsic = if tag == "AsyncGenerator" {
        crate::object::ASYNC_GENERATOR_PROTOTYPE_PTR.load(std::sync::atomic::Ordering::Acquire)
    } else {
        crate::object::GENERATOR_PROTOTYPE_PTR.load(std::sync::atomic::Ordering::Acquire)
    } as u64;
    if intrinsic == 0 || proto & crate::value::POINTER_MASK != intrinsic {
        return None;
    }
    let names = scope.root_nanbox_f64(crate::object::js_object_get_own_property_names(
        object.get_nanbox_f64(),
    ));
    let names_ptr = || {
        crate::value::js_nanbox_get_pointer(names.get_nanbox_f64())
            as *const crate::array::ArrayHeader
    };
    let count = if names_ptr().is_null() {
        0
    } else {
        crate::array::js_array_length(names_ptr())
    };
    let mut parts = Vec::with_capacity(count as usize + 1);
    for i in 0..count {
        let Some(name) = jsvalue_string_content(crate::array::js_array_get_f64(names_ptr(), i))
        else {
            continue;
        };
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let field = crate::object::js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(object.get_nanbox_f64())
                as *const crate::object::ObjectHeader,
            key,
        );
        let enumerable = crate::object::js_object_property_is_enumerable(
            object.get_nanbox_f64(),
            crate::array::js_array_get_f64(names_ptr(), i),
        )
        .to_bits()
            == crate::value::TAG_TRUE;
        let key = format_inspect_property_key(&name);
        let rendered = format_jsvalue_for_json(field, depth + 1);
        parts.push(if enumerable {
            format!("{key}: {rendered}")
        } else {
            format!("[{key}]: {rendered}")
        });
    }
    parts.push(format!("[Symbol(Symbol.toStringTag)]: '{tag}'"));
    Some(props_body(format!("Object [{tag}]"), parts, depth, 2))
}

/// Node's `getFunctionBase` type word: `Function`, or its generator/async kind.
fn function_kind_name(closure_ptr: *const crate::closure::ClosureHeader) -> &'static str {
    use perry_abi::FunctionProtoKind;
    match crate::closure::closure_info(closure_ptr)
        .map(|info| FunctionProtoKind::of_flags(info.flags))
    {
        Some(FunctionProtoKind::AsyncFunction) => "AsyncFunction",
        Some(FunctionProtoKind::Generator) => "GeneratorFunction",
        Some(FunctionProtoKind::AsyncGenerator) => "AsyncGeneratorFunction",
        _ => "Function",
    }
}

/// Node's `reduceToSingleString` for a function base and its property
/// entries, at breakLength 80.
fn function_props_body(base: String, parts: Vec<String>, depth: usize) -> String {
    props_body(base, parts, depth, 1)
}

/// `brace_len` is Node's `braces[0].length` beyond `base`: 1 for a function's
/// separate `{`, 2 for an object whose prefix shares the brace (`Object [X] {`).
fn props_body(base: String, parts: Vec<String>, depth: usize, brace_len: usize) -> String {
    if parts.is_empty() {
        return base;
    }
    let start =
        parts.len() + array_layout::indentation_for_depth(depth) + brace_len + base.len() + 10;
    let total = parts.len() + start + parts.iter().map(String::len).sum::<usize>();
    if total <= 80 && !parts.iter().any(|p| p.contains('\n')) {
        return format!("{} {{ {} }}", base, parts.join(", "));
    }
    let body = parts
        .iter()
        .map(|p| format!("  {}", p.replace('\n', "\n  ")))
        .collect::<Vec<_>>()
        .join(",\n");
    format!("{base} {{\n{body}\n}}")
}

/// `showHidden` lists every own property in key order, the non-enumerable
/// ones (`length`, `name`, `prototype`) bracketed; `prototype.constructor`
/// is the cycle back to the function.
fn format_function_show_hidden(
    closure_ptr: *const crate::closure::ClosureHeader,
    base: String,
    depth: usize,
) -> String {
    // A back-reference wins over the depth limit, past which Node names only
    // the constructor: its own keys are what would be expanded.
    let addr = closure_ptr as usize;
    if let Err(id) = inspect_enter_circular(addr) {
        return format!("[Circular *{id}]");
    }
    if depth > inspect_depth_limit() {
        return inspect_finish_circular(addr, "[Function]".to_string());
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(f64::from_bits(crate::value::POINTER_TAG | addr as u64));
    let names = scope.root_nanbox_f64(crate::object::js_object_get_own_property_names(
        function.get_nanbox_f64(),
    ));
    let names_ptr = || {
        crate::value::js_nanbox_get_pointer(names.get_nanbox_f64())
            as *const crate::array::ArrayHeader
    };
    let count = if names_ptr().is_null() {
        0
    } else {
        crate::array::js_array_length(names_ptr())
    };
    let kind = function_kind_name(closure_ptr);
    let generator_tag = match kind {
        "GeneratorFunction" => Some("Generator"),
        "AsyncGeneratorFunction" => Some("AsyncGenerator"),
        _ => None,
    };
    let mut parts: Vec<String> = Vec::with_capacity(count as usize + 1);
    for i in 0..count {
        let key_value = crate::array::js_array_get_f64(names_ptr(), i);
        let Some(name) = jsvalue_string_content(key_value) else {
            continue;
        };
        // An accessor is labelled, and its getter runs only under `getters`.
        let accessor = crate::object::get_accessor_descriptor(
            crate::value::js_nanbox_get_pointer(function.get_nanbox_f64()) as usize,
            &name,
        );
        let value = if accessor.is_some() {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        } else {
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            crate::object::js_object_get_field_by_name_f64(
                crate::value::js_nanbox_get_pointer(function.get_nanbox_f64())
                    as *const crate::object::ObjectHeader,
                key,
            )
        };
        let key_value = crate::array::js_array_get_f64(names_ptr(), i);
        let enumerable =
            crate::object::js_object_property_is_enumerable(function.get_nanbox_f64(), key_value)
                .to_bits()
                == crate::value::TAG_TRUE;
        let rendered = match (accessor, generator_tag) {
            (Some(accessor), _) => {
                format_accessor_property(accessor, function.get_nanbox_f64(), depth)
            }
            (None, Some(tag)) if name == "prototype" => {
                generator_prototype_object(value, tag, depth + 1)
                    .unwrap_or_else(|| format_jsvalue_for_json(value, depth + 1))
            }
            (None, _) => format_jsvalue_for_json(value, depth + 1),
        };
        let key = format_inspect_property_key(&name);
        parts.push(if enumerable {
            format!("{key}: {rendered}")
        } else {
            format!("[{key}]: {rendered}")
        });
    }
    if kind != "Function" {
        // Inherited from the kind's intrinsic prototype (`addPrototypeProperties`).
        parts.push(format!("[Symbol(Symbol.toStringTag)]: '{kind}'"));
    }
    inspect_finish_circular(addr, function_props_body(base, parts, depth))
}

/// Node's own `[util.inspect.custom]` on AbortController and AbortSignal: the
/// signal's state alone, never its symbol-keyed internal slots. A subclass
/// instance carries another class id and keeps the ordinary layout.
unsafe fn format_abort_object(obj_ptr: *mut crate::object::ObjectHeader) -> Option<String> {
    let signal = match (*obj_ptr).class_id {
        crate::native_class_ids::ABORT_SIGNAL => obj_ptr,
        crate::native_class_ids::ABORT_CONTROLLER => {
            crate::event_target_hook_slots::js_abort_controller_signal(obj_ptr)
        }
        _ => return None,
    };
    let signal = format!(
        "AbortSignal {{ aborted: {} }}",
        !signal.is_null()
            && crate::event_target_hook_slots::js_abort_signal_is_aborted(signal) != 0
    );
    Some(
        if (*obj_ptr).class_id == crate::native_class_ids::ABORT_CONTROLLER {
            format!("AbortController {{ signal: {signal} }}")
        } else {
            signal
        },
    )
}

/// Node's `util.inspect` of a class constructor: `[class A extends B]`, then
/// its enumerable own properties (static fields, runtime-added keys) as
/// `{ k: v }` — the same decoration a plain function gets. Values are read as
/// data (`Object.keys` lists no accessor: class accessors are non-enumerable).
fn format_class_for_console(
    class_id: u32,
    closure_ptr: *const crate::closure::ClosureHeader,
) -> String {
    let label = value_repr::class_label_for_id(class_id);
    // The class function object is pinned: `closure_ptr` stays valid across
    // the allocations below.
    let value = f64::from_bits(crate::value::POINTER_TAG | closure_ptr as u64);
    let keys = crate::object::js_object_keys_value(value);
    let mut names: Vec<String> = Vec::new();
    if !keys.is_null() {
        for i in 0..crate::array::js_array_length(keys) {
            if let Some(name) = jsvalue_string_content(crate::array::js_array_get_f64(keys, i)) {
                names.push(name);
            }
        }
    }
    if names.is_empty() {
        return label;
    }
    let mut parts: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let v = crate::object::js_object_get_field_by_name_f64(
            closure_ptr as *const crate::object::ObjectHeader,
            key,
        );
        let rendered = format_jsvalue(v, 1);
        let rendered = if crate::value::JSValue::from_bits(v.to_bits()).is_any_string() {
            format!("'{rendered}'")
        } else {
            rendered
        };
        parts.push(format!(
            "{}: {}",
            format_inspect_property_key(&name),
            rendered
        ));
    }
    format!("{} {{ {} }}", label, parts.join(", "))
}

// Per-thread override for the `showHidden` inspect option. Defaults to
// `false` (Node default): `util.inspect` / `console.log` only show
// enumerable properties. `console.dir(value, { showHidden: true })`
// flips this for the duration of the print so non-enumerable props
// surface in `[bracketed]` form. See #1200.
thread_local! {
    static INSPECT_SHOW_HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static INSPECT_SHOW_PROXY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn inspect_show_hidden() -> bool {
    INSPECT_SHOW_HIDDEN.with(|c| c.get())
}

fn inspect_show_proxy() -> bool {
    INSPECT_SHOW_PROXY.with(|c| c.get())
}

/// RAII guard for `INSPECT_SHOW_HIDDEN`; restores the previous value on
/// drop so nested format calls don't leak the override.
pub(crate) struct InspectShowHiddenGuard(bool);

impl InspectShowHiddenGuard {
    pub(crate) fn new(show: bool) -> Self {
        let prev = INSPECT_SHOW_HIDDEN.with(|c| c.replace(show));
        Self(prev)
    }
}

impl Drop for InspectShowHiddenGuard {
    fn drop(&mut self) {
        INSPECT_SHOW_HIDDEN.with(|c| c.set(self.0));
    }
}

pub(crate) struct InspectShowProxyGuard(bool);

impl InspectShowProxyGuard {
    pub(crate) fn new(show: bool) -> Self {
        let prev = INSPECT_SHOW_PROXY.with(|c| c.replace(show));
        Self(prev)
    }
}

impl Drop for InspectShowProxyGuard {
    fn drop(&mut self) {
        INSPECT_SHOW_PROXY.with(|c| c.set(self.0));
    }
}

// Per-thread override for the `customInspect` inspect option. Defaults to
// `true` (Node default for `util.inspect` / `console.log`): when an object
// has a `[util.inspect.custom]` symbol-keyed method, the hook is invoked
// and its return value replaces the default object body. `console.dir`
// flips this to `false` so the symbol surfaces as a property listing.
// See #1201.
thread_local! {
    static INSPECT_CUSTOM_INSPECT: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

pub(crate) fn inspect_custom_inspect_enabled() -> bool {
    INSPECT_CUSTOM_INSPECT.with(|c| c.get())
}

pub(crate) struct InspectCustomInspectGuard(bool);

impl InspectCustomInspectGuard {
    pub(crate) fn new(enabled: bool) -> Self {
        let prev = INSPECT_CUSTOM_INSPECT.with(|c| c.replace(enabled));
        Self(prev)
    }
}

impl Drop for InspectCustomInspectGuard {
    fn drop(&mut self) {
        INSPECT_CUSTOM_INSPECT.with(|c| c.set(self.0));
    }
}

thread_local! {
    static INSPECT_GETTERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static INSPECT_SORTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static INSPECT_COMPACT: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    static DEEP_EQUAL_SKIP_PROTOTYPE_FORMAT: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

fn inspect_getters_enabled() -> bool {
    INSPECT_GETTERS.with(|c| c.get())
}

fn inspect_sorted_enabled() -> bool {
    INSPECT_SORTED.with(|c| c.get())
}

fn inspect_compact_enabled() -> bool {
    INSPECT_COMPACT.with(|c| c.get())
}

fn deep_equal_skip_prototype_format_enabled() -> bool {
    DEEP_EQUAL_SKIP_PROTOTYPE_FORMAT.with(|c| c.get())
}

struct DeepEqualSkipPrototypeFormatGuard(bool);

impl DeepEqualSkipPrototypeFormatGuard {
    fn new(enabled: bool) -> Self {
        let prev = DEEP_EQUAL_SKIP_PROTOTYPE_FORMAT.with(|c| c.replace(enabled));
        Self(prev)
    }
}

impl Drop for DeepEqualSkipPrototypeFormatGuard {
    fn drop(&mut self) {
        DEEP_EQUAL_SKIP_PROTOTYPE_FORMAT.with(|c| c.set(self.0));
    }
}

pub(crate) struct InspectGettersGuard(bool);

impl InspectGettersGuard {
    pub(crate) fn new(enabled: bool) -> Self {
        let prev = INSPECT_GETTERS.with(|c| c.replace(enabled));
        Self(prev)
    }
}

impl Drop for InspectGettersGuard {
    fn drop(&mut self) {
        INSPECT_GETTERS.with(|c| c.set(self.0));
    }
}

pub(crate) struct InspectSortedGuard(bool);

impl InspectSortedGuard {
    pub(crate) fn new(enabled: bool) -> Self {
        let prev = INSPECT_SORTED.with(|c| c.replace(enabled));
        Self(prev)
    }
}

impl Drop for InspectSortedGuard {
    fn drop(&mut self) {
        INSPECT_SORTED.with(|c| c.set(self.0));
    }
}

pub(crate) struct InspectCompactGuard(bool);

impl InspectCompactGuard {
    pub(crate) fn new(enabled: bool) -> Self {
        let prev = INSPECT_COMPACT.with(|c| c.replace(enabled));
        Self(prev)
    }
}

impl Drop for InspectCompactGuard {
    fn drop(&mut self) {
        INSPECT_COMPACT.with(|c| c.set(self.0));
    }
}

/// #2089: a Date's `util.inspect` rendering — ISO string (unquoted) or "Invalid Date". DateCell pointer only (gated by callers).
unsafe fn date_inspect_string(value: f64) -> String {
    let s_ptr = crate::date_hook_slots::js_date_to_iso_string(value);
    if s_ptr.is_null() {
        return "Invalid Date".to_string();
    }
    let len = (*s_ptr).byte_len as usize;
    let data = (s_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    std::str::from_utf8(bytes)
        .unwrap_or("Invalid Date")
        .to_string()
}

/// `util.inspect` arm for a Temporal cell: `Temporal.X <iso>` (or
/// `[object Object]` if the cell can't be read). Returns `None` when `addr` is
/// not a Temporal cell, so the caller's `else if let Some(..)` chain falls
/// through. Cfg-paired: with the Temporal engine gated off no cell can exist, so
/// the off twin is a constant `None` (and doesn't reference the gated module).
fn temporal_inspect_arm(addr: usize, value: f64) -> Option<String> {
    if crate::temporal::is_temporal_cell_addr(addr) {
        Some(
            crate::temporal::hooked::inspect_string(value)
                .unwrap_or_else(|| "[object Object]".to_string()),
        )
    } else {
        None
    }
}

/// Print multiple values from an array (console.log with spread support)
/// Takes a pointer to an ArrayHeader containing f64 values
/// Helper function to format a JSValue as a string (for spread arrays)
pub(crate) fn format_jsvalue(value: f64, depth: usize) -> String {
    // Top-level entry: clear circular-tracking state so each print starts
    // fresh and ref IDs restart at 1. See #1204.
    if depth == 0 {
        INSPECT_CIRCULAR.with(|c| c.borrow_mut().reset());
    }
    // Prevent stack overflow with deeply nested structures
    if depth > 10 {
        return "[...]".to_string();
    }

    let jsval = JSValue::from_bits(value.to_bits());

    unsafe {
        if jsval.is_undefined() {
            "undefined".to_string()
        } else if jsval.is_null() {
            "null".to_string()
        } else if jsval.is_bool() {
            jsval.as_bool().to_string()
        } else if jsval.is_any_string() {
            jsvalue_string_content(value).unwrap_or_else(|| "null".to_string())
        } else if jsval.is_bigint() {
            // Format BigInt by converting to string
            let ptr = jsval.as_bigint_ptr();
            if ptr.is_null() {
                "null".to_string()
            } else {
                let str_ptr = crate::bigint_hooks::js_bigint_to_string(ptr);
                if str_ptr.is_null() {
                    "0n".to_string()
                } else {
                    let len = (*str_ptr).byte_len as usize;
                    let data = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
                    let bytes = std::slice::from_raw_parts(data, len);
                    let num_str = std::str::from_utf8(bytes).unwrap_or("0");
                    format!("{}n", num_str)
                }
            }
        } else if jsval.is_reference() {
            // A heap object or a native handle (#12540); the handle-band arm
            // below keeps a handle id away from the GC-header dispatch.
            let ptr = jsval.reference_payload() as *const crate::array::ArrayHeader;
            if ptr.is_null() {
                "null".to_string()
            } else if crate::symbol::is_registered_symbol(ptr as usize) {
                // Symbols print as "Symbol(description)" inside util.inspect.
                let s = crate::symbol::js_symbol_to_string(value);
                let s_ptr = s as *const StringHeader;
                if s_ptr.is_null() {
                    "Symbol()".to_string()
                } else {
                    let len = (*s_ptr).byte_len as usize;
                    let data = (s_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
                    let bytes = std::slice::from_raw_parts(data, len);
                    std::str::from_utf8(bytes).unwrap_or("Symbol()").to_string()
                }
            } else if crate::typedarray_hook_slots::lookup_typed_array_kind(ptr as usize).is_some()
            {
                // Typed array — Int32Array(N) [ a, b, c ] etc.
                let ta = ptr as *const crate::typedarray_hook_slots::TypedArrayHeader;
                crate::typedarray_hook_slots::format_typed_array(ta, depth)
            } else if crate::buffer::is_data_view(ptr as usize) {
                let buf_ptr = ptr as *const crate::buffer::BufferHeader;
                array_buffer::format_data_view_value(buf_ptr)
            } else if crate::buffer::is_any_array_buffer(ptr as usize)
                && !crate::buffer::is_uint8array_buffer(ptr as usize)
            {
                let buf_ptr = ptr as *const crate::buffer::BufferHeader;
                let label = if crate::buffer::is_shared_array_buffer(ptr as usize) {
                    "SharedArrayBuffer"
                } else {
                    "ArrayBuffer"
                };
                array_buffer::format_array_buffer_value(buf_ptr, label)
            } else if crate::buffer::is_registered_buffer(ptr as usize) {
                // Buffer/Uint8Array — `<Buffer xx xx ...>`. No GC header, so
                // this must precede the GC_HEADER_SIZE arithmetic below (which
                // would read garbage one word before the BufferHeader).
                let buf_ptr = ptr as *const crate::buffer::BufferHeader;
                format_buffer_value(buf_ptr, depth)
            } else if crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
                (ptr as usize) as i64,
            ))
            .is_some()
            {
                // RegExp literals have their own GC kind and no enumerable
                // keys; render `/source/flags` instead (#800).
                collections::format_regexp(ptr as *const crate::regex::RegExpHeader)
            } else if crate::proxy_hooks::proxy_is_proxy(value) != 0 {
                format_proxy_value(value, depth, false)
            } else if crate::date::is_date_cell_addr(ptr as usize) {
                // #2089: a Date is a NaN-boxed `DateCell` pointer. Node's
                // `util.inspect` prints the ISO string unquoted (or
                // `Invalid Date`). Handle before the GC-header object dispatch
                // below, which would deref the 8-byte cell as an ObjectHeader.
                date_inspect_string(value)
            } else if let Some(s) = temporal_inspect_arm(ptr as usize, value) {
                // Temporal (#4686): `util.inspect` prints `Temporal.Duration
                // <P1Y…>`. Handle before the GC-header object dispatch (the cell
                // is smaller than an ObjectHeader).
                s
            } else if crate::value::addr_class::is_handle_band(ptr as usize) {
                // Refs #421: Web Fetch (and other) handles are NaN-boxed
                // POINTER_TAG values whose payload is a small registry id, NOT
                // a heap pointer — reading the GC header at `ptr - 8` would
                // SIGSEGV. Placeholder distinguishes it from "{}".
                "{}".to_string()
            } else {
                // Use GC header to determine the actual type of the object.
                // The GC header is located GC_HEADER_SIZE bytes before the user pointer.
                let gc_header =
                    (ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
                let mut gc_type = (*gc_header).obj_type;
                // #1448: a lazy-tape array (PERRY_JSON_TAPE) has obj_type
                // GC_TYPE_LAZY_ARRAY, which misses the array branch below and
                // prints `[object Object]`. Materialize it to a real array so
                // it inspects like one (mirrors the stringify redirect).
                let ptr: *const crate::array::ArrayHeader =
                    if gc_type == crate::gc::GC_TYPE_LAZY_ARRAY {
                        let m = crate::json_tape::force_materialize_lazy(
                            ptr as *mut crate::json_tape::LazyArrayHeader,
                        );
                        if m.is_null() {
                            ptr
                        } else {
                            gc_type = (*((m as *const u8).sub(crate::gc::GC_HEADER_SIZE)
                                as *const crate::gc::GcHeader))
                                .obj_type;
                            m as *const crate::array::ArrayHeader
                        }
                    } else {
                        ptr
                    };

                if gc_type == crate::gc::GC_TYPE_ERROR {
                    let error_ptr = ptr as *const crate::error::ErrorHeader;
                    errors::format_error_value(error_ptr, depth)
                } else if crate::gc_type_is_array!(gc_type) {
                    // A grown array's old head is a forwarding stub; inspect the
                    // live header (and key the cycle check on it) instead.
                    let ptr = crate::array::clean_arr_ptr(ptr);
                    if ptr.is_null() {
                        return "[]".to_string();
                    }
                    // Array — format as [ elem1, elem2, ... ] matching Node.js util.inspect.
                    // Cycle check FIRST so back-edges win over depth truncation
                    // (#1204): `a=[]; a.push(a); console.log(a)` should print
                    // `<ref *1> [ [Circular *1] ]` even when depth would have
                    // collapsed nested arrays. Then the Node default depth cap
                    // (overridable via INSPECT_DEPTH_LIMIT for `%o` /
                    // `console.dir(v, { depth })`): past that, nested arrays
                    // collapse to `[Array]`.
                    if let Err(id) = inspect_enter_circular(ptr as usize) {
                        return format!("[Circular *{}]", id);
                    }
                    if depth > inspect_depth_limit() {
                        // We just pushed; finish to keep the stack balanced.
                        return inspect_finish_circular(ptr as usize, "[Array]".to_string());
                    }
                    let maybe_arr = ptr;
                    let length = (*maybe_arr).length as usize;
                    if length == 0 && {
                        let (named, symbols) = array_extra_keys(maybe_arr);
                        named.is_empty() && symbols.is_empty()
                    } {
                        // #9463: under `showHidden` even an empty array carries
                        // its own non-enumerable `length` — node's `%o` on `[]`
                        // is `[ [length]: 0 ]`, not `[]`.
                        let empty = if inspect_show_hidden() {
                            "[ [length]: 0 ]".to_string()
                        } else {
                            "[]".to_string()
                        };
                        return inspect_finish_circular(ptr as usize, empty);
                    }
                    // #9415: a hole slot is `TAG_HOLE`, whose bits read back as
                    // a NaN, so element-by-element recursion printed
                    // `new Array(3)` as `[ NaN, NaN, NaN ]`. Runs of holes are
                    // ONE entry (`<N empty items>`), which is also why the
                    // layout below counts entries rather than slots. A sparse
                    // Array's far elements are read from its named layout,
                    // never as slots past the store.
                    let mut parts = value_repr::array_entries(maybe_arr, |elem| {
                        let elem_jsval = JSValue::from_bits(elem.to_bits());
                        // Quote string elements like Node's util.inspect: 'hello'
                        if elem_jsval.is_any_string() {
                            let s = jsvalue_string_content(elem).unwrap_or_default();
                            return value_repr::ArrayEntry::new(
                                array_layout::inspect_string_value(&s, depth + 1),
                                false,
                            );
                        }
                        let rendered = format_jsvalue(elem, depth + 1);
                        let numeric = value_repr::entry_is_numeric(elem);
                        value_repr::ArrayEntry::new(rendered, numeric)
                    });
                    if inspect_show_hidden() {
                        // #9463: `%o` is `util.inspect(v, { showHidden: true,
                        // depth: 4 })`; the array's own `length` is part of that
                        // surface.
                        parts.push(value_repr::hidden_length_entry(length));
                    }
                    parts.extend(array_extra_entries(maybe_arr, depth));
                    let body_str = value_repr::array_body(parts, depth, inspect_compact_enabled());
                    inspect_finish_circular(ptr as usize, body_str)
                } else if crate::gc_type_is_object!(gc_type) {
                    // Object — check for keys_array. Cycle check FIRST so the
                    // self-referencing case wins over the depth-2 collapse to
                    // `[Object]` (#1204). The depth cap is overridable via
                    // INSPECT_DEPTH_LIMIT for `%o` / `console.dir(v, { depth })`.
                    let obj_ptr = ptr as *const crate::object::ObjectHeader;
                    if let Some(body) = format_weak_wrapper(obj_ptr, depth) {
                        return body;
                    }
                    if let Err(id) = inspect_enter_circular(ptr as usize) {
                        return format!("[Circular *{}]", id);
                    }
                    if depth > inspect_depth_limit() {
                        return inspect_finish_circular(ptr as usize, "[Object]".to_string());
                    }
                    let _keys_array_view = crate::object::object_keys(obj_ptr);
                    let _keys_array = _keys_array_view.arr();

                    // Always route through `format_object_as_json` so the
                    // `[util.inspect.custom]` hook lookup runs even for
                    // objects with no string-keyed fields (#1247 / #1252):
                    // an object whose only own key is the inspect symbol
                    // has `keys_array == null` and the prior fast-path
                    // skipped the hook entirely, printing `{}`. The
                    // formatter itself short-circuits to `{}` when no
                    // hook fires and the keys_array is empty.
                    let body_str = format_object_as_json(obj_ptr, depth);
                    inspect_finish_circular(ptr as usize, body_str)
                } else if gc_type == crate::gc::GC_TYPE_MAP {
                    collections::format_map_with_cycle(ptr, depth)
                } else if gc_type == crate::gc::GC_TYPE_SET {
                    collections::format_set_with_cycle(ptr, depth)
                } else if gc_type == crate::gc::GC_TYPE_CLOSURE {
                    format_function_for_console(ptr as *const crate::closure::ClosureHeader, depth)
                } else if gc_type == crate::gc::GC_TYPE_PROMISE {
                    value_repr::promise_inspect(ptr as *const crate::promise::Promise, |v| {
                        format_jsvalue_for_json(v, depth + 1)
                    })
                } else {
                    // Safe fallback for unknown GC types — avoid heuristic
                    // pointer interpretation which can crash on closures,
                    // sets, maps, etc.
                    "[object Object]".to_string()
                }
            }
        } else if value_repr::is_array_hole(value) {
            // A hole that escaped its array. `js_array_get_f64` normalizes one
            // to `undefined`, so that is what it must display as — not the
            // `NaN` the raw-double tail below would produce (#9415).
            "undefined".to_string()
        } else {
            // Regular number — but first check for raw (non-NaN-boxed) heap
            // pointers. The codegen sometimes returns a raw
            // i64 buffer pointer bitcast directly to f64 (no POINTER_TAG), so
            // `jsval.is_pointer()` is false yet the bit pattern is a valid
            // buffer address. Detect this case by looking up the raw bits
            // in the thread-local BUFFER_REGISTRY.
            let raw_bits = value.to_bits();
            // #10694: a raw word must be allocator-owned before a brand probe
            // reads its header (a subnormal number has this shape too).
            if raw_bits > 0x1000
                && (raw_bits >> 48) == 0
                && crate::buffer::header_is_owned(raw_bits as usize)
            {
                if crate::typedarray_hook_slots::lookup_typed_array_kind(raw_bits as usize)
                    .is_some()
                {
                    let ta = raw_bits as *const crate::typedarray_hook_slots::TypedArrayHeader;
                    return crate::typedarray_hook_slots::format_typed_array(ta, depth);
                }
                if crate::buffer::is_registered_buffer(raw_bits as usize) {
                    let buf_ptr = raw_bits as *const crate::buffer::BufferHeader;
                    return format_buffer_value(buf_ptr, depth);
                }
            }
            let n = value;
            if n.is_nan() {
                "NaN".to_string()
            } else if n.is_infinite() {
                if n > 0.0 {
                    "Infinity".to_string()
                } else {
                    "-Infinity".to_string()
                }
            } else if is_negative_zero(n) {
                "-0".to_string()
            } else if n.fract() == 0.0 && n.abs() < INT_EXACT_FASTPATH_LIMIT {
                (n as i64).to_string()
            } else {
                format_finite_number_js(n)
            }
        }
    }
}

/// Format a Node.js Buffer as `<Buffer xx yy zz ...>` (lowercase hex bytes
/// separated by single spaces), cut after 50 bytes with `... N more bytes` as
/// Node's `util.inspect` does. A `Uint8Array` prints every element instead.
unsafe fn format_buffer_value(buf_ptr: *const crate::buffer::BufferHeader, depth: usize) -> String {
    if buf_ptr.is_null() {
        return "<Buffer >".to_string();
    }
    crate::buffer::bytes::no_gc(|scope| {
        let value = crate::value::js_nanbox_pointer(buf_ptr as i64);
        let bytes = crate::buffer::bytes::bytes(value, scope).unwrap_or(&[]);
        let len = bytes.len();

        if crate::buffer::is_uint8array_buffer(buf_ptr as usize) {
            return format_view(buf_ptr as usize, "Uint8Array", len, depth, |i| {
                bytes[i].to_string()
            });
        }

        // node prints an empty Buffer as `<Buffer >` (the payload slot is
        // always preceded by a space).
        if len == 0 {
            return "<Buffer >".to_string();
        }
        // Node caps at 50 bytes then shows "... N more bytes"
        let display_len = len.min(50);
        let mut out = String::with_capacity(9 + display_len * 3);
        out.push_str("<Buffer");
        for b in &bytes[..display_len] {
            out.push(' ');
            out.push_str(&format!("{:02x}", b));
        }
        if len > display_len {
            out.push_str(&format!(" ... {} more bytes", len - display_len));
        }
        out.push('>');
        out
    })
}

/// Node lib/internal/util/inspect.js `formatValue`: a Proxy is unwrapped
/// (`getProxyDetails`) before anything else, so no trap runs. A revoked one
/// prints `<Revoked Proxy>`. Without `showProxy` the `[util.inspect.custom]`
/// hook is read off the TARGET and called with `this` = the Proxy; what it
/// returns is the output. Else the target is formatted, as `Proxy(..)`.
fn format_proxy_value(value: f64, depth: usize, json: bool) -> String {
    if crate::proxy_hooks::proxy_is_revoked(value) != 0 {
        return "<Revoked Proxy>".to_string();
    }
    let mut target = crate::proxy_hooks::proxy_target(value);
    if !inspect_show_proxy() {
        if inspect_custom_inspect_enabled() {
            if let Some(mut obj) = plain_object_ptr(target) {
                let scope = crate::gc::RuntimeHandleScope::new();
                let proxy = scope.root_nanbox_f64(value);
                // SAFETY: `obj` is a live GC object of type OBJECT.
                if let Some(hook) = unsafe { inspect_custom_hook(&mut obj) } {
                    let this = Some(proxy.get_nanbox_f64());
                    return unsafe { run_inspect_custom_hook(hook, this, obj, depth) };
                }
                target = crate::value::js_nanbox_pointer(obj as i64);
            }
        }
        let target_str = if json {
            format_jsvalue_for_json(target, depth)
        } else {
            format_jsvalue(target, depth)
        };
        return format!("Proxy({target_str})");
    }

    let handler = crate::proxy_hooks::proxy_handler(value);
    let target_str = if json {
        format_jsvalue_for_json(target, depth + 1)
    } else {
        format_jsvalue(target, depth + 1)
    };
    let handler_str = if json {
        format_jsvalue_for_json(handler, depth + 1)
    } else {
        format_jsvalue(handler, depth + 1)
    };
    format!("Proxy [ {}, {} ]", target_str, handler_str)
}

/// The object a NaN-boxed pointer `v` holds, when it is an ordinary object
/// (GC type OBJECT, not a Proxy).
fn plain_object_ptr(v: f64) -> Option<*const crate::object::ObjectHeader> {
    let bits = v.to_bits();
    if bits & 0xFFFF_0000_0000_0000 != 0x7FFD_0000_0000_0000
        || crate::proxy_hooks::proxy_is_proxy(v) != 0
    {
        return None;
    }
    let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as *const u8;
    if (ptr as usize) < 0x10000 {
        return None;
    }
    // SAFETY: a tagged heap pointer is preceded by its GC header.
    let ty =
        unsafe { (*(ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader)).obj_type };
    (ty == crate::gc::GC_TYPE_OBJECT).then_some(ptr as *const crate::object::ObjectHeader)
}

/// The `[util.inspect.custom]` hook an object carries: its own entry for
/// `Symbol.for("nodejs.util.inspect.custom")` when that is a closure, else a
/// class method `[util.inspect.custom]() {}`, which HIR renames to
/// `__perry_inspect_custom__` on the class vtable (#1248).
#[derive(Clone, Copy)]
enum InspectCustomHook {
    Own(*const crate::closure::ClosureHeader),
    Method {
        func_ptr: usize,
        param_count: u32,
        has_synthetic_arguments: bool,
        has_rest: bool,
    },
}

/// Node does not run a prototype object's own hook (`util.inspect(C.prototype)`
/// lists its members): one whose `constructor.prototype` is the object itself.
/// The reads can run a getter and collect, so `obj` is a rooted handle.
unsafe fn is_prototype_object(obj: &crate::gc::RuntimeHandle<'_>) -> bool {
    let constructor =
        crate::value::js_get_property(obj.get_nanbox_f64(), b"constructor".as_ptr() as i64, 11);
    let tag = crate::JSValue::from_bits(constructor.to_bits());
    if tag.is_undefined() || tag.is_null() {
        return false;
    }
    let prototype = crate::value::js_get_property(constructor, b"prototype".as_ptr() as i64, 9);
    prototype.to_bits() == obj.get_nanbox_f64().to_bits()
}

/// The hook to run when inspecting `obj_ptr`: none for a prototype object.
/// Finding it can run a getter and collect; `obj_ptr` is refreshed in place.
unsafe fn inspect_custom_hook(
    obj_ptr: &mut *const crate::object::ObjectHeader,
) -> Option<InspectCustomHook> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(*obj_ptr as i64));
    let closure = scope.root_nanbox_f64(inherited_inspect_custom_closure(obj.get_nanbox_f64()));
    *obj_ptr = crate::value::js_nanbox_get_pointer(obj.get_nanbox_f64()) as *const _;
    let mut hook = closure_ptr(closure.get_nanbox_f64()).map(InspectCustomHook::Own);
    let class_id = (**obj_ptr).class_id;
    if hook.is_none()
        && class_id != 0
        && crate::object::shapes::receiver_has_class_identity(*obj_ptr)
    {
        hook = crate::object::class_method_slot_target(class_id, "__perry_inspect_custom__").map(
            |(func_ptr, param_count, has_synthetic_arguments, has_rest)| {
                InspectCustomHook::Method {
                    func_ptr,
                    param_count,
                    has_synthetic_arguments,
                    has_rest,
                }
            },
        );
    }
    // Node reads `constructor` only once a hook is found; it can run a getter.
    hook?;
    let is_prototype = is_prototype_object(&obj);
    *obj_ptr = crate::value::js_nanbox_get_pointer(obj.get_nanbox_f64()) as *const _;
    if let Some(InspectCustomHook::Own(_)) = hook {
        let ptr = crate::value::js_nanbox_get_pointer(closure.get_nanbox_f64());
        hook = Some(InspectCustomHook::Own(ptr as *const _));
    }
    if is_prototype {
        None
    } else {
        hook
    }
}

/// `obj[Symbol.for("nodejs.util.inspect.custom")]`, own or inherited, as Node
/// reads it; `undefined` when the symbol was never created.
unsafe fn inherited_inspect_custom_closure(obj: f64) -> f64 {
    let custom_sym = crate::symbol::inspect_custom_symbol_ptr();
    if custom_sym == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let sym = f64::from_bits(crate::value::JSValue::pointer(custom_sym as *const u8).bits());
    crate::symbol::js_object_get_symbol_property(obj, sym)
}

fn closure_ptr(v: f64) -> Option<*const crate::closure::ClosureHeader> {
    let bits = v.to_bits();
    if bits & 0xFFFF_0000_0000_0000 != 0x7FFD_0000_0000_0000 {
        return None;
    }
    let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as *const u8;
    if (ptr as usize) < 0x10000 || crate::value::addr_class::is_handle_band(ptr as usize) {
        return None;
    }
    // SAFETY: a tagged heap pointer is preceded by its GC header.
    let ty =
        unsafe { (*(ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader)).obj_type };
    (ty == crate::gc::GC_TYPE_CLOSURE).then_some(ptr as *const crate::closure::ClosureHeader)
}

/// Run `hook` of `obj_ptr` and format what it returns. Node invokes it as
/// `hook.call(context, depth, options, inspect)` (#1247): `this_value` is
/// that context when the value shown is a Proxy over `obj_ptr`; `None` makes
/// it `obj_ptr` itself. `depth` is the
/// REMAINING recursion budget (counts down from `util.inspect`'s `depth`
/// option, default 2); perry's internal `depth` counts UP from 0. `options`
/// is a placeholder object; `inspect` is undefined. The hook runs with
/// `customInspect` off, so a hook returning `this` does not recurse.
unsafe fn run_inspect_custom_hook(
    hook: InspectCustomHook,
    this_value: Option<f64>,
    obj_ptr: *const crate::object::ObjectHeader,
    depth: usize,
) -> String {
    let _guard = InspectCustomInspectGuard::new(false);
    let remaining = inspect_depth_limit().saturating_sub(depth) as f64;
    // The options allocation can collect: the hook, `this` and the object
    // are read back from roots after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj_ptr as i64));
    let this = scope.root_nanbox_f64(this_value.unwrap_or(obj.get_nanbox_f64()));
    let closure = match hook {
        InspectCustomHook::Own(ptr) => {
            Some(scope.root_nanbox_f64(crate::value::js_nanbox_pointer(ptr as i64)))
        }
        InspectCustomHook::Method { .. } => None,
    };
    let options_obj = crate::object::js_object_alloc(0, 0);
    let options_arg = crate::value::js_nanbox_pointer(options_obj as i64);
    let undef_arg = f64::from_bits(crate::value::TAG_UNDEFINED);
    let obj_ptr = crate::value::js_nanbox_get_pointer(obj.get_nanbox_f64()) as *const u8;
    let this_value = this_value.map(|_| this.get_nanbox_f64());
    let ret = match hook {
        InspectCustomHook::Own(_) => crate::closure::js_closure_call3(
            crate::value::js_nanbox_get_pointer(closure.unwrap().get_nanbox_f64()) as *const _,
            crate::codegen_abi::JsThis::from_f64(this.get_nanbox_f64()),
            remaining,
            options_arg,
            undef_arg,
        ),
        InspectCustomHook::Method {
            func_ptr,
            param_count,
            has_synthetic_arguments,
            has_rest,
        } => {
            let args = [remaining, options_arg, undef_arg];
            match this_value {
                None => crate::object::call_vtable_method(
                    func_ptr,
                    obj_ptr as i64,
                    args.as_ptr(),
                    args.len(),
                    param_count,
                    has_synthetic_arguments,
                    has_rest,
                ),
                Some(this) => crate::object::call_vtable_method_value(
                    func_ptr,
                    this,
                    args.as_ptr(),
                    args.len(),
                    param_count,
                    has_synthetic_arguments,
                    has_rest,
                    None,
                ),
            }
        }
    };
    let ret_jv = crate::value::JSValue::from_bits(ret.to_bits());
    if ret_jv.is_any_string() {
        return jsvalue_string_content(ret).unwrap_or_default();
    }
    // #1251: a non-string result is formatted at the hook's own `depth`.
    format_jsvalue(ret, depth)
}

fn format_weak_wrapper(
    obj_ptr: *const crate::object::ObjectHeader,
    depth: usize,
) -> Option<String> {
    use crate::weakref::WeakWrapperKind;

    match crate::weakref::weak_wrapper_kind(obj_ptr)? {
        WeakWrapperKind::WeakRef | WeakWrapperKind::FinalizationRegistry => {
            crate::weakref::weak_wrapper_inspect_label(obj_ptr).map(str::to_string)
        }
        WeakWrapperKind::WeakMap | WeakWrapperKind::WeakSet if !inspect_show_hidden() => {
            crate::weakref::weak_wrapper_inspect_label(obj_ptr).map(str::to_string)
        }
        WeakWrapperKind::WeakMap => {
            let parts = crate::weakref::weak_collection_entries(obj_ptr)
                .into_iter()
                .map(|(key, value)| {
                    format!(
                        "{} => {}",
                        format_jsvalue(key, depth + 1),
                        format_jsvalue_for_json(value, depth + 1)
                    )
                })
                .collect::<Vec<_>>();
            Some(format!("WeakMap {{ {} }}", parts.join(", ")))
        }
        WeakWrapperKind::WeakSet => {
            let parts = crate::weakref::weak_collection_entries(obj_ptr)
                .into_iter()
                .map(|(key, _)| format_jsvalue(key, depth + 1))
                .collect::<Vec<_>>();
            Some(format!("WeakSet {{ {} }}", parts.join(", ")))
        }
    }
}

/// A null-prototype namespace (`os.constants`, `fs.constants`) has no fields
/// of its own to list: its module's tables supply its members. It prints as a
/// null-prototype object holding them, as Node's plain table does.
/// `obj_ptr` is refreshed, since the prototype read can collect.
unsafe fn format_null_proto_namespace(
    obj_ptr: &mut *const crate::object::ObjectHeader,
    depth: usize,
) -> Option<String> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ns = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(*obj_ptr as i64));
    let proto = crate::object::js_object_get_prototype_of(ns.get_nanbox_f64());
    *obj_ptr = crate::value::js_nanbox_get_pointer(ns.get_nanbox_f64()) as *const _;
    if proto.to_bits() != crate::value::TAG_NULL {
        return None;
    }
    let parts = namespace_entries(&ns, depth);
    let prefix = "[Object: null prototype]";
    Some(if parts.is_empty() {
        format!("{prefix} {{}}")
    } else {
        layout_object_parts(&parts, None, Some(prefix))
    })
}

/// The own entries of a native namespace. Formatting a value can run user code
/// that moves the namespace or changes it: each key is read through its handle
/// when it is reached.
unsafe fn namespace_entries(ns: &crate::gc::RuntimeHandle<'_>, depth: usize) -> Vec<String> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let show_hidden = inspect_show_hidden();
    let addr = || crate::value::js_nanbox_get_pointer(ns.get_nanbox_f64()) as usize;
    let entry = |is_enumerable: bool, key: &str, value: &str| {
        if is_enumerable {
            format!("{key}: {value}")
        } else {
            format!("[{key}]: {value}")
        }
    };
    let names = scope.root_nanbox_f64(crate::object::js_object_get_own_property_names(
        ns.get_nanbox_f64(),
    ));
    let names_ptr = || {
        crate::value::js_nanbox_get_pointer(names.get_nanbox_f64())
            as *const crate::array::ArrayHeader
    };
    let mut named = Vec::new();
    for i in 0..crate::array::js_array_length(names_ptr()) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let key = scope.root_nanbox_f64(crate::array::js_array_get_f64(names_ptr(), i));
        let Some(name) = jsvalue_string_content(key.get_nanbox_f64()) else {
            continue;
        };
        let is_enumerable =
            crate::object::own_property_is_enumerable(ns.get_nanbox_f64(), key.get_nanbox_f64());
        if !is_enumerable && !show_hidden {
            continue;
        }
        let value = if let Some(acc) = crate::object::get_accessor_descriptor(addr(), &name) {
            format_accessor_property(acc, ns.get_nanbox_f64(), depth)
        } else {
            let key = crate::value::js_nanbox_get_pointer(key.get_nanbox_f64()) as *const _;
            let value = crate::object::js_object_get_field_by_name(addr() as *const _, key);
            format_jsvalue_for_json(f64::from_bits(value.bits()), depth + 1)
        };
        let line = entry(is_enumerable, &format_inspect_property_key(&name), &value);
        named.push((name, line));
    }
    if inspect_sorted_enabled() {
        crate::cold_sort::sort_by(&mut named, |(left, _), (right, _)| left.cmp(right));
    }
    let mut parts: Vec<String> = named.into_iter().map(|(_, line)| line).collect();
    let symbols = crate::symbol::js_object_get_own_property_symbols(ns.get_nanbox_f64());
    let symbols = scope.root_raw_const_ptr(symbols as *const crate::array::ArrayHeader);
    let count = symbols.with_const_ptr(|symbols| crate::array::js_array_length(symbols));
    for i in 0..count {
        // A symbol moves too: its address is read again after the value prints.
        let sym = || {
            let sym = symbols.with_const_ptr(|s| crate::array::js_array_get_f64(s, i));
            crate::value::js_nanbox_get_pointer(sym) as usize
        };
        let is_enumerable = crate::symbol::symbol_property_is_enumerable(addr(), sym());
        if !is_enumerable && !show_hidden {
            continue;
        }
        let entries = crate::symbol::clone_symbol_entries_for_obj_ptr(addr());
        let Some(&(_, bits)) = entries.iter().find(|(key, _)| *key == sym()) else {
            continue;
        };
        let value = format_jsvalue_for_json(f64::from_bits(bits), depth + 1);
        parts.push(entry(is_enumerable, &symbol_key_label(sym()), &value));
    }
    parts
}

/// Format an object as JSON-like string
/// Reads keys from the keys_array and values from the fields.
///
/// `depth` is the current nesting level: `format_jsvalue`/`format_jsvalue_for_json`
/// invoke this with `depth = 0` for the outermost object, and each nested
/// object recurses with `depth + 1`. The hard cap at depth > 10 remains as a
/// crash safety net for cyclic structures; the Node-style `[Object]` truncation
/// at depth > 2 is enforced by `format_jsvalue_for_json` on the way in.
unsafe fn format_object_as_json(
    mut obj_ptr: *const crate::object::ObjectHeader,
    depth: usize,
) -> String {
    if depth > 10 {
        return "{...}".to_string();
    }
    // `[util.inspect.custom]` hook: when the object carries a symbol-keyed
    // entry for `Symbol.for("nodejs.util.inspect.custom")` and the
    // `customInspect` inspect option is enabled (Node default for
    // `util.inspect` and `console.log` — `console.dir` opts out via
    // `InspectCustomInspectGuard`), invoke it and use the return value
    // verbatim when it's a string, or recursively inspect otherwise. The
    // hook itself runs with `customInspect` temporarily disabled to prevent
    // unbounded recursion if the hook returns `this`. Refs #1201.
    if inspect_custom_inspect_enabled() {
        if let Some(hook) = inspect_custom_hook(&mut obj_ptr) {
            return run_inspect_custom_hook(hook, None, obj_ptr, depth);
        }
    }
    if (*obj_ptr).class_id == crate::object::native_module::NATIVE_MODULE_CLASS_ID {
        if let Some(text) = format_null_proto_namespace(&mut obj_ptr, depth) {
            return text;
        }
    }
    let mut obj_addr = obj_ptr as usize;
    // Node's own `[util.inspect.custom]` on URLSearchParams and its iterator;
    // a user-defined hook above still wins.
    if let Some(body) = url_search_params::format_url_search_params(obj_ptr, depth) {
        return body;
    }
    if inspect_custom_inspect_enabled() {
        if let Some(body) = format_abort_object(obj_ptr as *mut crate::object::ObjectHeader) {
            return body;
        }
    }

    let boxed_base = boxed_primitives::boxed_primitive_base_for_object(obj_ptr);
    // A boxed `String` exposes its characters as integer-index own properties
    // (`"0".."len-1"`). Node folds those into the `[String: '…']` base and never
    // lists them in the `{ … }` body — only extra own keys appear. Skip them.
    let boxed_string_char_count = boxed_primitives::boxed_string_char_index_count(obj_ptr);
    let class_name = {
        let class_id = (*obj_ptr).class_id;
        // Node names `C.prototype` after the constructor it is an instance
        // of: the parent class, or none for a base class.
        let class_id = if class_id != 0
            && crate::object::class_decl_prototype_object(class_id) as usize == obj_ptr as usize
        {
            crate::object::get_parent_class_id(class_id).unwrap_or(0)
        } else {
            class_id
        };
        match class_id {
            0 => None,
            // Native-backed classes the class registry does not name.
            crate::native_class_ids::ABORT_CONTROLLER => Some("AbortController".to_string()),
            crate::native_class_ids::ABORT_SIGNAL => Some("AbortSignal".to_string()),
            _ => crate::object::class_name_for_id(class_id).filter(|name| !name.is_empty()),
        }
    };
    let error_headline = if crate::object::extends_builtin_error((*obj_ptr).class_id) {
        let (headline, refreshed_obj_ptr) = errors::format_error_subclass_headline(
            obj_ptr,
            (*obj_ptr).class_id,
            class_name.as_deref().unwrap_or("Error"),
        );
        obj_ptr = refreshed_obj_ptr;
        obj_addr = obj_ptr as usize;
        Some(headline)
    } else {
        None
    };
    let has_class_name = class_name.is_some();
    let class_name_ref = if deep_equal_skip_prototype_format_enabled() {
        None
    } else {
        class_name.as_deref()
    };
    // Node prefixes a null-prototype object with `[Object: null prototype]`
    // (e.g. `Object.create(null)`), since it has no constructor to name.
    // The object's shape (or recorded prototype) says whether it has one.
    let is_null_proto = crate::object::shapes::cell_prototype_is_null(obj_ptr as usize);
    // The display prefix before the `{ … }` body: a real class/constructor
    // name when present, otherwise `[Object: null prototype]` for a
    // null-proto plain object, otherwise nothing. (Distinct from
    // `class_name_ref`/`has_class_name`, which drive the private-field skip
    // and must reflect only a genuine class.)
    let name_prefix: Option<String> = if let Some(headline) = error_headline.as_ref() {
        Some(headline.clone())
    } else {
        match class_name_ref {
            Some(name) => Some(name.to_string()),
            None if boxed_base.is_none() && is_null_proto => {
                Some("[Object: null prototype]".to_string())
            }
            None => None,
        }
    };
    let empty_object = || {
        if let Some(headline) = error_headline.as_deref() {
            return headline.to_string();
        }
        if let Some(base) = boxed_base.as_deref() {
            return base.to_string();
        }
        match name_prefix.as_deref() {
            Some(name) => format!("{name} {{}}"),
            None => "{}".to_string(),
        }
    };

    let keys_array_view = crate::object::object_keys(obj_ptr);
    let keys_array = keys_array_view.arr();
    let key_count = if keys_array.is_null() {
        0
    } else {
        keys_array_view.count() as usize
    };

    // Honor `Object.defineProperty(..., { enumerable: false })`. By default
    // we include every key in the `keys_array` (enumerability is rarely
    // overridden, so the own holder shape summary usually admits every
    // key). Customized attributes are read from that same shape per key:
    //   - enumerable + any case → print as `key: value`
    //   - non-enumerable + showHidden → print as `[key]: value` (Node-style)
    //   - non-enumerable + !showHidden → skip
    // See #1200.
    let show_hidden = inspect_show_hidden();
    let descriptors_in_use = crate::object::owner_has_property_descriptors(obj_ptr as usize);

    let mut string_parts: Vec<(String, String)> = Vec::with_capacity(key_count);

    // A plain object's index store holds its index keys (ascending), which
    // its layout does not name: they print first, as `Object.keys` lists them.
    if let Some(view) = crate::array::subclass_elements::own_elements(obj_addr) {
        if view.plain {
            for index in crate::array::subclass_elements::own_index_keys(view) {
                // Re-read per element: formatting a value can run user code.
                let Some(bits) = crate::array::subclass_elements::own_elements(obj_addr)
                    .filter(|view| view.plain)
                    .and_then(|view| crate::array::subclass_elements::view_get(view, index))
                else {
                    continue;
                };
                let key_str = index.to_string();
                let value_str = format_jsvalue_for_json(f64::from_bits(bits), depth + 1);
                let rendered = format!("{}: {}", format_inspect_property_key(&key_str), value_str);
                string_parts.push((key_str, rendered));
            }
        }
    }

    for i in 0..key_count {
        // Get the key (NaN-boxed string pointer)
        let key_val = crate::array::js_array_get(keys_array, i as u32);
        let key_str = if key_val.is_string() {
            let key_ptr = key_val.as_string_ptr();
            if key_ptr.is_null() {
                continue;
            }
            let len = (*key_ptr).byte_len as usize;
            let data = (key_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
            let bytes = std::slice::from_raw_parts(data, len);
            std::str::from_utf8(bytes).unwrap_or("").to_string()
        } else {
            continue;
        };

        // Perry stores private class fields in the regular key table, but
        // Node's util.inspect never exposes them, even with showHidden.
        if has_class_name && key_str.starts_with('#') {
            continue;
        }

        // Perry's hidden runtime-internal own keys physically live in the
        // keys_array but are not JS properties at all: the #6438 class-object
        // parent edge (`__perry_parent_class`), the #10624 constructing-class
        // instance pin (`__perry_ctor_class_object`), the Map/Set subclass
        // backing store, WeakMap entries, capture snapshots, private brands.
        // `is_internal_runtime_key` is the one exact allowlist every other
        // own-key consumer already applies — `Object.keys`, `for…in`,
        // `getOwnPropertyNames`, `JSON.stringify`, `hasOwnProperty`, spread.
        // util.inspect was the lone hold-out, so a per-evaluation class object
        // (or any instance constructed from one) rendered
        // `{ __perry_ctor_class_object: … }` in its body where Node prints
        // nothing. `showHidden` deliberately does NOT reveal them: it exposes
        // non-enumerable JS properties, and these are runtime bookkeeping.
        if crate::object::is_internal_runtime_key(&key_str)
            || crate::object::key_attrs::object_key_is_private(obj_ptr, key_str.as_bytes())
            // An optional key whose slot holds the hole is absent.
            || crate::object::key_view::position_is_hole(obj_ptr, keys_array_view, i as u32)
        {
            continue;
        }

        // Error inspection consumes an own `name` into the headline. Node
        // does not print it again as an enumerable body property unless
        // showHidden asks for the complete reflective surface.
        if error_headline.is_some() && !show_hidden && key_str == "name" {
            continue;
        }

        // Hide a boxed String's character index properties (`"0".."len-1"`):
        // they are rendered by the `[String: '…']` base, not the body.
        if let Some(char_count) = boxed_string_char_count {
            if let Ok(idx) = key_str.parse::<usize>() {
                if idx < char_count {
                    continue;
                }
            }
        }

        // `String` exotic objects always have a non-enumerable own `length`.
        // Its descriptor is installed through the gate-neutral built-in
        // descriptor path, so the process-wide user-descriptor fast-path flag
        // can legitimately still be false. Do not let that optimization make
        // util.inspect print `length` as an ordinary enumerable property.
        let is_boxed_string_length = boxed_string_char_count.is_some() && key_str == "length";
        let is_enumerable = if is_boxed_string_length {
            false
        } else if descriptors_in_use {
            crate::object::get_property_attrs(obj_addr, &key_str)
                .map(|a| a.enumerable())
                .unwrap_or(true)
        } else {
            true
        };
        if !is_enumerable && !show_hidden {
            continue;
        }

        let value_str = if let Some(acc) =
            crate::object::get_accessor_descriptor(obj_addr, &key_str)
        {
            format_accessor_property(acc, crate::value::js_nanbox_pointer(obj_addr as i64), depth)
        } else {
            let value =
                f64::from_bits(crate::object::js_object_get_key_field(obj_ptr, i as u32).bits());
            format_jsvalue_for_json(value, depth + 1)
        };

        let display_key = format_inspect_property_key(&key_str);
        let rendered = if is_enumerable {
            format!("{}: {}", display_key, value_str)
        } else {
            // Node wraps non-enumerable keys in brackets under showHidden.
            format!("[{}]: {}", display_key, value_str)
        };
        string_parts.push((key_str, rendered));
    }

    if inspect_sorted_enabled() {
        crate::cold_sort::sort_by(&mut string_parts, |(left, _), (right, _)| left.cmp(right));
    }

    let proto_parts = if show_hidden && has_class_name {
        let own: Vec<&str> = string_parts.iter().map(|(key, _)| key.as_str()).collect();
        class_prototype_accessor_parts(obj_ptr, &own, depth)
    } else {
        Vec::new()
    };
    let mut parts: Vec<String> = string_parts
        .into_iter()
        .map(|(_, rendered)| rendered)
        .collect();

    // Append symbol-keyed properties last (matches Node's enumeration order:
    // string keys first, then symbol keys): `Symbol(<desc>): <value>`, and
    // a non-enumerable one (a class method) only under `showHidden`, in
    // brackets. Refs #1201.
    let sym_entries = crate::symbol::clone_symbol_entries_for_obj_ptr(obj_addr);
    for (sym_ptr_usize, val_bits) in sym_entries {
        let is_enumerable = crate::symbol::symbol_property_is_enumerable(obj_addr, sym_ptr_usize);
        if !is_enumerable && !show_hidden {
            continue;
        }
        let sym_label = symbol_key_label(sym_ptr_usize);
        let value = f64::from_bits(val_bits);
        let value_str = format_jsvalue_for_json(value, depth + 1);
        parts.push(if is_enumerable {
            format!("{}: {}", sym_label, value_str)
        } else {
            format!("[{}]: {}", sym_label, value_str)
        });
    }

    parts.extend(proto_parts);

    if parts.is_empty() {
        return empty_object();
    }
    layout_object_parts(&parts, boxed_base.as_deref(), name_prefix.as_deref())
}

/// The `{ … }` layout of an object's rendered entries, after its boxed base or
/// its name.
fn layout_object_parts(
    parts: &[String],
    boxed_base: Option<&str>,
    name_prefix: Option<&str>,
) -> String {
    let single_line = match (boxed_base, name_prefix) {
        (Some(base), _) => format!("{} {{ {} }}", base, parts.join(", ")),
        (None, Some(name)) => format!("{} {{ {} }}", name, parts.join(", ")),
        (None, None) => format!("{{ {} }}", parts.join(", ")),
    };
    // Node's `util.inspect` switches to multi-line layout when the single-line
    // rendering would exceed `breakLength` (default 80). The threshold is
    // measured against the body alone — we approximate with 72 here because
    // outer callers (arrays, nested objects) may prepend indentation that
    // pushes the final width past 80. Empty / short bodies stay on one line
    // so `console.dir({ foo: 1 })` keeps printing `{ foo: 1 }`. Refs #1201.
    //
    // #1249: if any rendered child already contains a newline (its own
    // nested formatter chose multi-line), the outer MUST also break — keeping
    // it single-line would re-emit the child's continuation lines without our
    // indent prefix, producing a left-aligned inner body inside an indented
    // outer body.
    let any_child_multiline = parts.iter().any(|p| p.contains('\n'));
    if inspect_compact_enabled() && !any_child_multiline && single_line.len() <= 72 {
        return single_line;
    }
    let indent = "  ";
    let body = parts
        .iter()
        .map(|p| format!("{}{}", indent, p.replace('\n', "\n  ")))
        .collect::<Vec<_>>()
        .join(",\n");
    match (boxed_base, name_prefix) {
        (Some(base), _) => format!("{} {{\n{}\n}}", base, body),
        (None, Some(name)) => format!("{} {{\n{}\n}}", name, body),
        (None, None) => format!("{{\n{}\n}}", body),
    }
}

/// Node's `showHidden` lists the accessors a class instance inherits from up
/// to three user-class prototypes (`addPrototypeProperties`), after its own
/// keys and skipping names it owns or a nearer prototype already listed.
/// shortcut: walks the declared class chain and lists accessors only, not
/// non-function data on a prototype or a prototype replaced at runtime.
unsafe fn class_prototype_accessor_parts(
    obj: *const crate::object::ObjectHeader,
    own: &[&str],
    depth: usize,
) -> Vec<String> {
    let mut class_id = (*obj).class_id;
    if crate::object::class_decl_prototype_object(class_id) as usize == obj as usize {
        // A prototype object lists what it inherits, not its own keys again.
        match crate::object::get_parent_class_id(class_id) {
            Some(parent) if parent != 0 => class_id = parent,
            _ => return Vec::new(),
        }
    }
    let mut found: Vec<(String, crate::object::AccessorDescriptor)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    {
        let _no_move = crate::gc::GcSuppressScope::new();
        for _ in 0..3 {
            let proto =
                JSValue::from_bits(crate::object::class_decl_prototype_value(class_id).to_bits());
            if !proto.is_pointer() {
                break;
            }
            let proto_addr = proto.as_pointer::<crate::object::ObjectHeader>() as usize;
            let names = JSValue::from_bits(
                crate::object::js_object_get_own_property_names(f64::from_bits(proto.bits()))
                    .to_bits(),
            );
            let mut level = Vec::new();
            if names.is_pointer() {
                let arr = names.as_pointer::<crate::array::ArrayHeader>();
                for i in 0..(*arr).length {
                    let Some(name) = jsvalue_string_content(crate::array::js_array_get_f64(arr, i))
                    else {
                        continue;
                    };
                    if name == "constructor" || own.contains(&name.as_str()) || seen.contains(&name)
                    {
                        continue;
                    }
                    if let Some(acc) = crate::object::get_accessor_descriptor(proto_addr, &name) {
                        found.push((name.clone(), acc));
                    }
                    level.push(name);
                }
            }
            seen.extend(level);
            match crate::object::get_parent_class_id(class_id) {
                Some(parent) if parent != 0 => class_id = parent,
                _ => break,
            }
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    found
        .into_iter()
        .map(|(name, acc)| {
            format!(
                "[{}]: {}",
                format_inspect_property_key(&name),
                format_accessor_property(acc, receiver.get_nanbox_f64(), depth)
            )
        })
        .collect()
}

unsafe fn symbol_key_label(sym_addr: usize) -> String {
    let sym_f64 =
        f64::from_bits(0x7FFD_0000_0000_0000u64 | (sym_addr as u64 & 0x0000_FFFF_FFFF_FFFFu64));
    let s_ptr = crate::symbol::js_symbol_to_string(sym_f64) as *const StringHeader;
    if s_ptr.is_null() {
        return "Symbol()".to_string();
    }
    let len = (*s_ptr).byte_len as usize;
    let data = (s_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    std::str::from_utf8(bytes).unwrap_or("Symbol()").to_string()
}

/// An array's own non-index properties as Node prints them after the
/// elements: named keys in insertion order, then symbol keys; non-enumerable
/// ones only under `showHidden`, in brackets.
unsafe fn array_extra_entries(
    arr: *const crate::array::ArrayHeader,
    depth: usize,
) -> Vec<value_repr::ArrayEntry> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (named, symbols) = array_extra_keys(arr);
    let arr = scope.root_raw_mut_ptr(arr as *mut crate::array::ArrayHeader);
    let arr_ptr = || arr.with_mut_ptr(|a: *mut crate::array::ArrayHeader| a as usize);
    let entry = |is_enumerable: bool, key: &str, value: &str| {
        value_repr::ArrayEntry::new(
            if is_enumerable {
                format!("{key}: {value}")
            } else {
                format!("[{key}]: {value}")
            },
            false,
        )
    };
    let symbols: Vec<_> = symbols
        .into_iter()
        .map(|(sym_addr, bits, is_enumerable)| {
            (
                sym_addr,
                scope.root_nanbox_f64(f64::from_bits(bits)),
                is_enumerable,
            )
        })
        .collect();
    let mut out = Vec::new();
    for (key, is_enumerable) in named {
        let value_str = if let Some(acc) = crate::object::get_accessor_descriptor(arr_ptr(), &key) {
            format_accessor_property(
                acc,
                crate::value::js_nanbox_pointer(arr_ptr() as i64),
                depth,
            )
        } else {
            match crate::array::named_props::array_named_property_get_by_name(
                arr_ptr() as *const _,
                &key,
            ) {
                Some(v) => format_jsvalue_for_json(v, depth + 1),
                None => continue,
            }
        };
        out.push(entry(
            is_enumerable,
            &format_inspect_property_key(&key),
            &value_str,
        ));
    }
    for (sym_addr, value, is_enumerable) in symbols {
        let value_str = format_jsvalue_for_json(value.get_nanbox_f64(), depth + 1);
        out.push(entry(
            is_enumerable,
            &symbol_key_label(sym_addr),
            &value_str,
        ));
    }
    out
}

/// The keys [`array_extra_entries`] prints, without reading their values:
/// named keys with their enumerability, then symbol keys with their value
/// bits. Non-enumerable keys appear only under `showHidden`.
unsafe fn array_extra_keys(
    arr: *const crate::array::ArrayHeader,
) -> (Vec<(String, bool)>, Vec<(usize, u64, bool)>) {
    let show_hidden = inspect_show_hidden();
    let mut named = Vec::new();
    let all = crate::array::named_props::array_named_property_names(arr, false);
    if !all.is_empty() {
        let enumerable = crate::array::named_props::array_named_property_names(arr, true);
        for key in all {
            if key == "length" || crate::object::canonical_array_index(&key).is_some() {
                continue;
            }
            let is_enumerable = enumerable.contains(&key);
            if is_enumerable || show_hidden {
                named.push((key, is_enumerable));
            }
        }
    }
    let symbols = crate::symbol::clone_symbol_entries_for_obj_ptr(arr as usize)
        .into_iter()
        .filter_map(|(sym_addr, bits)| {
            let is_enumerable =
                crate::symbol::symbol_property_is_enumerable(arr as usize, sym_addr);
            (is_enumerable || show_hidden).then_some((sym_addr, bits, is_enumerable))
        })
        .collect();
    (named, symbols)
}

/// `receiver` is the inspected object, the getter's `this` under `getters`.
fn format_accessor_property(
    acc: crate::object::AccessorDescriptor,
    receiver: f64,
    depth: usize,
) -> String {
    let has_getter = acc.get != 0;
    let has_setter = acc.set != 0;
    let label = match (has_getter, has_setter) {
        (true, true) => "Getter/Setter",
        (true, false) => "Getter",
        (false, true) => "Setter",
        (false, false) => return "undefined".to_string(),
    };

    if inspect_getters_enabled() && has_getter {
        if acc.get & crate::value::POINTER_MASK != 0 {
            let value = unsafe { crate::object::invoke_accessor_getter(acc.get, receiver) };
            let rendered = format_jsvalue_for_json(f64::from_bits(value.bits()), depth + 1);
            // Node prints an object result after the label, a primitive inside it.
            let is_object = value.is_pointer()
                && !value.is_any_string()
                && !crate::closure::is_closure_ptr(value.as_pointer::<u8>() as usize);
            return if is_object {
                format!("[{label}] {rendered}")
            } else {
                format!("[{label}: {rendered}]")
            };
        }
    }

    format!("[{}]", label)
}

/// Format a JSValue for JSON output (strings get quotes)
///
/// Node's `util.inspect` default options truncate nested objects at depth 2 —
/// anything past that prints as `[Object]` / `[Array]`. We mirror that so
/// `console.log({ a: { b: { c: { d: 1 } } } })` matches Node byte-for-byte.
/// The hard guard at depth > 10 remains as a crash safety net for pathological
/// cyclic structures.
fn format_jsvalue_for_json(value: f64, depth: usize) -> String {
    // Top-level callers (`deep_equal`, JSON stringify) reach this directly,
    // not through `format_jsvalue`. Reset circular state at depth=0 so we
    // don't accumulate stale ref IDs across unrelated print/compare calls.
    if depth == 0 {
        INSPECT_CIRCULAR.with(|c| c.borrow_mut().reset());
    }
    if depth > 10 {
        return "\"...\"".to_string();
    }

    let jsval = JSValue::from_bits(value.to_bits());

    unsafe {
        if jsval.is_undefined() {
            "undefined".to_string()
        } else if jsval.is_null() {
            "null".to_string()
        } else if jsval.is_bool() {
            jsval.as_bool().to_string()
        } else if jsval.is_any_string() {
            // A string value is quoted and escaped the way node's
            // `util.inspect` prints it. SSO + heap strings handled
            // identically via the central decoder.
            let s = jsvalue_string_content(value).unwrap_or_default();
            array_layout::inspect_string_value(&s, depth)
        } else if jsval.is_bigint() {
            let ptr = jsval.as_bigint_ptr();
            if ptr.is_null() {
                "null".to_string()
            } else {
                let str_ptr = crate::bigint_hooks::js_bigint_to_string(ptr);
                if str_ptr.is_null() {
                    "0n".to_string()
                } else {
                    let len = (*str_ptr).byte_len as usize;
                    let data = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
                    let bytes = std::slice::from_raw_parts(data, len);
                    let num_str = std::str::from_utf8(bytes).unwrap_or("0");
                    format!("{}n", num_str)
                }
            }
        } else if jsval.is_reference() {
            // A heap object or a native handle (#12540); the handle-band arm
            // below keeps a handle id away from the GC-header dispatch.
            let ptr = jsval.reference_payload() as *const crate::array::ArrayHeader;
            if ptr.is_null() {
                "null".to_string()
            } else {
                // #1457: classify the heap type from the GC header, NOT from
                // `*(ptr as *const u32)`. That first word is an ArrayHeader's
                // `length`, so a length-2 array collided with
                // `OBJECT_TYPE_ERROR == 2` and was misread as an Error —
                // dereferencing element bits as name/message string pointers
                // and segfaulting (any object with a 2-element array field,
                // tape or not, crashed `console.log`). Mirrors the main
                // `format_jsvalue` formatter's GC-header dispatch.
                //
                // A small registry-id handle (`< 0x200000`, e.g. a Web Fetch
                // Request) carries no GC header, so reading `ptr - 8` would
                // deref unmapped memory — print a placeholder instead.
                if crate::proxy_hooks::proxy_is_proxy(value) != 0 {
                    format_proxy_value(value, depth, true)
                } else if crate::date::is_date_cell_addr(ptr as usize) {
                    // #2089: Date inside an inspected object — ISO string
                    // unquoted (or `Invalid Date`), not the 8-byte cell deref'd
                    // as an object.
                    date_inspect_string(value)
                } else if let Some(s) = temporal_inspect_arm(ptr as usize, value) {
                    // Temporal value inside an inspected object → `Temporal.X <iso>`.
                    s
                } else if crate::value::addr_class::is_handle_band(ptr as usize) {
                    "[object Object]".to_string()
                } else if crate::symbol::is_registered_symbol(ptr as usize)
                    || crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
                        (ptr as usize) as i64,
                    ))
                    .is_some()
                    || crate::buffer::is_registered_buffer(ptr as usize)
                    || crate::typedarray_hook_slots::lookup_typed_array_kind(ptr as usize).is_some()
                {
                    // Symbol / RegExp / Buffer / TypedArray field values need
                    // type-specific rendering this JSON-ish formatter never
                    // implemented — they collapsed to `[object Object]` / `{}`
                    // (#800). Delegate to `format_jsvalue`, which gates these
                    // on the same registries BEFORE any GC-header read (Buffers
                    // carry no GC header, so the read below would be garbage).
                    format_jsvalue(value, depth)
                } else {
                    let gc_header = (ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE)
                        as *const crate::gc::GcHeader;
                    let mut gc_type = (*gc_header).obj_type;
                    // #1448: materialize a nested lazy-tape array so it inspects
                    // as a real array. Reading its LazyArrayHeader as an
                    // ArrayHeader below would otherwise read garbage and SIGSEGV.
                    let ptr: *const crate::array::ArrayHeader =
                        if gc_type == crate::gc::GC_TYPE_LAZY_ARRAY {
                            let m = crate::json_tape::force_materialize_lazy(
                                ptr as *mut crate::json_tape::LazyArrayHeader,
                            );
                            if m.is_null() {
                                ptr
                            } else {
                                gc_type = (*((m as *const u8).sub(crate::gc::GC_HEADER_SIZE)
                                    as *const crate::gc::GcHeader))
                                    .obj_type;
                                m as *const crate::array::ArrayHeader
                            }
                        } else {
                            ptr
                        };

                    if gc_type == crate::gc::GC_TYPE_ERROR {
                        let error_ptr = ptr as *const crate::error::ErrorHeader;
                        errors::format_error_value(error_ptr, depth)
                    } else if crate::gc_type_is_array!(gc_type) {
                        // A grown array's old head is a forwarding stub; inspect the
                        // live header (and key the cycle check on it) instead.
                        let ptr = crate::array::clean_arr_ptr(ptr);
                        if ptr.is_null() {
                            return "[]".to_string();
                        }
                        // Cycle check FIRST so back-edges always print as
                        // `[Circular *N]` regardless of depth (#1204). The
                        // depth cap is overridable via INSPECT_DEPTH_LIMIT
                        // for `%o` / `console.dir(v, { depth })`.
                        if let Err(id) = inspect_enter_circular(ptr as usize) {
                            return format!("[Circular *{}]", id);
                        }
                        if depth > inspect_depth_limit() {
                            return inspect_finish_circular(ptr as usize, "[Array]".to_string());
                        }
                        let maybe_arr = ptr;
                        let length = (*maybe_arr).length as usize;
                        if length > 1_000_000 {
                            return inspect_finish_circular(ptr as usize, "[Array]".to_string());
                        }
                        // #9415: the same hole grouping the `format_jsvalue`
                        // array arm does. This is the twin that renders an
                        // array reached as an object FIELD, so without it
                        // `{ h: new Array(3) }` still said
                        // `{ h: [ NaN, NaN, NaN ] }`.
                        let mut parts = value_repr::array_entries(maybe_arr, |elem| {
                            let rendered = format_jsvalue_for_json(elem, depth + 1);
                            let numeric = value_repr::entry_is_numeric(elem);
                            value_repr::ArrayEntry::new(rendered, numeric)
                        });
                        // #9463: the `showHidden` tail belongs on nested arrays
                        // too — node's `%o` on `{ a: [1, 2] }` is
                        // `{ a: [ 1, 2, [length]: 2 ] }`.
                        if inspect_show_hidden() {
                            parts.push(value_repr::hidden_length_entry(length));
                        }
                        parts.extend(array_extra_entries(maybe_arr, depth));
                        let body_str =
                            value_repr::array_body(parts, depth, inspect_compact_enabled());
                        inspect_finish_circular(ptr as usize, body_str)
                    } else if crate::gc_type_is_object!(gc_type) {
                        // Cycle check FIRST so back-edges win over the
                        // depth-limit collapse to `[Object]` (#1204). The
                        // depth cap is overridable via INSPECT_DEPTH_LIMIT
                        // for `%o` / `console.dir(v, { depth })`.
                        let obj_ptr = ptr as *const crate::object::ObjectHeader;
                        if let Some(body) = format_weak_wrapper(obj_ptr, depth) {
                            return body;
                        }
                        if let Err(id) = inspect_enter_circular(ptr as usize) {
                            return format!("[Circular *{}]", id);
                        }
                        if depth > inspect_depth_limit() {
                            return inspect_finish_circular(ptr as usize, "[Object]".to_string());
                        }
                        let keys_array_view = crate::object::object_keys(obj_ptr);
                        let keys_array = keys_array_view.arr();
                        // A URLSearchParams iterator holds only reserved
                        // fields, so it has no keys array to vet.
                        let body_str = if (!keys_array.is_null()
                            && (keys_array as usize) > 0x10000
                            && ((keys_array as u64) >> 48) == 0)
                            || (*obj_ptr).class_id
                                == crate::url::search_params_iter::URL_SEARCH_PARAMS_ITERATOR_CLASS_ID
                        {
                            format_object_as_json(obj_ptr, depth)
                        } else {
                            "[object Object]".to_string()
                        };
                        inspect_finish_circular(ptr as usize, body_str)
                    } else if gc_type == crate::gc::GC_TYPE_MAP {
                        collections::format_map_with_cycle(ptr, depth)
                    } else if gc_type == crate::gc::GC_TYPE_SET {
                        collections::format_set_with_cycle(ptr, depth)
                    } else if gc_type == crate::gc::GC_TYPE_CLOSURE {
                        // Function-valued field: route through the same display
                        // path as `format_jsvalue` so the registered function
                        // name flows out instead of `[object Object]`.
                        format_function_for_console(
                            ptr as *const crate::closure::ClosureHeader,
                            depth,
                        )
                    } else if gc_type == crate::gc::GC_TYPE_PROMISE {
                        // Promise-valued field. Without this arm it fell to
                        // `[object Object]` below, so the state defect was
                        // invisible here rather than merely wrong (#9415).
                        value_repr::promise_inspect(ptr as *const crate::promise::Promise, |v| {
                            format_jsvalue_for_json(v, depth + 1)
                        })
                    } else {
                        "[object Object]".to_string()
                    }
                }
            }
        } else if value_repr::is_array_hole(value) {
            "undefined".to_string()
        } else {
            // A TypedArray field is a RAW (non-NaN-boxed) heap pointer, so it
            // lands here, not in the pointer branch; redirect it (#800).
            if let Some(s) = collections::raw_heap_pointer_display(value, depth) {
                return s;
            }
            let n = value;
            if n.is_nan() {
                "NaN".to_string()
            } else if n.is_infinite() {
                if n > 0.0 {
                    "Infinity".to_string()
                } else {
                    "-Infinity".to_string()
                }
            } else if is_negative_zero(n) {
                "-0".to_string()
            } else if n.fract() == 0.0 && n.abs() < INT_EXACT_FASTPATH_LIMIT {
                (n as i64).to_string()
            } else {
                format_finite_number_js(n)
            }
        }
    }
}

/// Render an own-property name the way Node's `util.inspect` does: the
/// conservative ASCII identifier subset stays bare, while punctuation,
/// whitespace, numeric-leading, and non-ASCII names are quoted. `$` is a
/// valid JavaScript identifier character but Node deliberately quotes it in
/// inspected object keys.
fn format_inspect_property_key(key: &str) -> String {
    let mut chars = key.chars();
    let is_bare = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if is_bare {
        return key.to_string();
    }

    array_layout::quote_inspect_string(key)
}

#[cfg(test)]
mod inspect_property_key_tests;

#[cfg(test)]
mod internal_key_hiding_tests;

mod deep_equal;
pub use deep_equal::*;

/// Print an array in the format [element1, element2, ...]
#[unsafe(no_mangle)]
pub extern "C" fn js_array_print(arr_ptr: *const crate::array::ArrayHeader) {
    if arr_ptr.is_null() {
        println!("null");
        return;
    }

    unsafe {
        let arr = crate::array::clean_arr_ptr(arr_ptr);
        if arr.is_null() {
            println!("[]");
            return;
        }
        // Holes and a sparse Array's absent indices print as `undefined`; no
        // slot past the store is read.
        let length = (*arr).length as usize;
        let mut parts: Vec<String> = Vec::new();
        crate::array::array_for_each_own_element(arr, |index, value| {
            parts.resize(index as usize, "undefined".to_string());
            parts.push(format_jsvalue_for_json(value, 0));
            true
        });
        parts.resize(length, "undefined".to_string());
        println!("[{}]", parts.join(", "));
    }
}
