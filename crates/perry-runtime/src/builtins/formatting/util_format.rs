//! `util.format` / `util.formatWithOptions` / `util.inspect` family —
//! the printf-style formatter entry points and their `%j` cycle-detection
//! helpers. Split out of `formatting.rs` to keep that file under the
//! file-size gate; the shared per-tag value formatter (`format_jsvalue` /
//! `format_jsvalue_for_json`) and the deep-equal machinery stay in the parent.

use super::hook_arguments::{boolean, overlay_user_options};
use super::*;

/// #1002: `util.format(fmt, ...args)` / `util.formatWithOptions(opts,
/// fmt, ...args)` native implementation. Codegen bundles the call args
/// into a heap-allocated array (same shape as `js_console_log_spread`)
/// and calls in here; the first element is the format string and the
/// rest are substitution values. Returns a NaN-boxed string.
///
/// Placeholder support mirrors Node's `util.format` for the substrings
/// most callers care about: `%s` (string-coerce), `%d` (Number-coerce),
/// `%i` (integer), `%f` (float), `%j` (JSON), `%o`/`%O` (object inspect),
/// `%%` (literal percent). Anything else is left as-is. Trailing args without a
/// matching placeholder are appended space-separated, again matching
/// Node.
///
/// When the first array element isn't a string, Node falls back to
/// space-joining every arg through `util.inspect` — same here, going
/// through `format_jsvalue` for parity with `console.log`.
// `%j` must turn circular `JSON.stringify` failures into a whole-placeholder
// `[Circular]`. Perry's exceptions longjmp through generated try frames, so
// preflight the JSON-visible graph instead of attempting to catch here.
unsafe fn util_format_json_arg_has_cycle(value: f64) -> bool {
    let mut stack = Vec::new();
    util_format_json_value_has_cycle(value, &mut stack)
}

unsafe fn util_format_json_value_has_cycle(value: f64, stack: &mut Vec<usize>) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_pointer() {
        let ptr = jv.as_pointer::<u8>();
        return util_format_json_ptr_has_cycle(ptr, stack);
    }
    // Not a POINTER_TAG value: a primitive. A word whose top 16 bits are
    // clear is a Number (a denormal, or +0), not a raw pointer.
    false
}

unsafe fn util_format_json_ptr_has_cycle(ptr: *const u8, stack: &mut Vec<usize>) -> bool {
    let addr = ptr as usize;
    if crate::value::addr_class::is_handle_band(addr)
        || crate::buffer::is_registered_buffer(addr)
        || crate::symbol::is_registered_symbol(addr)
    {
        return false;
    }
    let gc_header = ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    match (*gc_header).obj_type {
        crate::gc_array_type_pat!() => util_format_json_array_has_cycle(ptr, stack),
        crate::gc_object_type_pat!() => util_format_json_object_has_cycle(ptr, stack),
        _ => false,
    }
}

unsafe fn util_format_json_array_has_cycle(ptr: *const u8, stack: &mut Vec<usize>) -> bool {
    let addr = ptr as usize;
    if stack.contains(&addr) {
        return true;
    }
    stack.push(addr);

    let arr = crate::array::clean_arr_ptr(ptr as *const crate::ArrayHeader);
    if arr.is_null() {
        stack.pop();
        return false;
    }
    // Own elements only, and no slot past a sparse Array's store.
    let mut found = false;
    crate::array::array_for_each_own_element(arr, |_, value| {
        let bits = value.to_bits();
        found = bits != crate::value::TAG_UNDEFINED
            && !crate::json::is_closure_value(bits)
            && util_format_json_value_has_cycle(value, stack);
        !found
    });

    stack.pop();
    found
}

