//! What Node hands a `[util.inspect.custom](depth, options, inspect)` hook
//! (lib/internal/util/inspect.js `formatValue`, `getUserOptions`).

use super::settings::{
    Getters, InspectSettingsGuard, Sorted, break_length, break_length_option, inspect_settings,
    max_array_length, max_array_length_option, max_string_length, max_string_length_option,
    user_options,
};
use crate::closure::{ClosureHeader, JsThis, js_closure_alloc, js_closure_get_capture_ptr};
use crate::gc::RuntimeHandleScope;
use crate::object::ObjectHeader;
use crate::value::{JSValue, js_is_truthy, js_nanbox_get_pointer, js_nanbox_pointer};
use crate::value::{TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED};

pub(super) fn boolean(value: bool) -> f64 {
    f64::from_bits(if value { TAG_TRUE } else { TAG_FALSE })
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn get(object: f64, name: &str) -> f64 {
    // SAFETY: a property read by a live name on a live value.
    unsafe { crate::value::js_get_property(object, name.as_ptr() as i64, name.len() as i64) }
}

fn set(object: &crate::gc::RuntimeHandle<'_>, name: &str, value: f64) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let object = js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut ObjectHeader;
    crate::object::js_object_set_field_by_name(object, key, value.get_nanbox_f64());
}

fn new_object() -> f64 {
    js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64)
}

/// `{ ...options, ...forced }`, or undefined when the program gave no options.
pub(super) fn overlay_user_options(forced: &[(&str, f64)]) -> f64 {
    let options = user_options();
    if !JSValue::from_bits(options.to_bits()).is_reference() {
        return undefined();
    }
    copy_with(options, forced)
}

/// `{ ...options, ...forced }`.
pub(super) fn copy_with(options: f64, forced: &[(&str, f64)]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let values: Vec<f64> = forced.iter().map(|(_, value)| *value).collect();
    let values = scope.root_nanbox_f64_slice(&values);
    let merged = scope.root_nanbox_f64(new_object());
    if JSValue::from_bits(options.get_nanbox_u64()).is_reference() {
        // SAFETY: both are live values.
        unsafe {
            crate::object::js_object_assign_one(merged.get_nanbox_f64(), options.get_nanbox_f64());
        }
    }
    for ((name, _), value) in forced.iter().zip(&values) {
        set(&merged, name, value.get_nanbox_f64());
    }
    merged.get_nanbox_f64()
}

/// Whether [`settled_options`] has something to copy.
pub(super) fn is_unsettled(options: f64) -> bool {
    let address = js_nanbox_get_pointer(options) as usize;
    let is_object = JSValue::from_bits(options.to_bits()).is_reference()
        // SAFETY: the reader refuses an address that is no cell.
        && unsafe { crate::value::addr_class::try_read_gc_header(address) }
            .is_some_and(|header| crate::gc_type_is_object!(header.obj_type));
    is_object
        && (LENGTH_NAMES
            .iter()
            .any(|name| object_length(options, name).is_some())
            || OPTION_NAMES.into_iter().any(|name| {
                crate::object::get_accessor_descriptor(address, name).is_some()
                    || crate::object::get_property_attrs(address, name)
                        .is_some_and(|attrs| !attrs.enumerable())
            }))
}

fn object_length(options: f64, name: &str) -> Option<f64> {
    // SAFETY: the reader checks the kind of its object.
    unsafe { crate::builtins::console::decode_dir_option(options, name) }
        .filter(|length| JSValue::from_bits(length.to_bits()).is_reference())
}

/// `options` as Node copies them: the enumerable entries, each getter run once
/// in their order, and a length that is an object as its number. Can move every
/// object: root what is used after.
pub(crate) fn settled_options(options: f64) -> f64 {
    if !is_unsettled(options) {
        return options;
    }
    let scope = RuntimeHandleScope::new();
    let settled = scope.root_nanbox_f64(copy_with(options, &[]));
    for name in LENGTH_NAMES {
        if let Some(length) = object_length(settled.get_nanbox_f64(), name) {
            let length = crate::builtins::js_number_coerce(length);
            set(&settled, name, length);
        }
    }
    settled.get_nanbox_f64()
}

const LENGTH_NAMES: [&str; 3] = ["maxArrayLength", "maxStringLength", "breakLength"];

/// The primitive entries of `options`, and `sorted`, which `console.dir` calls.
/// It keeps what else it is given, so a hook must not get another program
/// function or object through it.
pub(crate) fn primitive_options(options: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    if !JSValue::from_bits(options.get_nanbox_u64()).is_reference() {
        return undefined();
    }
    let copy = scope.root_nanbox_f64(new_object());
    for name in OPTION_NAMES {
        let value = get(options.get_nanbox_f64(), name);
        let kind = JSValue::from_bits(value.to_bits());
        if !kind.is_undefined() && (!kind.is_reference() || name == "sorted") {
            set(&copy, name, value);
        }
    }
    copy.get_nanbox_f64()
}

