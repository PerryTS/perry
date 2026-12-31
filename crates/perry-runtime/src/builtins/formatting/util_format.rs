//! `util.format` / `util.formatWithOptions` / `util.inspect` family —
//! the printf-style formatter entry points and `%j`'s serialization. Split out of
//! `formatting.rs` to keep that file under the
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
/// Deliberately NOT included, each a separate pre-existing divergence:
/// an Error (node's `%s` prints the stack) and a class ref (#9468 /
/// `value/to_string.rs:1042`). Those are not `GC_TYPE_OBJECT` and keep the
/// `String()` route.
unsafe fn util_format_s_inspects(val: f64) -> bool {
    let jv = crate::value::JSValue::from_bits(val.to_bits());
    if super::is_key(val) {
        return true;
    }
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
        _ => crate::date::is_date_cell_addr(addr) && !date_has_a_user_conversion(val),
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

/// Whether the program gave `date`, or a class it is an instance of, its own
/// `toString` or `[Symbol.toPrimitive]`.
unsafe fn date_has_a_user_conversion(date: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let date = scope.root_nanbox_f64(date);
    let is_user_function = |method: f64| {
        !crate::closure::extract_closure_ptr(method).is_null()
            && !crate::builtin_write_guard::is_builtin_function(method)
    };
    let name = crate::string::js_string_from_bytes(b"toString".as_ptr(), 8);
    let name = f64::from_bits(crate::value::JSValue::string_ptr(name).bits());
    if crate::value::js_is_truthy(crate::object::js_object_has_own(
        date.get_nanbox_f64(),
        name,
    )) != 0
        || is_user_function(crate::value::js_get_property(
            date.get_nanbox_f64(),
            b"toString".as_ptr() as i64,
            8,
        ))
    {
        return true;
    }
    // The layout knows a method that the class declares, the symbol read does not.
    let hint = crate::symbol::well_known_symbol("toPrimitive");
    let declared = crate::object::field_get_set::runtime_read_site::layout_data(
        date.get_nanbox_f64(),
        crate::object::field_get_set::runtime_read_site::Key::Symbol(hint as usize),
    );
    is_user_function(declared.unwrap_or_else(|| {
        crate::symbol::js_object_get_symbol_property(
            date.get_nanbox_f64(),
            crate::value::js_nanbox_pointer(hint as i64),
        )
    }))
}

fn inspect_format_arg(val: f64) -> String {
    if crate::validators::is_string(val) {
        let s = super::jsvalue_string_wtf8(val).unwrap_or_default();
        super::array_layout::inspect_text(&s)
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
        max_array_length: Some(3.0),
        max_string_length: Some(10_000.0),
        break_length: Some(f64::INFINITY),
        ..InspectSettings::DEFAULT
    });
    if collapse {
        let _run = super::circular::InspectRun::begin(value);
        format_jsvalue(value, 1)
    } else {
        inspect_format_arg(value)
    }
}