unsafe fn util_format_json_object_has_cycle(ptr: *const u8, stack: &mut Vec<usize>) -> bool {
    let addr = ptr as usize;
    if stack.contains(&addr) {
        return true;
    }
    stack.push(addr);

    let obj = ptr as *const crate::ObjectHeader;
    let keys_arr_view = crate::object::object_keys(obj);
    let keys_arr = keys_arr_view.arr();
    let found = if keys_arr.is_null() {
        false
    } else {
        let keys_len = keys_arr_view.count();
        // A1_UNPROVEN: record-first: no proof of the object form at this slot read (kind-A/B question for S0f).
        let fields_ptr =
            crate::meta_slots_of!(crate::meta_obj_runtime_born!(ptr as *mut _)) as *const f64;
        let alloc_limit = crate::object::object_inline_capacity(obj);
        (0..keys_len).any(|f| {
            let f = keys_arr_view.storage_slot(f);
            let bits = if f < alloc_limit {
                (*fields_ptr.add(f as usize)).to_bits()
            } else {
                crate::object::js_object_get_field(obj, f).bits()
            };
            bits != crate::value::TAG_UNDEFINED
                && !crate::json::is_closure_value(bits)
                && util_format_json_value_has_cycle(f64::from_bits(bits), stack)
        })
    };

    stack.pop();
    found
}

/// Render a `%o`/`%O` argument the way `util.inspect` does at the top
/// level: a primitive string is **quoted** (`'hello'`), matching
/// `js_util_inspect`. `format_jsvalue` alone leaves a top-level string
/// unquoted (the `console.log(str)` bare-string behavior), so calling it
/// directly for `%o`/`%O` diverged from Node, which routes the value
/// through `util.inspect` (strings quoted at every depth).
/// Node's `%s` rule for objects (`lib/internal/util/inspect.js`): a value that
/// is not an object goes through `String(value)`, and an object does too —
/// *unless* its `toString` is a built-in one, in which case node INSPECTS it
/// with `{ depth: 0 }`. `hasBuiltInToString` is the check node uses; the
/// practical reading is "an object with no USER-defined `toString` inspects",
/// which is why `util.format("%s", [1, , 3])` is `[ 1, <1 empty item>, 3 ]` and
/// not `1,,3` (#9463).
///
/// Perry's object model has no discoverable `Object.prototype.toString`
/// (documented in `js_jsvalue_to_string`), so "the name resolves to a callable
/// through the prototype chain" IS "user-defined" here — an object literal's
/// own `toString`, or one declared on a user class's prototype. Arrays, Maps
/// and Sets carry no reachable `toString` in this model and always inspect.
///
/// Deliberately NOT included, each a separate pre-existing divergence: a Date
/// (node inspects to the ISO form, perry keeps the `toString` calendar form),
/// an Error (node's `%s` prints the stack) and a class ref (#9468 /
/// `value/to_string.rs:1042`). Those are not `GC_TYPE_OBJECT` and keep the
/// `String()` route.
unsafe fn util_format_s_inspects(val: f64) -> bool {
    let jv = crate::value::JSValue::from_bits(val.to_bits());
    if jv.is_handle() {
        return super::native_object::percent_s_inspects(val);
    }
    if !jv.is_pointer() {
        return false;
    }
    let addr = jv.as_pointer::<u8>() as usize;
    if crate::value::addr_class::is_handle_band(addr)
        || crate::symbol::is_registered_symbol(addr)
        || crate::buffer::is_registered_buffer(addr)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some()
    {
        return false;
    }
    // `try_read_gc_header` is the audited classifier: it rejects the handle
    // bands and anything that is not a real managed header, so no hand-rolled
    // address floor is needed (and the addr-class ratchet forbids one).
    let Some(header) = crate::value::addr_class::try_read_gc_header(addr) else {
        return false;
    };
    match header.obj_type {
        crate::gc_array_type_pat!() | crate::gc::GC_TYPE_MAP | crate::gc::GC_TYPE_SET => true,
        crate::gc_object_type_pat!() => !object_has_a_user_to_string(val),
        _ => false,
    }
}