const OPTION_NAMES: [&str; 12] = [
    "showHidden",
    "depth",
    "colors",
    "customInspect",
    "showProxy",
    "maxArrayLength",
    "maxStringLength",
    "breakLength",
    "compact",
    "sorted",
    "getters",
    "numericSeparator",
];

/// Whether the program's options hold an own entry that is no option.
fn has_other_entry(options: f64) -> bool {
    let scope = RuntimeHandleScope::new();
    let keys = scope.root_raw_mut_ptr(crate::object::js_object_keys_value(options));
    let length = keys.with_const_ptr(|keys: *const crate::array::ArrayHeader| {
        crate::array::js_array_length(keys)
    });
    (0..length).any(|index| {
        let key = keys.with_const_ptr(|keys: *const crate::array::ArrayHeader| {
            crate::array::js_array_get_f64(keys, index)
        });
        let key = crate::value::boxed_text::get_string_content(key);
        key != "stylize" && !OPTION_NAMES.contains(&key.as_str())
    })
}

/// The hook's first two arguments at nesting `level`: the remaining depth and
/// the options in force. The options are the defaults, the settings of this
/// inspection, then the program's own entries as it wrote them.
pub(super) fn depth_and_options(level: usize) -> (f64, f64) {
    let scope = RuntimeHandleScope::new();
    let settings = inspect_settings();
    let options = scope.root_nanbox_f64(new_object());
    set(&options, "stylize", undefined());
    let defaults = crate::object::util_inspect_default_options_value();
    // SAFETY: both are live values.
    unsafe { crate::object::js_object_assign_one(options.get_nanbox_f64(), defaults) };
    for (name, value) in [
        ("showHidden", settings.show_hidden),
        ("customInspect", settings.custom_inspect),
        ("showProxy", settings.show_proxy),
    ] {
        set(&options, name, boolean(value));
    }
    // A default that names the mode in force stays as the program wrote it.
    if Getters::from_option(get(options.get_nanbox_f64(), "getters")) != settings.getters {
        set(&options, "getters", settings.getters.to_option());
    }
    if settings.sorted != Sorted::ByFunction {
        set(
            &options,
            "sorted",
            boolean(settings.sorted == Sorted::ByText),
        );
    }
    if settings.depth != isize::MAX {
        set(&options, "depth", settings.depth as f64);
    }
    if !settings.compact {
        set(&options, "compact", boolean(false));
    }
    // A default that names the length in force stays as the program wrote it.
    // One not asked for is the default from before the program could change it.
    let length = max_array_length();
    let default = max_array_length_option(options.get_nanbox_f64());
    if default.map(f64::to_bits) != Some(length.to_bits()) {
        set(&options, "maxArrayLength", length);
    }
    let length = max_string_length();
    let default = max_string_length_option(options.get_nanbox_f64());
    if default.map(f64::to_bits) != Some(length.to_bits()) {
        set(&options, "maxStringLength", length);
    }
    let length = break_length();
    let default = break_length_option(options.get_nanbox_f64());
    if default.map(f64::to_bits) != Some(length.to_bits()) {
        set(&options, "breakLength", length);
    }
    let own = scope.root_nanbox_f64(user_options());
    if JSValue::from_bits(own.get_nanbox_u64()).is_reference() {
        // SAFETY: as above.
        unsafe {
            crate::object::js_object_assign_one(options.get_nanbox_f64(), own.get_nanbox_f64());
        }
    }
    // A length limit of null means none. Node writes that down as Infinity,
    // but copies the program's entries unchanged once one of them is no option.
    let is_null = |object: f64, name| JSValue::from_bits(get(object, name).to_bits()).is_null();
    for name in ["maxArrayLength", "maxStringLength"] {
        if is_null(options.get_nanbox_f64(), name)
            && !(is_null(own.get_nanbox_f64(), name) && has_other_entry(own.get_nanbox_f64()))
        {
            set(&options, name, f64::INFINITY);
        }
    }
    if get(options.get_nanbox_f64(), "stylize").to_bits() == TAG_UNDEFINED {
        let colors = js_is_truthy(get(options.get_nanbox_f64(), "colors")) != 0;
        set(&options, "stylize", stylize_function(colors));
    }
    let depth = get(options.get_nanbox_f64(), "depth");
    let kind = JSValue::from_bits(depth.to_bits());
    let remaining = if kind.is_null() {
        f64::from_bits(TAG_NULL)
    } else if kind.is_number() {
        kind.to_number() - level as f64
    } else {
        settings.depth as f64 - level as f64
    };
    (remaining, options.get_nanbox_f64())
}