/// Expand the specifiers of `fmt`. `placeholder(spec, i, out)` writes argument
/// `i` as `spec` asks and answers `false`, having written nothing, for a letter
/// that is no specifier. Returns the text and the first argument not used.
///
/// Literal text is copied as UTF-8 slices, so a multi-byte character survives.
pub(super) fn scan_format(
    fmt: &str,
    length: usize,
    mut placeholder: impl FnMut(u8, usize, &mut String) -> bool,
) -> (String, usize) {
    let mut out = String::with_capacity(fmt.len());
    let mut arg_idx = 1;
    let bytes = fmt.as_bytes();
    let mut i = 0;
    let mut seg_start = 0;
    while i < bytes.len() {
        // Every specifier is ASCII; a `%` before any other character is text,
        // and the segments are cut at character boundaries only.
        if bytes[i] != b'%' || !bytes.get(i + 1).is_some_and(u8::is_ascii) {
            i += 1;
            continue;
        }
        out.push_str(&fmt[seg_start..i]);
        let spec = bytes[i + 1];
        i += 2;
        seg_start = i;
        if spec == b'%' {
            out.push('%');
        } else if arg_idx < length && placeholder(spec, arg_idx, &mut out) {
            arg_idx += 1;
        } else {
            // No argument is left, or the letter is no specifier: the text
            // stays, and Node consumes no argument for it.
            out.push('%');
            out.push(spec as char);
        }
    }
    out.push_str(&fmt[seg_start..]);
    (out, arg_idx)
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
        crate::util_usv::printable_text(bs).into_owned()
    }
    // Node's `%d` is `Number(value)`, `%i` is `parseInt(value)` and `%f` is
    // `parseFloat(value)`; a Symbol formats as `NaN` for all three.
    fn util_number_placeholder_coerce(val: f64, spec: u8) -> f64 {
        if unsafe { crate::symbol::js_is_symbol(val) } != 0 || super::is_key(val) {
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
        if !crate::validators::is_string(first) {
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

        let (mut out, mut arg_idx) = scan_format(&fmt, length, |spec, arg_idx, out| {
            let val = arg(arg_idx);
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
                                compact: true,
                                is_compact_true: false,
                                ..inspect_settings()
                            },
                            overlay_user_options(&[
                                ("depth", 0.0),
                                ("colors", boolean(false)),
                                ("compact", 3.0),
                            ]),
                        );
                        // Read again: the options can allocate and collect.
                        out.push_str(&format_jsvalue(arg(arg_idx), 0));
                    } else {
                        // Read again: the question above can run a getter.
                        out.push_str(&jsvalue_as_owned_string(arg(arg_idx)));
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
                    out.push_str(&inspect_format_arg(arg(arg_idx)));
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
                _ => return false,
            }
            true
        });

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
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_raw_const_ptr(arr_ptr);
    let options = scope.root_nanbox_f64(super::settled_options(options));
    // The first use of the defaults allocates them.
    let default_options = crate::object::util_inspect_default_options_value();
    let options = options.get_nanbox_f64();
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
    let sorted = unsafe { crate::builtins::console::decode_dir_option(options, "sorted") }
        .map_or(Sorted::No, Sorted::from_option);
    let compact = inspect_bool_option(options, default_options, "compact").unwrap_or(true);
    let colors = unsafe { crate::builtins::console::decode_dir_bool_option(options, "colors") }
        .unwrap_or(false);
    let settings = InspectSettings {
        max_array_length: max_array_length_option(options),
        max_string_length: max_string_length_option(options),
        break_length: break_length_option(options),
        depth: max_depth,
        colors,
        show_hidden,
        show_proxy,
        custom_inspect,
        getters,
        sorted,
        compact,
        is_compact_true: super::settings::is_compact_true(&[options, default_options]),
    };
    // Node takes no comparison function from the defaults here.
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let options = super::sorting::options_to_keep(sorted, options, undefined);
    let _settings = InspectSettingsGuard::with_options(settings, options);
    args.with_const_ptr(js_util_format)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_util_inspect(value: f64, options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let options = scope.root_nanbox_f64(options);
    // The first use of the defaults allocates them.
    let defaults = scope.root_nanbox_f64(crate::object::util_inspect_default_options_value());
    if super::hook_arguments::is_unsettled(options.get_nanbox_f64()) {
        // As Node, which reads the defaults before a getter can change them.
        let copy = super::hook_arguments::copy_with(defaults.get_nanbox_f64(), &[]);
        defaults.set_nanbox_f64(copy);
        options.set_nanbox_f64(super::settled_options(options.get_nanbox_f64()));
    }
    let (options, default_options) = (options.get_nanbox_f64(), defaults.get_nanbox_f64());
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
    let sorted = unsafe { crate::builtins::console::decode_dir_option(options, "sorted") }
        .or_else(|| unsafe {
            crate::builtins::console::decode_dir_option(default_options, "sorted")
        })
        .map_or(Sorted::No, Sorted::from_option);
    let compact = inspect_bool_option(options, default_options, "compact").unwrap_or(true);
    let colors = inspect_bool_option(options, default_options, "colors").unwrap_or(false);
    let settings = InspectSettings {
        max_array_length: max_array_length_option(options)
            .or_else(|| max_array_length_option(default_options)),
        max_string_length: max_string_length_option(options)
            .or_else(|| max_string_length_option(default_options)),
        break_length: break_length_option(options).or_else(|| break_length_option(default_options)),
        depth: max_depth,
        colors,
        show_hidden,
        show_proxy,
        custom_inspect,
        getters,
        sorted,
        compact,
        is_compact_true: super::settings::is_compact_true(&[options, default_options]),
    };
    let options = super::sorting::options_to_keep(sorted, options, default_options);
    let _settings = InspectSettingsGuard::with_options(settings, options);
    let value = value.get_nanbox_f64();
    let out = if crate::validators::is_string(value) {
        let s = super::jsvalue_string_wtf8(value).unwrap_or_default();
        super::array_layout::inspect_text(&s)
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

/// Only the JSON installer names the serializer.
pub(crate) fn install_json_format() {
    crate::feature_hooks::JSON_FORMAT_ARG.set(format_json_arg);
}

/// The first line of the message `JSON.stringify` throws on a cycle.
const CIRCULAR_ERROR_MESSAGE: &[u8] = b"Converting circular structure to JSON";

/// `%j`, node's `tryStringify` (lib/internal/util/inspect.js): the text of
/// `JSON.stringify( value )`, so `toJSON`, getters and Proxy traps answer as
/// they do there; the circular-structure TypeError gives `[Circular]`, every
/// other throw goes on to the caller.
unsafe fn format_json_arg(value: f64) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let no = f64::from_bits(crate::value::TAG_UNDEFINED);
    let json =
        match crate::exception::catch_thrown(|| crate::json::js_json_stringify_full(value, no, no))
        {
            Ok(json) => f64::from_bits(json as u64),
            Err(caught) => {
                let caught = caught.root(&scope);
                if is_circular_error(&caught) {
                    return "[Circular]".to_owned();
                }
                crate::exception::rethrow_caught(caught.caught());
            }
        };
    // `undefined`: an undefined, a function, a Symbol, or a `toJSON` that
    // returns one of them.
    crate::string::with_string_value_bytes(json, |bytes| {
        std::str::from_utf8(bytes).unwrap_or("").to_owned()
    })
    .unwrap_or_else(|| "undefined".to_owned())
}

/// `err.name === 'TypeError' && firstErrorLine(err) === CIRCULAR_ERROR_MESSAGE`:
/// two ordinary reads of whatever was thrown (a nullish one throws there).
unsafe fn is_circular_error(caught: &crate::exception::RootedCaught<'_>) -> bool {
    let thrown = JSValue::from_bits(caught.value().to_bits());
    let name = crate::string::intern_ascii_literal(b"name");
    if thrown.is_null() || thrown.is_undefined() {
        crate::object::property_ops::put_value::throw_nullish_base_access(
            thrown.bits(),
            crate::value::js_nanbox_string(name as i64),
            false,
        );
    }
    if !thrown.is_reference() || crate::symbol::js_is_symbol(caught.value()) != 0 {
        return false;
    }
    let name = crate::object::native_get::get_by_canonical_key(caught.value(), name);
    if !crate::string::js_string_key_matches_bytes(JSValue::from_bits(name.to_bits()), b"TypeError")
    {
        return false;
    }
    let message = crate::string::intern_ascii_literal(b"message");
    let message = crate::object::native_get::get_by_canonical_key(caught.value(), message);
    crate::string::with_string_value_bytes(message, |bytes| {
        bytes.split(|&b| b == b'\n').next() == Some(CIRCULAR_ERROR_MESSAGE)
    })
    .unwrap_or(false)
}

#[cfg(test)]
#[path = "percent_j_tests.rs"]
mod percent_j_tests;