/// `Get(value, "toString")` without invoking it, then node's
/// `hasBuiltInToString` question: is what came back a USER function, or a
/// built-in?
///
/// "Resolves to a callable" is NOT the discriminator, which is the trap here:
/// perry installs `Object.prototype.toString` as a real, discoverable closure
/// (`install_proto_method`), so EVERY ordinary object resolves one and a
/// callable test alone answers "user-defined" for `{ a: 1 }`. The
/// discriminator is WHICH closure — comparing the resolved `func_ptr` against
/// the built-in thunk is exactly node's built-in test, and it stays right for
/// `obj.toString = Object.prototype.toString`, which node also inspects.
///
/// The lookup walks the prototype chain, so a user class's `toString` counts
/// (`String(new WithToString())` resolves through this same helper today).
/// Rooted across the key allocation: `js_string_from_bytes` can collect and
/// move the receiver.
unsafe fn object_has_a_user_to_string(val: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(val);
    let key = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
    let obj = (receiver.get_nanbox_f64().to_bits() & crate::value::POINTER_MASK)
        as *const crate::object::ObjectHeader;
    let method = crate::object::js_object_get_field_by_name_f64(obj, key);
    let bits = method.to_bits();
    if (bits & 0xFFFF_0000_0000_0000) != crate::value::POINTER_TAG {
        return false;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(addr) {
        return false;
    }
    let closure = addr as *const crate::closure::ClosureHeader;
    if (*closure).code() == crate::object::object_prototype_to_string_thunk as *const u8 {
        return false;
    }
    // A primitive wrapper finds its own built-in, such as `String.prototype.toString`.
    !(crate::object::builtin_proto::is_builtin_method(method)
        && super::boxed_primitives::boxed_primitive_payload(receiver.get_nanbox_f64()).is_some())
}

fn inspect_format_arg(val: f64) -> String {
    let jv = crate::value::JSValue::from_bits(val.to_bits());
    if jv.is_any_string() {
        let s = jsvalue_string_content(val).unwrap_or_default();
        styled(super::array_layout::quote_inspect_string(&s), "string")
    } else {
        format_jsvalue(val, 0)
    }
}

/// A `console.table` cell: `value` inspected with Node's options for one, at
/// depth 0, or one level past the cap when `collapse`, where only its inspect
/// hook or its name shows.
pub(crate) fn inspect_table_cell(value: f64, collapse: bool) -> String {
    let _settings = InspectSettingsGuard::new(InspectSettings {
        depth: 0,
        max_array_length: Some(3),
        break_length: InspectSettings::ONE_LINE,
        ..InspectSettings::DEFAULT
    });
    if collapse {
        let _run = super::circular::InspectRun::begin(value);
        format_jsvalue(value, 1)
    } else {
        inspect_format_arg(value)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_util_format(arr_ptr: *const crate::array::ArrayHeader) -> f64 {
    use crate::value::JSValue;
    // Helper: produce a NaN-boxed string from a Rust `&str`.
    fn boxed_string(s: &str) -> f64 {
        let ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
        f64::from_bits(JSValue::string_ptr(ptr).bits())
    }
    // Helper: turn any JS value into its `String(value)` coercion using
    // Perry's existing helper (covers strings, numbers, null/undefined,
    // objects via their .toString protocol).
    unsafe fn jsvalue_as_owned_string(val: f64) -> String {
        let s_ptr = crate::value::js_jsvalue_to_string(val);
        if s_ptr.is_null() {
            return String::new();
        }
        let len = (*s_ptr).byte_len as usize;
        let data = (s_ptr as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
        let bs = std::slice::from_raw_parts(data, len);
        std::str::from_utf8(bs).unwrap_or("").to_string()
    }
    // Node's `%d` is `Number(value)`, `%i` is `parseInt(value)` and `%f` is
    // `parseFloat(value)`; a Symbol formats as `NaN` for all three.
    fn util_number_placeholder_coerce(val: f64, spec: u8) -> f64 {
        if unsafe { crate::symbol::js_is_symbol(val) } != 0 {
            return f64::NAN;
        }
        match spec {
            b'd' => crate::builtins::js_number_from_value(val),
            b'i' => crate::builtins::js_parse_int_value(val, 0.0),
            _ => crate::builtins::js_parse_float(crate::builtins::js_string_coerce(val)),
        }
    }
    if arr_ptr.is_null() {
        return boxed_string("");
    }
    unsafe {
        let length = (*arr_ptr).length as usize;
        // A placeholder conversion can run user code that moves the argument
        // array, so every read goes through the rooted handle.
        let scope = crate::gc::RuntimeHandleScope::new();
        let args = scope.root_raw_const_ptr(arr_ptr);
        let arg = |i: usize| -> f64 {
            args.with_const_ptr::<crate::array::ArrayHeader, _>(|header| {
                *(crate::array::array_elements_ptr(header) as *const f64).add(i)
            })
        };

        // No format string → empty result. Node returns "" for
        // `util.format()`.
        if length == 0 {
            return boxed_string("");
        }

        // If arg[0] isn't a string, fall back to space-joining every
        // arg with `format_jsvalue` (matches Node's non-string-first
        // util.format codepath).
        let first = arg(0);
        let first_jv = JSValue::from_bits(first.to_bits());
        if !first_jv.is_any_string() {
            let mut parts: Vec<String> = Vec::with_capacity(length);
            for i in 0..length {
                parts.push(format_jsvalue(arg(i), 0));
            }
            return boxed_string(&parts.join(" "));
        }

        // Materialize the format string. Short strings live inline in
        // the NaN-box (top bits set), long strings live in a
        // StringHeader. The unified helper handles both.
        let fmt = jsvalue_as_owned_string(first);
        if length == 1 {
            return boxed_string(&fmt);
        }

        let mut out = String::with_capacity(fmt.len());
        let mut arg_idx: usize = 1;
        let bytes = fmt.as_bytes();
        let mut i = 0;
        // Issue #1275: emit literal-text segments as UTF-8 `&str` slices
        // so multi-byte codepoints (e.g. "…", "é", "中") survive the format
        // pass. The previous `out.push(byte as char)` cast each UTF-8 byte
        // to a Latin-1 codepoint and produced mojibake on the terminal.
        let mut seg_start = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            // Every specifier is ASCII; a `%` before any other character is
            // text, and the segments are cut at character boundaries only.
            if b != b'%' || !bytes.get(i + 1).is_some_and(u8::is_ascii) {
                i += 1;
                continue;
            }
            // Flush the literal text accumulated since the last % handled.
            if seg_start < i {
                out.push_str(&fmt[seg_start..i]);
            }
            // Advance the literal-segment cursor past the %spec; the
            // various branches below all consume exactly 2 bytes via
            // `i += 2`, so this stays in sync regardless of which arm runs.
            seg_start = i + 2;
            let spec = bytes[i + 1];
            // `%%` → literal `%` (no arg consumed).
            if spec == b'%' {
                out.push('%');
                i += 2;
                continue;
            }
            // Out of args: leave the placeholder untouched (Node does
            // the same — `util.format("%s %s", "x")` prints `"x %s"`).
            if arg_idx >= length {
                out.push('%');
                out.push(spec as char);
                i += 2;
                continue;
            }
            let val = arg(arg_idx);
            arg_idx += 1;
            let jv = JSValue::from_bits(val.to_bits());
            match spec {
                b's' => {
                    if jv.is_bigint() {
                        out.push_str(&format_bigint_literal(val));
                    } else if jv.is_number() {
                        out.push_str(&format_util_number(jv.as_number()));
                    } else if util_format_s_inspects(val) {
                        // Node: `inspect(value, { …opts, depth: 0,
                        // colors: false, compact: 3 })` — note depth 0, so a
                        // nested object collapses to `[Object]` (#9463).
                        let _settings = InspectSettingsGuard::with_options(
                            InspectSettings {
                                depth: 0,
                                colors: false,
                                ..inspect_settings()
                            },
                            overlay_user_options(&[
                                ("depth", 0.0),
                                ("colors", boolean(false)),
                                ("compact", 3.0),
                            ]),
                        );
                        // Read again: the options can allocate and collect.
                        out.push_str(&format_jsvalue(arg(arg_idx - 1), 0));
                    } else {
                        out.push_str(&jsvalue_as_owned_string(val));
                    }
                }
                b'd' => {
                    // Node's `%d` uses Number(value), except BigInt keeps the
                    // literal `n` suffix.
                    if jv.is_bigint() {
                        out.push_str(&format_bigint_literal(val));
                    } else {
                        let f = util_number_placeholder_coerce(val, b'd');
                        out.push_str(&format_util_number(f));
                    }
                }
                b'i' => {
                    // Node preserves the BigInt `n` suffix for `%i`
                    // (e.g. `util.format("%i", 5n)` → `"5n"`).
                    if jv.is_bigint() {
                        out.push_str(&format_bigint_literal(val));
                    } else {
                        let f = util_number_placeholder_coerce(val, b'i');
                        if f.is_nan() {
                            out.push_str("NaN");
                        } else {
                            let t = f.trunc();
                            if t == 0.0 && f.is_sign_negative() {
                                out.push_str("-0");
                            } else {
                                // Integer-truncated, matching Node. Format the
                                // whole value shortest-round-trip so large
                                // magnitudes (`%d` of `2**58`) print V8's
                                // `…740`, not the exact `…744` (#6127).
                                out.push_str(&super::format_integral_f64(t));
                            }
                        }
                    }
                }
                b'f' => {
                    // Node coerces BigInt lossily to Number for `%f`
                    // (`util.format("%f", 5n)` → `"5"`), dropping the `n`.
                    if jv.is_bigint() {
                        let ptr = jv.as_bigint_ptr();
                        let f = if ptr.is_null() {
                            f64::NAN
                        } else {
                            crate::bigint_hooks::js_bigint_to_f64(ptr)
                        };
                        if f.is_nan() {
                            out.push_str("NaN");
                        } else {
                            out.push_str(&format_finite_number_js(f));
                        }
                    } else {
                        let f = util_number_placeholder_coerce(val, b'f');
                        if f.is_nan() {
                            out.push_str("NaN");
                        } else {
                            out.push_str(&format_finite_number_js(f));
                        }
                    }
                }
                b'j' => {
                    let formatted = crate::feature_hooks::JSON_FORMAT_ARG
                        .get()
                        .map_or_else(|| "undefined".to_owned(), |format| format(val));
                    out.push_str(&formatted);
                }
                b'o' => {
                    // Node's `%o` overlays util.inspect options with
                    // showHidden/showProxy and depth: 4.
                    let _settings = InspectSettingsGuard::with_options(
                        InspectSettings {
                            depth: 4,
                            show_hidden: true,
                            show_proxy: true,
                            ..inspect_settings()
                        },
                        overlay_user_options(&[
                            ("showHidden", boolean(true)),
                            ("showProxy", boolean(true)),
                            ("depth", 4.0),
                        ]),
                    );
                    out.push_str(&inspect_format_arg(arg(arg_idx - 1)));
                }
                b'O' => {
                    // `%O` keeps the default depth cap (2) — matching
                    // Node's `util.inspect` default options.
                    out.push_str(&inspect_format_arg(val));
                }
                b'c' => {
                    // Browser/Node console style marker. Consume the CSS
                    // argument but do not emit ANSI styling in the
                    // NO_COLOR parity environment.
                }
                _ => {
                    // Unknown specifier: leave verbatim, don't consume
                    // the arg (Node 22+ behavior — older Node consumed
                    // it; modern behavior is what libraries write
                    // against).
                    out.push('%');
                    out.push(spec as char);
                    arg_idx -= 1;
                }
            }
            i += 2;
        }
        // Flush the trailing literal segment (everything after the last %spec
        // or the entire string if no specifier was found).
        if seg_start < bytes.len() {
            out.push_str(&fmt[seg_start..]);
        }

        // Append any remaining args separated by spaces, again matching
        // Node: `util.format("hi", "x", "y")` → `"hi x y"`.
        while arg_idx < length {
            out.push(' ');
            out.push_str(&format_jsvalue(arg(arg_idx), 0));
            arg_idx += 1;
        }

        boxed_string(&out)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_util_format_with_options(
    options: f64,
    arr_ptr: *const crate::array::ArrayHeader,
) -> f64 {
    let max_depth =
        unsafe { crate::builtins::console::decode_dir_depth_option(options) }.unwrap_or(2);
    let show_hidden =
        unsafe { crate::builtins::console::decode_dir_bool_option(options, "showHidden") }
            .unwrap_or(false);
    let show_proxy =
        unsafe { crate::builtins::console::decode_dir_bool_option(options, "showProxy") }
            .unwrap_or(false);
    let custom_inspect =
        unsafe { crate::builtins::console::decode_dir_bool_option(options, "customInspect") }
            .unwrap_or(true);
    let getters = unsafe { crate::builtins::console::decode_dir_option(options, "getters") }
        .map_or(Getters::None, Getters::from_option);
    let sorted = unsafe { crate::builtins::console::decode_dir_bool_option(options, "sorted") }
        .unwrap_or(false);
    let compact = unsafe { crate::builtins::console::decode_dir_bool_option(options, "compact") }
        .unwrap_or(true);
    let colors = unsafe { crate::builtins::console::decode_dir_bool_option(options, "colors") }
        .unwrap_or(false);
    let settings = InspectSettings {
        depth: max_depth,
        colors,
        show_hidden,
        show_proxy,
        custom_inspect,
        getters,
        sorted,
        compact,
        ..InspectSettings::DEFAULT
    };
    let _settings = InspectSettingsGuard::with_options(settings, options);
    js_util_format(arr_ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_util_inspect(value: f64, options: f64) -> f64 {
    let default_options = crate::object::util_inspect_default_options_value();
    let max_depth = unsafe { crate::builtins::console::decode_dir_depth_option(options) }
        .or_else(|| unsafe { crate::builtins::console::decode_dir_depth_option(default_options) })
        .unwrap_or(2);
    let show_hidden = inspect_bool_option(options, default_options, "showHidden").unwrap_or(false);
    let show_proxy = inspect_bool_option(options, default_options, "showProxy").unwrap_or(false);
    // `util.inspect` defaults to `customInspect: true`; an explicit
    // `{ customInspect: false }` opts out and surfaces the hook as a
    // symbol property. Refs #1201.
    let custom_inspect =
        inspect_bool_option(options, default_options, "customInspect").unwrap_or(true);
    let getters = unsafe { crate::builtins::console::decode_dir_option(options, "getters") }
        .or_else(|| unsafe {
            crate::builtins::console::decode_dir_option(default_options, "getters")
        })
        .map_or(Getters::None, Getters::from_option);
    let sorted = inspect_bool_option(options, default_options, "sorted").unwrap_or(false);
    let compact = inspect_bool_option(options, default_options, "compact").unwrap_or(true);
    let colors = inspect_bool_option(options, default_options, "colors").unwrap_or(false);
    let settings = InspectSettings {
        depth: max_depth,
        colors,
        show_hidden,
        show_proxy,
        custom_inspect,
        getters,
        sorted,
        compact,
        ..InspectSettings::DEFAULT
    };
    let _settings = InspectSettingsGuard::with_options(settings, options);
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    let out = if jv.is_any_string() {
        let s = jsvalue_string_content(value).unwrap_or_default();
        styled(super::array_layout::quote_inspect_string(&s), "string")
    } else {
        format_jsvalue(value, 0)
    };
    let ptr = crate::string::js_string_from_bytes(out.as_ptr(), out.len() as u32);
    f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
}

fn inspect_bool_option(options: f64, default_options: f64, name: &str) -> Option<bool> {
    unsafe { crate::builtins::console::decode_dir_bool_option(options, name) }.or_else(|| unsafe {
        crate::builtins::console::decode_dir_bool_option(default_options, name)
    })
}

#[cfg(test)]
mod s_placeholder_policy_tests {
    use super::*;

    fn boxed(ptr: *mut crate::object::ObjectHeader) -> f64 {
        crate::value::js_nanbox_pointer(ptr as i64)
    }

    /// Every placeholder reads its argument through the rooted array handle.
    #[test]
    fn placeholders_read_each_argument_in_order() {
        let _global = crate::gc::global_side_table_test_lock();
        {
            let fmt = crate::string::js_string_from_bytes(b"%d-%s".as_ptr(), 5);
            let x = crate::string::js_string_from_bytes(b"x".as_ptr(), 1);
            let args = crate::array::js_array_alloc(3);
            let args =
                crate::array::js_array_push_f64(args, crate::value::js_nanbox_string(fmt as i64));
            let args = crate::array::js_array_push_f64(args, 3.0);
            let args =
                crate::array::js_array_push_f64(args, crate::value::js_nanbox_string(x as i64));
            let out = js_util_format(args);
            assert_eq!(
                crate::builtins::formatting::jsvalue_string_content(out).as_deref(),
                Some("3-x")
            );
        }
    }

    /// A `%` before a character that is no specifier is text and takes no
    /// argument, a character of several bytes included.
    #[test]
    fn a_percent_sign_before_a_wide_character_is_text() {
        let _global = crate::gc::global_side_table_test_lock();
        for (format, want) in [
            ("100%日圓", "100%日圓 1"),
            ("%é", "%é 1"),
            ("%😀 %d", "%😀 1"),
            ("%d%日", "1%日"),
            ("%%日", "%日 1"),
        ] {
            let text = crate::string::js_string_from_bytes(format.as_ptr(), format.len() as u32);
            let args = crate::array::js_array_alloc(2);
            let args =
                crate::array::js_array_push_f64(args, crate::value::js_nanbox_string(text as i64));
            let out = js_util_format(crate::array::js_array_push_f64(args, 1.0));
            assert_eq!(
                crate::builtins::formatting::jsvalue_string_content(out).as_deref(),
                Some(want)
            );
        }
    }

    /// #9463: which values `%s` inspects instead of `String()`-coercing.
    #[test]
    fn only_objects_without_a_user_to_string_inspect() {
        let _global = crate::gc::global_side_table_test_lock();
        unsafe {
            // Primitives never inspect.
            assert!(!util_format_s_inspects(42.0));
            assert!(!util_format_s_inspects(f64::from_bits(
                crate::value::TAG_UNDEFINED
            )));
            assert!(!util_format_s_inspects(f64::from_bits(
                crate::value::TAG_NULL
            )));

            let array = crate::array::js_array_alloc(2);
            let array = crate::array::js_array_push_f64(array, 1.0);
            assert!(util_format_s_inspects(crate::value::js_nanbox_pointer(
                array as i64
            )));

            let map = crate::map::js_map_alloc(2);
            crate::map::js_map_set(map, 1.0, 2.0);
            assert!(util_format_s_inspects(crate::value::js_nanbox_pointer(
                map as i64
            )));

            let set = crate::set::js_set_alloc(2);
            crate::set::js_set_add(set, 1.0);
            assert!(util_format_s_inspects(crate::value::js_nanbox_pointer(
                set as i64
            )));

            // A plain object's `toString` resolves to the built-in
            // `Object.prototype.toString` closure, which is what makes the
            // "resolves to a callable" test wrong — node inspects this.
            let plain = crate::object::js_object_alloc(0, 1);
            let key = crate::string::js_string_from_bytes(b"a".as_ptr(), 1);
            crate::object::js_object_set_field_by_name(plain, key, 1.0);
            assert!(
                util_format_s_inspects(boxed(plain)),
                "a plain object must inspect"
            );

            // …and an OWN `toString` closure flips it back to `String(value)`.
            // This is the pair that fails if the built-in thunk comparison is
            // replaced by a bare callable test in either direction.
            let custom = crate::object::js_object_alloc(0, 1);
            let to_string_key = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
            let user_fn = crate::closure::js_closure_alloc(
                crate::fn_info!(crate::object::object_prototype_value_of_thunk, 0),
                0,
            );
            crate::object::js_object_set_field_by_name(
                custom,
                to_string_key,
                crate::value::js_nanbox_pointer(user_fn as i64),
            );
            assert!(
                !util_format_s_inspects(boxed(custom)),
                "an own non-builtin `toString` must keep String(value)"
            );
        }
    }
}

/// Only the JSON installer names the serializer and its cycle preflight.
pub(crate) fn install_json_format() {
    crate::feature_hooks::JSON_FORMAT_ARG.set(format_json_arg);
}

unsafe fn format_json_arg(value: f64) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    if util_format_json_arg_has_cycle(value.get_nanbox_f64()) {
        return "[Circular]".to_owned();
    }
    let string = crate::json::js_json_stringify(value.get_nanbox_f64(), 0);
    if string.is_null() {
        return "undefined".to_owned();
    }
    let len = (*string).byte_len as usize;
    let bytes = std::slice::from_raw_parts(
        (string as *const u8).add(std::mem::size_of::<crate::string::StringHeader>()),
        len,
    );
    std::str::from_utf8(bytes).unwrap_or("").to_owned()
}