fn stylize_function(colors: bool) -> f64 {
    let closure = js_closure_alloc(crate::fn_info!(stylize, 2; with_declared(2)), 1);
    crate::closure::js_closure_set_capture_ptr(closure, 0, i64::from(colors));
    js_nanbox_pointer(closure as i64)
}

/// `stylizeNoColor`, or `stylizeWithColor` when the options ask for colours:
/// `inspect.styles[flavour]` names an entry of `inspect.colors`, or is a
/// function of the text.
extern "C" fn stylize(
    closure: *const ClosureHeader,
    _this: JsThis,
    text: f64,
    flavour: f64,
) -> f64 {
    if js_closure_get_capture_ptr(closure, 0) == 0 {
        return text;
    }
    stylize_with_color(text, flavour)
}

/// [`stylize_with_color`] of what the formatter prints itself.
pub(super) fn stylize_text(text: &str, flavour: &str) -> String {
    let scope = RuntimeHandleScope::new();
    let string = crate::value::boxed_text::create_string_f64;
    let text = scope.root_nanbox_f64(string(text));
    let flavour = string(flavour);
    let _own_settings = InspectSettingsGuard::for_program_code();
    let styled = scope.root_nanbox_f64(stylize_with_color(text.get_nanbox_f64(), flavour));
    let styled = crate::value::js_jsvalue_to_string(styled.get_nanbox_f64());
    crate::value::boxed_text::get_string_content(crate::value::js_nanbox_string(styled as i64))
}

fn stylize_with_color(text: f64, flavour: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let text = scope.root_nanbox_f64(text);
    let flavour = scope.root_nanbox_f64(flavour);
    let entry = |table: f64, key: f64| {
        let scope = RuntimeHandleScope::new();
        let table = scope.root_nanbox_f64(table);
        let key = crate::value::js_jsvalue_to_string(key);
        let table = js_nanbox_get_pointer(table.get_nanbox_f64()) as *const ObjectHeader;
        crate::object::js_object_get_field_by_name_f64(table, key)
    };
    let styles = crate::object::util_inspect_styles();
    let style = scope.root_nanbox_f64(entry(styles, flavour.get_nanbox_f64()));
    let kind = JSValue::from_bits(style.get_nanbox_u64());
    if kind.is_undefined() {
        return text.get_nanbox_f64();
    }
    if !kind.is_any_string() {
        let args = [text.get_nanbox_f64()];
        // SAFETY: a value that is no function throws, as in Node.
        return unsafe {
            crate::closure::native_call_value_this(
                style.get_nanbox_f64(),
                JsThis::from_f64(undefined()),
                args.as_ptr(),
                args.len(),
            )
        };
    }
    let color = entry(crate::object::util_inspect_colors(), style.get_nanbox_f64());
    let color = scope.root_nanbox_f64(color);
    let (open, close) = if JSValue::from_bits(color.get_nanbox_u64()).is_reference() {
        // ToString, as in Node's template: an object's own `toString` runs.
        let code = |index: &str| {
            let code = crate::value::js_jsvalue_to_string(get(color.get_nanbox_f64(), index));
            crate::value::boxed_text::get_string_content(crate::value::js_nanbox_string(
                code as i64,
            ))
        };
        (code("0"), code("1"))
    } else {
        // `undefined` is styled `grey`, an alias `inspect.colors` does not hold.
        let name = crate::value::boxed_text::get_string_content(style.get_nanbox_f64());
        let Some(alias) = crate::util_style_text::style_for(&name) else {
            return text.get_nanbox_f64();
        };
        (alias.open.to_string(), alias.close.to_string())
    };
    let shown = crate::value::js_jsvalue_to_string(text.get_nanbox_f64());
    let shown =
        crate::value::boxed_text::get_string_content(crate::value::js_nanbox_string(shown as i64));
    crate::value::boxed_text::create_string_f64(&format!("\x1b[{open}m{shown}\x1b[{close}m"))
}

/// The hook's third argument: `util.inspect` itself, once the program has made
/// that function object (a direct call `inspect(x)` compiles without it, and
/// `const own = inspect` makes it at its first use). Before that it is another
/// function that does the same, so only a comparison with `util.inspect` can
/// tell.
pub(super) fn inspect_function() -> f64 {
    if crate::object::nm_util_installed() {
        return crate::object::bound_native_callable_export_value("util", "inspect");
    }
    let closure = js_closure_alloc(crate::fn_info!(inspect, 2; with_declared(2)), 0);
    js_nanbox_pointer(closure as i64)
}

extern "C" fn inspect(
    _closure: *const ClosureHeader,
    _this: JsThis,
    value: f64,
    options: f64,
) -> f64 {
    super::js_util_inspect(value, options)
}
