//! Minimal `Intl` namespace support for Node compatibility.
//!
//! This is intentionally a focused ECMA-402 subset: it exposes the standard
//! namespace and the core constructor/prototype shape for NumberFormat,
//! DateTimeFormat, and Collator, with deterministic formatting for the common
//! explicit locale/options combinations used by Perry's Node parity suite.

#![cfg_attr(
    not(any(feature = "intl-namespace", feature = "intl-datetime")),
    // without intl-namespace/intl-datetime no Intl constructor reaches these helpers
    allow(dead_code, unused_imports)
)]

use crate::array::{js_array_alloc, js_array_get_f64, js_array_length, js_array_push_f64};
use crate::proxy_hooks::{proxy_get, proxy_has, proxy_is_proxy};
use crate::StringHeader;
use crate::{builtins, closure, feature_hooks, gc, object, string, symbol, value};
use closure::ClosureHeader;
use object::{
    js_object_alloc, js_object_get_field_by_name_f64, js_object_set_field_by_name,
    set_builtin_property_attrs, ObjectHeader, PropertyAttrs,
};
use string::{js_string_from_bytes, str_bytes_from_jsvalue};
use value::{js_jsvalue_to_string, js_nanbox_pointer, JSValue};

mod ctor_guard;
pub(crate) mod hooked;
static CANONICALIZE_LANGUAGE_TAG: feature_hooks::Hook<fn(&str) -> Option<String>> =
    feature_hooks::Hook::empty();
use ctor_guard::{constructor_target_prototype, require_new_target};
mod date_collator;
mod date_time_locale;
mod display_names;
mod duration_format;
mod locale;
mod locales;
use date_time_locale::resolve_date_time_locale;
mod date_names;
#[cfg(feature = "intl-datetime")]
pub(crate) mod icu_dtf;
mod time_zone;
pub(crate) use time_zone::resolved_date_time_zone;
mod install;
use install::install_constructor;
mod method_install;
use method_install::{
    bound_instance_function, install_bound_instance_function,
    install_bound_instance_function_from_handle, install_function, install_function_from_handle,
};
mod rooted_fields;
use rooted_fields::{
    get_field, get_field_from_raw_handle, get_field_from_value_handle, get_number_field,
    get_option_value, get_string_field, get_string_field_from_raw_handle, set_builtin_attrs,
    set_field, set_internal_field, set_internal_field_from_raw_handle,
};
mod slot_record;
use slot_record::{attach_slot_record, slot_holder};
mod subclass;
pub(crate) use subclass::{intl_instanceof, intl_subclass_super, is_intl_constructor_value};
use subclass::{locale_instance_tag, push_locale_element};
mod list_relative_plural;
mod number_format;
mod number_format_digits;
mod number_format_options;
mod numbering_system;
use numbering_system::{is_well_formed_numbering_system, resolve_numbering_system};
mod canon_aliases;
pub(crate) mod segmenter;
pub mod segments_view;
use canon_aliases::canonicalize_unicode_extension_types;

pub(crate) use date_collator::{
    date_time_format_bound_format_thunk, date_time_format_bound_range_thunk,
    date_time_format_bound_range_to_parts_thunk, date_time_format_bound_resolved_options_thunk,
    date_time_format_bound_to_parts_thunk, resolve_collator_locale, temporal_locale_string,
    TemporalLocaleCtx,
};
pub(crate) use list_relative_plural::{
    canonicalize_calendar_id, canonicalize_offset_time_zone, is_valid_offset_time_zone,
    list_format_bound_format_thunk, list_format_bound_resolved_options_thunk,
    list_format_bound_to_parts_thunk, list_format_parts, rtf_bound_format_thunk,
    rtf_bound_resolved_options_thunk, rtf_bound_to_parts_thunk,
};
pub(crate) use number_format::{
    bigint_to_locale_string, captured_intl_object, nf_resolved_default,
    number_format_bound_format_thunk, number_format_bound_resolved_options_thunk,
    number_format_bound_to_parts_thunk, number_format_range_thunk,
    number_format_range_to_parts_thunk, number_parts_from_resolved, number_to_locale_string,
    parts_to_js_array, this_intl_object,
};
pub(crate) use number_format_options::configure_number_format;
pub(crate) use segmenter::{
    normalize_granularity, segmenter_bound_resolved_options_thunk, segmenter_bound_segment_thunk,
};

const KIND_NUMBER: &str = "NumberFormat";
const KIND_DATE_TIME: &str = "DateTimeFormat";
const KIND_COLLATOR: &str = "Collator";
const KIND_SEGMENTER: &str = "Segmenter";
const KIND_LIST_FORMAT: &str = "ListFormat";
const KIND_PLURAL_RULES: &str = "PluralRules";
const KIND_RELATIVE_TIME: &str = "RelativeTimeFormat";
const KIND_DURATION_FORMAT: &str = "DurationFormat";

/// Format a Temporal.Duration through the same initialization and formatting
/// path as `new Intl.DurationFormat(locales, options).format(duration)`.
#[cfg(feature = "temporal")]
pub(crate) fn temporal_duration_to_locale_string(duration: f64, locales: f64, options: f64) -> f64 {
    duration_format::format_temporal_duration(duration, locales, options)
}
const KIND_DISPLAY_NAMES: &str = "DisplayNames";

const KEY_KIND: &str = "__intlKind";
const KEY_LOCALE: &str = "__intlLocale";
const KEY_STYLE: &str = "__intlStyle";
const KEY_CURRENCY: &str = "__intlCurrency";
const KEY_MAX_FRACTION_DIGITS: &str = "__intlMaxFractionDigits";
const KEY_DATE_STYLE: &str = "__intlDateStyle";
const KEY_TIME_ZONE: &str = "__intlTimeZone";
const KEY_CALENDAR: &str = "__intlCalendar";
// DateTimeFormat option storage (ECMA-402 CreateDateTimeFormat). Each option is
// read+validated once in the constructor and reproduced by `resolvedOptions`.
// Absent fields are simply never written, so `resolvedOptions` can omit them.
const KEY_NUMBERING_SYSTEM: &str = "__intlDtNumbering";
const KEY_HOUR_CYCLE: &str = "__intlDtHourCycle";
const KEY_HOUR12: &str = "__intlDtHour12";
const KEY_WEEKDAY: &str = "__intlDtWeekday";
const KEY_ERA: &str = "__intlDtEra";
const KEY_YEAR: &str = "__intlDtYear";
const KEY_MONTH: &str = "__intlDtMonth";
const KEY_DAY: &str = "__intlDtDay";
const KEY_DAY_PERIOD: &str = "__intlDtDayPeriod";
const KEY_HOUR: &str = "__intlDtHour";
const KEY_MINUTE: &str = "__intlDtMinute";
const KEY_SECOND: &str = "__intlDtSecond";
const KEY_FRACTIONAL: &str = "__intlDtFractional";
const KEY_TIME_ZONE_NAME: &str = "__intlDtTimeZoneName";
const KEY_TIME_STYLE: &str = "__intlDtTimeStyle";
const KEY_DT_IS_DEFAULT: &str = "__intlDtIsDefault";
const KEY_GRANULARITY: &str = "__intlGranularity";
const KEY_TYPE: &str = "__intlType";
const KEY_LF_STYLE: &str = "__intlListStyle";
const KEY_NUMERIC: &str = "__intlNumeric";
const KEY_RTF_STYLE: &str = "__intlRtfStyle";
const KEY_RTF_NUMBERING: &str = "__intlRtfNumbering";
const KEY_PR_MIN_INT: &str = "__intlMinInt";
const KEY_PR_MIN_FRAC: &str = "__intlMinFrac";
const KEY_PR_MAX_FRAC: &str = "__intlMaxFrac";
const KEY_PR_MIN_SIG: &str = "__intlMinSig";
const KEY_PR_MAX_SIG: &str = "__intlMaxSig";
const KEY_PR_USE_SIG: &str = "__intlUseSig";

// NumberFormat option storage (ECMA-402 §15). Read once in the constructor and
// reproduced by `resolvedOptions` / the formatter.
const KEY_NF_NUMBERING: &str = "__intlNfNumbering";
const KEY_NF_CURRENCY_DISPLAY: &str = "__intlNfCurrencyDisplay";
const KEY_NF_CURRENCY_SIGN: &str = "__intlNfCurrencySign";
const KEY_NF_UNIT: &str = "__intlNfUnit";
const KEY_NF_UNIT_DISPLAY: &str = "__intlNfUnitDisplay";
const KEY_NF_NOTATION: &str = "__intlNfNotation";
const KEY_NF_COMPACT_DISPLAY: &str = "__intlNfCompactDisplay";
const KEY_NF_SIGN_DISPLAY: &str = "__intlNfSignDisplay";
const KEY_NF_USE_GROUPING: &str = "__intlNfUseGrouping";
const KEY_NF_MIN_INT: &str = "__intlNfMinInt";
const KEY_NF_MIN_FRAC: &str = "__intlNfMinFrac";
const KEY_NF_USE_SIG: &str = "__intlNfUseSig";
const KEY_NF_MIN_SIG: &str = "__intlNfMinSig";
const KEY_NF_MAX_SIG: &str = "__intlNfMaxSig";
const KEY_NF_ROUNDING_INCREMENT: &str = "__intlNfRoundingIncrement";
const KEY_NF_ROUNDING_MODE: &str = "__intlNfRoundingMode";
const KEY_NF_ROUNDING_PRIORITY: &str = "__intlNfRoundingPriority";
const KEY_NF_TRAILING_ZERO: &str = "__intlNfTrailingZero";
// Hidden [[BoundFormat]] / [[BoundCompare]] slots. The bound function is also
// installed as an own property for the native dispatch fast path, but the
// prototype accessor reads it from here so user mutation/deletion of the public
// property can't corrupt what the accessor returns.
const KEY_NF_BOUND_FORMAT: &str = "__intlNfBoundFormat";
const KEY_DTF_BOUND_FORMAT: &str = "__intlDtfBoundFormat";
const KEY_COL_BOUND_COMPARE: &str = "__intlColBoundCompare";
const KEY_COL_USAGE: &str = "__intlColUsage";
const KEY_COL_SENSITIVITY: &str = "__intlColSensitivity";
const KEY_COL_IGNORE_PUNCT: &str = "__intlColIgnorePunct";
const KEY_COL_COLLATION: &str = "__intlColCollation";
const KEY_COL_NUMERIC: &str = "__intlColNumeric";
const KEY_COL_CASE_FIRST: &str = "__intlColCaseFirst";
const KEY_PR_NOTATION: &str = "__intlPrNotation";
const KEY_PR_COMPACT_DISPLAY: &str = "__intlPrCompactDisplay";

fn undefined() -> f64 {
    f64::from_bits(value::TAG_UNDEFINED)
}

fn bool_value(value: bool) -> f64 {
    f64::from_bits(if value {
        value::TAG_TRUE
    } else {
        value::TAG_FALSE
    })
}

fn string_value(value: &str) -> f64 {
    let ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

unsafe fn string_header_to_owned(ptr: *const StringHeader) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let len = (*ptr).byte_len as usize;
    String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
}

fn string_from_string_value(value: f64) -> Option<String> {
    let mut scratch = [0u8; value::SHORT_STRING_MAX_LEN];
    let (ptr, len) = str_bytes_from_jsvalue(value, &mut scratch)?;
    if ptr.is_null() || len == 0 {
        return Some(String::new());
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn value_to_string(value: f64) -> String {
    unsafe { string_header_to_owned(js_jsvalue_to_string(value)) }
}

fn object_ptr_from_value(value: f64) -> Option<*mut ObjectHeader> {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return None;
    }
    let ptr = js.as_pointer::<u8>();
    if ptr.is_null() || !object::is_valid_obj_ptr(ptr as *const u8) {
        return None;
    }
    unsafe {
        let gc = ptr.sub(gc::GC_HEADER_SIZE) as *const gc::GcHeader;
        if crate::gc_type_is_not_object!((*gc).obj_type) {
            return None;
        }
    }
    Some(ptr as *mut ObjectHeader)
}

fn array_ptr_from_value(value: f64) -> Option<*const crate::ArrayHeader> {
    let is_array = JSValue::from_bits(crate::array::js_array_is_array(value).to_bits());
    if !is_array.is_bool() || !is_array.as_bool() {
        return None;
    }
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return None;
    }
    let ptr = js.as_pointer::<crate::ArrayHeader>();
    (!ptr.is_null()).then_some(ptr)
}

/// Coerce an already-fetched option value to its GetOption string form. ECMA-402
/// GetOption treats ONLY `undefined` as "absent → fallback"; every other value —
/// `null` included — is coerced with ToString and then checked against the
/// allow-list, so `{ localeMatcher: null }` must surface as the string "null"
/// (which no enum accepts) and raise a RangeError, not be silently ignored.
/// Kept separate from the property read so callers that must observe the option
/// getter exactly once (the GetOption call-order tests) can reuse the value.
fn coerce_option_string(value: f64) -> Option<String> {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() {
        None
    } else if js.is_null() {
        Some("null".to_string())
    } else if js.is_any_string() {
        string_from_string_value(value)
    } else if unsafe { symbol::js_is_symbol(value) != 0 } {
        throw_type_error("Cannot convert a Symbol value to a string")
    } else {
        Some(value_to_string(value))
    }
}

fn get_option_string(options: f64, key: &str) -> Option<String> {
    coerce_option_string(get_option_value(options, key))
}

/// Resolve the `locales` / `options` arguments of `String.prototype.localeCompare`
/// exactly as `Construct(%Collator%, « locales, options »)` would (ECMA-402
/// §22.1.3.10 step 4). Perry's collation ordering stays locale-neutral (full ICU
/// deferred), so `localeCompare` never actually builds a Collator — but the spec
/// still requires the *observable* `CanonicalizeLocaleList(locales)` followed by
/// `InitializeCollator`'s `CoerceOptionsToObject` + `GetOption` reads, each
/// option read exactly once (test262 `localeCompare/throws-same-exceptions-as-
/// Collator`, #5906). Returns the resolved `numeric` option (ToBoolean), so the
/// comparison never reads `options` a second time (#12539).
pub(crate) fn resolve_locale_compare(locales: f64, options: f64) -> bool {
    // `options` is rooted across every read: CanonicalizeLocaleList and each
    // GetOption below can run user code and move the options object.
    let scope = gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    // requestedLocales = ? CanonicalizeLocaleList(locales), for its TypeError /
    // RangeError side effects (undefined yields an empty list and never throws).
    let _ = locales_from_value(locales);
    date_collator::resolve_collator_options(&options)
}

/// `? CanonicalizeLocaleList(locales)` as a list of canonical tags, for the
/// String methods that take a `locales` argument (`toLocaleLowerCase` /
/// `toLocaleUpperCase`). Runs user code (array-like `length` / index getters,
/// `ToString` on object entries), so it can collect.
pub(crate) fn canonicalize_locale_list(locales: f64) -> Vec<String> {
    locales_from_value(locales)
}

/// As `get_option_string`, but for the Unicode locale-extension keys (`calendar`,
/// `numberingSystem`) whose value is validated for *well-formedness* rather than
/// against a closed enum. ECMA-402 coerces `null` to the string `"null"` — a
/// well-formed `type` subtag that names no supported calendar / numbering system,
/// so ResolveLocale drops it and `resolvedOptions` reports the locale default
/// (`gregory` / `latn`). Perry models no per-locale extension negotiation and
/// otherwise echoes the requested value verbatim, so it mirrors that observable
/// outcome by treating `null` as "absent" (leaving the field at its default)
/// rather than reporting a literal `"null"`. A non-null unsupported value is
/// still echoed, matching Perry's existing behaviour. The option getter is read
/// exactly once so the GetOption call-order is preserved.
fn get_locale_extension_option(options: f64, key: &str) -> Option<String> {
    let value = get_option_value(options, key);
    if JSValue::from_bits(value.to_bits()).is_null() {
        return None;
    }
    coerce_option_string(value)
}

fn get_option_number(options: f64, key: &str) -> Option<f64> {
    let value = get_option_value(options, key);
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() || js.is_null() {
        None
    } else {
        let n = js.to_number();
        n.is_finite().then_some(n)
    }
}

/// GetOption(options, key, "string", «allowed», default) — coerce to string,
/// require membership in `allowed`, else `RangeError`. Absent → `default`.
fn get_string_option_enum(options: f64, key: &str, allowed: &[&str], default: &str) -> String {
    match get_option_string(options, key) {
        None => default.to_string(),
        Some(value) => {
            if allowed.contains(&value.as_str()) {
                value
            } else {
                throw_range_error(&format!(
                    "Value {value} out of range for Intl.NumberFormat options property {key}"
                ))
            }
        }
    }
}

/// GetOption(options, key, "boolean"/"string", …) for `useGrouping`: returns the
/// resolved value as a string — `"false"` for a falsy boolean, otherwise one of
/// `"auto"`/`"always"`/`"min2"`. `true` maps to `"always"`, absent → `default`.
fn get_use_grouping_option(options: f64, default: &str) -> String {
    let value = get_option_value(options, "useGrouping");
    let js = JSValue::from_bits(value.to_bits());
    // GetStringOrBooleanOption(options, "useGrouping",
    //   «"min2","auto","always"», "always", false, fallback):
    // 2. undefined → fallback.
    if js.is_undefined() {
        return default.to_string();
    }
    // 3. The boolean `true` → trueValue ("always").
    if js.is_bool() && js.as_bool() {
        return "always".to_string();
    }
    // 4. Any value whose ToBoolean is false (false, 0, null, "") → falseValue,
    //    stored as the sentinel "false" (resolvedOptions surfaces it as `false`).
    if value::js_is_truthy(value) == 0 {
        return "false".to_string();
    }
    // 5-8. ToString the (truthy) value. The strings "true"/"false" map back to
    //    the fallback; only the sanctioned grouping strings are otherwise valid.
    let s = if js.is_any_string() {
        string_from_string_value(value).unwrap_or_default()
    } else {
        value_to_string(value)
    };
    match s.as_str() {
        "true" | "false" => default.to_string(),
        "min2" | "auto" | "always" => s,
        other => throw_range_error(&format!(
            "Value {other} out of range for Intl.NumberFormat options property useGrouping"
        )),
    }
}

/// GetNumberOption(options, key, min, max, fallback) with integer truncation and
/// `RangeError` when out of `[min, max]`. Returns `None` when absent.
fn get_int_option_in_range(options: f64, key: &str, min: f64, max: f64) -> Option<f64> {
    let value = get_option_value(options, key);
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() {
        return None;
    }
    let n = js.to_number();
    if n.is_nan() || n < min || n > max {
        throw_range_error(&format!(
            "Value {n} out of range for Intl.NumberFormat options property {key}"
        ));
    }
    Some(n.floor())
}

/// GetNumberOption(options, key, min, max, undefined) using a full ToNumber
/// (`js_number_coerce`) so string and object option values coerce correctly
/// (`JSValue::to_number` returns NaN for non-primitives). Out of `[min, max]`,
/// NaN, or a non-numeric value is a `RangeError`; the result is floored.
fn get_number_option_coerced(options: f64, key: &str, min: f64, max: f64) -> Option<f64> {
    let value = get_option_value(options, key);
    if JSValue::from_bits(value.to_bits()).is_undefined() {
        return None;
    }
    let n = builtins::js_number_coerce(value);
    if n.is_nan() || n < min || n > max {
        throw_range_error(&format!(
            "Value {n} out of range for Intl options property {key}"
        ));
    }
    Some(n.floor())
}

/// Default fraction-digit count for a currency code (CLDR `currencyDigits`). Most
/// currencies use 2; this covers the common zero/three-digit exceptions enough
/// for the parity matrix. Unknown codes fall back to 2.
fn currency_fraction_digits(code: &str) -> u32 {
    match code {
        "JPY" | "KRW" | "CLP" | "ISK" | "HUF" | "TWD" | "VND" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

#[cold]
fn throw_type_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

#[cold]
fn throw_invalid_language_tag(tag: &str) -> ! {
    let message = format!("Invalid language tag: {tag}");
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg))
}

pub(crate) fn canonical_locale(tag: &str) -> Option<String> {
    if tag.is_empty() {
        return None;
    }
    let mut out = String::new();
    // Subtags after a singleton (length-1 `u`/`t`/`x`/…) belong to an extension
    // or private-use sequence and are canonicalized to lower case (UTS #35) — the
    // core-tag region rule (uppercase 2-letter subtags) must not apply there, or
    // `en-US-u-nu-latn` would mis-canonicalize the `nu` keyword to `NU`.
    let mut in_extension = false;
    for (i, subtag) in tag.split('-').enumerate() {
        if subtag.is_empty()
            || subtag.len() > 8
            || !subtag.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return None;
        }
        if i == 0 && !subtag.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        if i > 0 {
            out.push('-');
        }
        if i == 0 || in_extension {
            out.push_str(&subtag.to_ascii_lowercase());
        } else if subtag.len() == 2 && subtag.bytes().all(|b| b.is_ascii_alphabetic()) {
            out.push_str(&subtag.to_ascii_uppercase());
        } else {
            out.push_str(subtag);
        }
        if subtag.len() == 1 {
            in_extension = true;
        }
    }
    Some(out)
}

/// CanonicalizeLanguageTag (ECMA-402): structural validity check + UTS #35
/// canonicalization. Returns `None` when the tag is not a structurally valid
/// `unicode_locale_id` (the caller raises `RangeError`).
///
/// With the `intl-locale` install this delegates to ICU4X's structural parser
/// and compiled CLDR canonicalizer, which cover case/variant/extension
/// normalization as well as language, script, region, variant, and transformed
/// extension aliases. Perry's small post-pass supplies the handful of Unicode
/// extension type aliases that ICU4X does not currently include. The fallback
/// path uses the lighter hand-rolled `canonical_locale`.
fn canonicalize_language_tag(tag: &str) -> Option<String> {
    match CANONICALIZE_LANGUAGE_TAG.get() {
        Some(canonicalize) => canonicalize(tag),
        None => canonical_locale(tag).map(|c| canonicalize_unicode_extension_types(&c)),
    }
}

/// Whether the `intl-locale` install ran: the ICU4X canonicalizer is the
/// authority for `Intl.Locale` tags.
fn icu_locale_installed() -> bool {
    CANONICALIZE_LANGUAGE_TAG.get().is_some()
}

fn canonicalize_language_tag_icu(tag: &str) -> Option<String> {
    let mut locale = match tag.parse::<icu_locale::Locale>() {
        Ok(locale) => locale,
        Err(_) if (5..=8).contains(&tag.len()) && tag.bytes().all(|b| b.is_ascii_alphabetic()) => {
            return Some(tag.to_ascii_lowercase());
        }
        Err(_) => return None,
    };
    icu_locale::LocaleCanonicalizer::new_extended().canonicalize(&mut locale);
    Some(canonicalize_unicode_extension_types(&locale.to_string()))
}

/// The `intl-locale` install.
pub(crate) fn install_intl_locale_feature() {
    CANONICALIZE_LANGUAGE_TAG.set(canonicalize_language_tag_icu);
    locale::install_likely_subtags();
}

/// CanonicalizeLocaleList's `HasProperty(O, ToString(index))`.
fn js_has_index(obj: &gc::RuntimeHandle<'_>, index: u32) -> bool {
    let scope = gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(string_value(&index.to_string()));
    if proxy_is_proxy(obj.get_nanbox_f64()) != 0 {
        return proxy_has(obj.get_nanbox_f64(), key.get_nanbox_f64()).to_bits() == value::TAG_TRUE;
    }
    object::js_object_has_property(obj.get_nanbox_f64(), key.get_nanbox_f64()).to_bits()
        == value::TAG_TRUE
}

fn proxy_get_from_value_handle(value: &gc::RuntimeHandle<'_>, key: &str) -> f64 {
    let scope = gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(string_value(key));
    proxy_get(value.get_nanbox_f64(), key.get_nanbox_f64())
}

fn locales_from_value(locales: f64) -> Vec<String> {
    let scope = gc::RuntimeHandleScope::new();
    let locales_handle = scope.root_nanbox_f64(locales);
    let js = JSValue::from_bits(locales.to_bits());
    // CanonicalizeLocaleList(undefined) is the empty list; `null` fails ToObject
    // with a TypeError (everything else is a String or coerces via ToObject).
    if js.is_undefined() {
        return Vec::new();
    }
    if js.is_null() {
        throw_type_error("Cannot convert undefined or null to object");
    }
    // A String argument is treated as a single-element list (not iterated by char).
    if js.is_any_string() {
        let tag = string_from_string_value(locales).unwrap_or_default();
        let Some(canonical) = canonicalize_language_tag(&tag) else {
            throw_invalid_language_tag(&tag);
        };
        return vec![canonical];
    }
    // A Proxy must be classified before probing Locale/Array/Object headers:
    // those probes reinterpret pointer payloads and a Proxy has a distinct GC
    // layout. CanonicalizeLocaleList observes it through [[Get]]/[[HasProperty]]
    // regardless of the target's underlying kind.
    if proxy_is_proxy(locales_handle.get_nanbox_f64()) != 0 {
        let len =
            builtins::js_number_coerce(proxy_get_from_value_handle(&locales_handle, "length"));
        let mut out = Vec::new();
        for i in 0..if len.is_finite() && len > 0.0 {
            len as u32
        } else {
            0
        } {
            if js_has_index(&locales_handle, i) {
                push_locale_element(
                    &mut out,
                    proxy_get_from_value_handle(&locales_handle, &i.to_string()),
                );
            }
        }
        return out;
    }
    // An Intl.Locale contributes its internal locale instead of being iterated.
    if let Some(tag) = locale_instance_tag(locales) {
        let Some(canonical) = canonicalize_language_tag(&tag) else {
            throw_invalid_language_tag(&tag);
        };
        return vec![canonical];
    }
    if let Some(arr) = array_ptr_from_value(locales_handle.get_nanbox_f64()) {
        let len = js_array_length(arr);
        let mut out = Vec::with_capacity(len as usize);
        for i in 0..len {
            if !js_has_index(&locales_handle, i) {
                continue;
            }
            let Some(arr) = array_ptr_from_value(locales_handle.get_nanbox_f64()) else {
                break;
            };
            push_locale_element(&mut out, js_array_get_f64(arr, i));
        }
        return out;
    }
    // CanonicalizeLocaleList on a generic array-like Object: iterate `O[0..length]`
    // (e.g. `{ 0: "DE", length: 1 }` → `["de"]`).
    if object_ptr_from_value(locales_handle.get_nanbox_f64()).is_some() {
        // `length = ? ToLength(? Get(O, "length"))`: a throwing `length` getter or
        // ToNumber step (Symbol / abrupt valueOf/toString) propagates here.
        let len_raw = get_field_from_value_handle(&locales_handle, "length");
        let len_num = builtins::js_number_coerce(len_raw);
        let len = if len_num.is_finite() && len_num > 0.0 {
            len_num as u32
        } else {
            0
        };
        let mut out = Vec::with_capacity(len as usize);
        for i in 0..len {
            // Skip absent indices (`HasProperty` is false) — e.g.
            // `{ length: 3, 0: "en" }` yields just `["en"]`, never `undefined`.
            if !js_has_index(&locales_handle, i) {
                continue;
            }
            push_locale_element(
                &mut out,
                get_field_from_value_handle(&locales_handle, &i.to_string()),
            );
        }
        return out;
    }
    // Other primitives (number/boolean/Symbol/BigInt): CanonicalizeLocaleList
    // applies ToObject, so inherited `length` / indexed getters on the wrapper
    // prototype remain observable (DisplayNames/locales-symbol-length.js).
    let boxed = scope.root_nanbox_f64(object::js_object_coerce(locales_handle.get_nanbox_f64()));
    if object_ptr_from_value(boxed.get_nanbox_f64()).is_none() {
        return Vec::new();
    }
    let len_raw = get_field_from_value_handle(&boxed, "length");
    let len_num = builtins::js_number_coerce(len_raw);
    let len = if len_num.is_finite() && len_num > 0.0 {
        len_num as u32
    } else {
        0
    };
    let mut out = Vec::with_capacity(len as usize);
    for i in 0..len {
        if js_has_index(&boxed, i) {
            push_locale_element(
                &mut out,
                get_field_from_value_handle(&boxed, &i.to_string()),
            );
        }
    }
    out
}

/// BestAvailableLocale (lookup) — a requested canonical locale is "supported"
/// when its primary language subtag is one Perry's deterministic formatters can
/// service. Perry carries no CLDR locale database, so this is a curated set of
/// common CLDR languages rather than a data lookup: it is enough to distinguish
/// real languages (`en`, `de`, `zh`, …) from the "no linguistic content" tag
/// `zxx` and other unsupported primaries that `supportedLocalesOf` must drop.
fn is_available_locale(canonical: &str) -> bool {
    let primary = canonical.split(['-', '_']).next().unwrap_or(canonical);
    const AVAILABLE_LANGUAGES: &[&str] = &[
        "af", "am", "ar", "az", "be", "bg", "bn", "bs", "ca", "cs", "cy", "da", "de", "el", "en",
        "es", "et", "eu", "fa", "fi", "fil", "fr", "ga", "gl", "gu", "he", "hi", "hr", "hu", "hy",
        "id", "is", "it", "ja", "ka", "kk", "km", "kn", "ko", "ky", "lo", "lt", "lv", "mk", "ml",
        "mn", "mr", "ms", "my", "nb", "ne", "nl", "no", "pa", "pl", "pt", "ro", "ru", "si", "sk",
        "sl", "sq", "sr", "sv", "sw", "ta", "te", "th", "tr", "uk", "ur", "uz", "vi", "zh", "zu",
    ];
    AVAILABLE_LANGUAGES.contains(&primary)
}

fn locale_or_default(locales: f64) -> String {
    locales_from_value(locales)
        .into_iter()
        .next()
        .unwrap_or_else(|| "en-US".to_string())
}

/// Look up a Unicode (`-u-`) extension keyword's value in a BCP-47 tag. Returns
/// `Some(value)` if the 2-letter `key` is present (the value is the `-`-joined
/// run of type subtags after it, or `""` for a value-less boolean key like
/// `-u-kn`), else `None`. Case-insensitive. Used to resolve `kn`/`kf`/`co` for
/// Collator when the corresponding option is absent (numeric-and-caseFirst.js).
fn unicode_extension_keyword(locale: &str, key: &str) -> Option<String> {
    let lower = locale.to_ascii_lowercase();
    let key = key.to_ascii_lowercase();
    let mut iter = lower.split('-');
    // Advance to the `u` singleton. A `x` singleton starts the private-use
    // sequence (which must come last); a `u` inside it — e.g. `en-x-u-kn` — is
    // private data, not a Unicode extension, so stop scanning there.
    let mut in_u = false;
    for p in iter.by_ref() {
        if p == "x" {
            return None;
        }
        if p == "u" {
            in_u = true;
            break;
        }
    }
    if !in_u {
        return None;
    }
    let mut found = false;
    let mut value: Vec<&str> = Vec::new();
    for p in iter {
        if p.len() == 1 {
            // Next singleton ends the `u` extension.
            break;
        }
        if p.len() == 2 && p.chars().all(|c| c.is_ascii_alphanumeric()) {
            if found {
                break; // reached the next keyword
            }
            if p == key {
                found = true;
            }
        } else if found {
            value.push(p);
        }
    }
    found.then(|| value.join("-"))
}

fn rest_arg(rest: f64, index: u32) -> f64 {
    let Some(arr) = array_ptr_from_value(rest) else {
        return undefined();
    };
    if js_array_length(arr) <= index {
        undefined()
    } else {
        js_array_get_f64(arr, index)
    }
}

fn format_number_parts(
    value: f64,
    locale: &str,
    fixed_fraction_digits: Option<usize>,
    max_fraction_digits: Option<usize>,
) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }

    let negative = value.is_sign_negative() && value != 0.0;
    let abs = value.abs();
    let raw = if let Some(digits) = fixed_fraction_digits {
        format!("{:.*}", digits, abs)
    } else {
        let digits = max_fraction_digits.unwrap_or(3);
        let mut s = format!("{:.*}", digits, abs);
        if let Some(dot) = s.find('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.len() == dot + 1 {
                s.pop();
            }
        }
        s
    };

    let (int_part, frac_part) = raw.split_once('.').unwrap_or((&raw, ""));
    let de_style = locale.eq_ignore_ascii_case("de") || locale.starts_with("de-");
    let group_sep = if de_style { '.' } else { ',' };
    let decimal_sep = if de_style { ',' } else { '.' };
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&number_format::group_integer_digits_for_locale(
        int_part, group_sep, locale,
    ));
    if !frac_part.is_empty() {
        out.push(decimal_sep);
        out.push_str(frac_part);
    }
    out
}

/// Split an already-formatted numeric string (e.g. `-1,234.50`, `Infinity`,
/// `NaN`) into typed `formatToParts` segments under `locale`. The concatenation
/// of the segment values reproduces the input string exactly, so `format()` and
/// `formatToParts()` stay byte-consistent (the invariant the spec's own
/// `formatToParts` main test asserts: `format(x) === parts.map(p=>p.value).join('')`).
fn split_numeric_parts(s: &str, locale: &str, parts: &mut Vec<(&'static str, String)>) {
    let de_style = locale.eq_ignore_ascii_case("de") || locale.starts_with("de-");
    let group_sep = if de_style { '.' } else { ',' };
    let decimal_sep = if de_style { ',' } else { '.' };

    let mut rest = s;
    if let Some(stripped) = rest.strip_prefix('-') {
        parts.push(("minusSign", "-".to_string()));
        rest = stripped;
    }
    if rest == "Infinity" {
        parts.push(("infinity", rest.to_string()));
        return;
    }
    if rest == "NaN" {
        parts.push(("nan", rest.to_string()));
        return;
    }

    let (int_part, frac_part) = match rest.split_once(decimal_sep) {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut cur = String::new();
    for ch in int_part.chars() {
        if ch == group_sep {
            if !cur.is_empty() {
                parts.push(("integer", std::mem::take(&mut cur)));
            }
            parts.push(("group", ch.to_string()));
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        parts.push(("integer", cur));
    }
    if let Some(frac) = frac_part {
        parts.push(("decimal", decimal_sep.to_string()));
        parts.push(("fraction", frac.to_string()));
    }
}

#[cold]
fn throw_range_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg))
}

/// GetOption with an enumerated value set: coerce `options[key]` to a string and
/// require it to be one of `allowed`, else `RangeError`. Absent/`undefined`
/// yields `default`.
fn enum_option(options: f64, key: &str, allowed: &[&str], default: &str) -> String {
    match get_option_string(options, key) {
        None => default.to_string(),
        Some(value) => {
            if allowed.contains(&value.as_str()) {
                value
            } else {
                throw_range_error(&format!(
                    "Value {value} out of range for Intl options property {key}"
                ))
            }
        }
    }
}

/// `GetOption(options, key, "string", ...)` with full `ToString` coercion: only
/// `undefined` selects the default. `null`, numbers, booleans, etc. are coerced
/// via `ToString` (so `null` → `"null"`, never the absent path), and a Symbol
/// throws `TypeError` (ToString of a Symbol is a TypeError). This is the strict
/// spec behavior; `get_option_string` instead treats `null` as absent, which the
/// `options-*-invalid` value-validation tests reject.
fn get_option_string_coerced(options: f64, key: &str) -> Option<String> {
    let raw = get_option_value(options, key);
    let jv = JSValue::from_bits(raw.to_bits());
    if jv.is_undefined() {
        None
    } else if jv.is_any_string() {
        string_from_string_value(raw)
    } else if unsafe { symbol::js_is_symbol(raw) } != 0 {
        throw_type_error(&format!(
            "Cannot convert a Symbol value to a string for Intl options property {key}"
        ));
    } else {
        Some(value_to_string(raw))
    }
}

/// `GetOption` with an enumerated value set, using strict `ToString` coercion
/// (see [`get_option_string_coerced`]): an out-of-range value (including a
/// `ToString`-coerced `null` / number) is a `RangeError`; absent → `default`.
fn enum_option_strict(options: f64, key: &str, allowed: &[&str], default: &str) -> String {
    match get_option_string_coerced(options, key) {
        None => default.to_string(),
        Some(value) => {
            if allowed.contains(&value.as_str()) {
                value
            } else {
                throw_range_error(&format!(
                    "Value {value} out of range for Intl options property {key}"
                ))
            }
        }
    }
}

/// ECMA-402 GetOptionsObject.
fn get_options_object(options: f64) -> f64 {
    let jv = JSValue::from_bits(options.to_bits());
    if jv.is_undefined() {
        return options;
    }
    if proxy_is_proxy(options) != 0 || object_ptr_from_value(options).is_some() {
        return options;
    }
    throw_type_error("Cannot convert undefined or null to object");
}

/// CoerceOptionsToObject's null rejection; callers box primitives when needed.
fn coerce_options_reject_null(options: f64) -> f64 {
    if JSValue::from_bits(options.to_bits()).is_null() {
        throw_type_error("Cannot convert undefined or null to object");
    }
    options
}

/// Box a primitive so inherited Object.prototype option getters stay observable.
fn to_object_for_options(options: f64) -> f64 {
    if proxy_is_proxy(options) != 0 || object_ptr_from_value(options).is_some() {
        return options;
    }
    js_nanbox_pointer(js_object_alloc(0, 0) as i64)
}

/// GetBooleanOption(options, key): `undefined` → `None`, otherwise ToBoolean.
fn get_bool_option(options: f64, key: &str) -> Option<bool> {
    let value = get_option_value(options, key);
    if JSValue::from_bits(value.to_bits()).is_undefined() {
        None
    } else {
        Some(value::js_is_truthy(value) != 0)
    }
}

/// Read a `DateTimeFormat` component option (Table 7): a GetOption string enum
/// that, when present, must be one of `allowed` (else `RangeError`) and is then
/// stored in `store_key`. Returns whether the option was supplied.
fn dt_component_option(
    obj: *mut ObjectHeader,
    options: f64,
    key: &str,
    allowed: &[&str],
    store_key: &str,
) -> bool {
    let scope = gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    match get_option_string(options, key) {
        None => false,
        Some(value) => {
            if !allowed.contains(&value.as_str()) {
                throw_range_error(&format!(
                    "Value {value} out of range for Intl options property {key}"
                ));
            }
            set_internal_field_from_raw_handle(&obj, store_key, string_value(&value));
            true
        }
    }
}

fn dt_component_option_from_handle(
    obj: &gc::RuntimeHandle<'_>,
    options: f64,
    key: &str,
    allowed: &[&str],
    store_key: &str,
) -> bool {
    obj.with_mut_ptr(|obj| dt_component_option(obj, options, key, allowed, store_key))
}

/// Validate a *named* (non-offset) `timeZone` identifier. Perry ships no tz
/// database (see `date.rs`), so this is a structural check rather than a lookup:
/// the case-insensitive UTC aliases normalize to `"UTC"`, the legacy
/// single-component zone names are accepted from a fixed list, and any other
/// identifier must be an all-ASCII, space-free `Area/Location[/…]` form. Real
/// IANA zone identifiers pass; the malformed names ECMA-402 rejects
/// (`"MEZ"`, `"invalid"`, `"Europe/İstanbul"`, …) do not. Returns the (best
/// effort, un-recased) canonical identifier, or `None` to signal `RangeError`.
fn make_instance(closure: *const ClosureHeader, kind: &str, locales: f64, options: f64) -> f64 {
    make_instance_this(closure, closure::JsThis::UNDEFINED, kind, locales, options)
}

/// [`make_instance`] for a constructor native called with receiver `this`:
/// the receiver the legacy ChainNumberFormat / ChainDateTimeFormat path
/// (`ctor_guard::chain_legacy_constructed`) installs the instance on.
fn make_instance_this(
    closure: *const ClosureHeader,
    this: closure::JsThis,
    kind: &str,
    locales: f64,
    options: f64,
) -> f64 {
    // Locale/option access can invoke user Proxy traps. Keep both arguments and
    // the partially initialized result live across those calls; the handles are
    // refreshed explicitly in the long PluralRules read-order sequence below.
    let scope = gc::RuntimeHandleScope::new();
    let closure_handle = scope.root_raw_const_ptr(closure);
    let this_handle = scope.root_nanbox_f64(this.as_f64());
    let locales_handle = scope.root_nanbox_f64(locales);
    let options_handle = scope.root_nanbox_f64(options);
    let locale = locale_or_default(locales_handle.get_nanbox_f64());
    let obj = js_object_alloc(0, 8);
    let obj_handle = scope.root_raw_mut_ptr(obj);
    // A Collator keeps every internal slot in its slot record (no own keys, as
    // in node); the other services still keep them as hidden own fields.
    let slots = scope.root_raw_mut_ptr(match kind {
        KIND_COLLATOR => attach_slot_record(&obj_handle),
        _ => obj_handle.with_mut_ptr(|obj| obj),
    });
    set_internal_field_from_raw_handle(&slots, KEY_KIND, string_value(kind));
    set_internal_field_from_raw_handle(&slots, KEY_LOCALE, string_value(&locale));
    let opts = &options_handle;

    match kind {
        KIND_NUMBER => {
            obj_handle
                .with_mut_ptr(|obj| configure_number_format(obj, &locale, opts.get_nanbox_f64()));
            // The bound format function is the [[BoundFormat]] slot: ECMA-402
            // gives it an empty `name` ("") and length 1. It is installed as an
            // own `format` property so `nf.format(x)` dispatches without the
            // prototype accessor (native objects resolve methods from own
            // props), and is also stashed in the hidden KEY_NF_BOUND_FORMAT slot
            // that the prototype `format` getter reads — so mutating or deleting
            // the public property can't corrupt what the accessor returns.
            let format_fn = install_bound_instance_function_from_handle(
                &obj_handle,
                "format",
                crate::fn_info!(number_format_bound_format_thunk, 1; with_declared(1)),
                1,
            );
            if !format_fn.is_null() {
                object::set_bound_native_closure_name(format_fn, "");
                set_internal_field_from_raw_handle(
                    &obj_handle,
                    KEY_NF_BOUND_FORMAT,
                    js_nanbox_pointer(format_fn as i64),
                );
            }
            install_bound_instance_function_from_handle(
                &obj_handle,
                "formatToParts",
                crate::fn_info!(number_format_bound_to_parts_thunk, 1; with_declared(1)),
                1,
            );
            // `formatRange`/`formatRangeToParts` are installed as own instance
            // properties (native Intl method dispatch resolves from own props,
            // not the static prototype) but with a *this-based* closure rather
            // than a bound one: a detached `nf.formatRange` reference therefore
            // loses `this` and the `this_intl_object` guard throws a TypeError
            // (formatRange/invoked-as-func.js), matching the non-bound prototype
            // method these shadow.
            install_function_from_handle(
                &obj_handle,
                "formatRange",
                crate::fn_info!(#[realm(Intl.NumberFormat.prototype.formatRange)] export crate::intl::number_format::number_format_range_thunk, 2; with_declared(2)),
                2,
            );
            install_function_from_handle(
                &obj_handle,
                "formatRangeToParts",
                crate::fn_info!(#[realm(Intl.NumberFormat.prototype.formatRangeToParts)] export crate::intl::number_format::number_format_range_to_parts_thunk, 2; with_declared(2)),
                2,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "resolvedOptions",
                crate::fn_info!(number_format_bound_resolved_options_thunk, 0; with_declared(0)),
                0,
            );
        }
        KIND_DATE_TIME => {
            // CoerceOptionsToObject: `undefined` behaves as an empty (null-proto)
            // options object, but `null` (and other ToObject-rejected primitives)
            // is a TypeError. Primitives that DO coerce become wrapper objects
            // with no DateTimeFormat-relevant properties, i.e. behave as empty —
            // `object_ptr_from_value` already returns `None` for them, so option
            // reads simply see `undefined`.
            if JSValue::from_bits(opts.get_nanbox_f64().to_bits()).is_null() {
                throw_type_error("Cannot convert undefined or null to object");
            }
            // GetOption reads run in the exact ECMA-402 CreateDateTimeFormat
            // order (constructor-options-order.js asserts this sequence).
            // localeMatcher / formatMatcher are validated but don't affect the
            // deterministic formatter, so their resolved value is discarded.
            let _ = enum_option(
                opts.get_nanbox_f64(),
                "localeMatcher",
                &["lookup", "best fit"],
                "best fit",
            );
            // `calendar` must match the Unicode locale `type` nonterminal.
            // Unsupported well-formed values fall through ResolveLocale.
            let calendar_option = get_locale_extension_option(opts.get_nanbox_f64(), "calendar")
                .map(|calendar| {
                    canonicalize_calendar_id(&calendar).unwrap_or_else(|| {
                        throw_range_error(&format!(
                            "Value {calendar} out of range for Intl options property calendar"
                        ))
                    })
                });
            // `numberingSystem` must be a well-formed `type` nonterminal. Read
            // it here (preserving the GetOption order options-order.js asserts),
            // then run ResolveLocale for `nu` — reconciling the option with the
            // locale's `-u-nu-` keyword so `resolvedOptions().locale` /
            // `.numberingSystem` reflect only the supported value actually used.
            let dtf_opt_ns = get_locale_extension_option(opts.get_nanbox_f64(), "numberingSystem")
                .map(|ns| {
                    if !is_well_formed_numbering_system(&ns) {
                        throw_range_error(&format!(
                            "Value {ns} out of range for Intl options property numberingSystem"
                        ));
                    }
                    ns.to_ascii_lowercase()
                });
            // hour12 (boolean) then hourCycle (enum) — both only surface in
            // `resolvedOptions` when the resolved pattern has an hour field.
            let hour12 = get_bool_option(opts.get_nanbox_f64(), "hour12");
            let hour_cycle_option = get_option_string(opts.get_nanbox_f64(), "hourCycle");
            if let Some(ref hc) = hour_cycle_option {
                if !["h11", "h12", "h23", "h24"].contains(&hc.as_str()) {
                    throw_range_error(&format!(
                        "Value {hc} out of range for Intl options property hourCycle"
                    ));
                }
            }
            let resolved = resolve_date_time_locale(
                &locale,
                calendar_option.as_deref(),
                dtf_opt_ns.as_deref(),
                hour12,
                hour_cycle_option.as_deref(),
            );
            set_internal_field_from_raw_handle(
                &obj_handle,
                KEY_LOCALE,
                string_value(&resolved.locale),
            );
            set_internal_field_from_raw_handle(
                &obj_handle,
                KEY_CALENDAR,
                string_value(&resolved.calendar),
            );
            set_internal_field_from_raw_handle(
                &obj_handle,
                KEY_NUMBERING_SYSTEM,
                string_value(&resolved.numbering_system),
            );
            if let Some(h12) = hour12 {
                set_internal_field_from_raw_handle(&obj_handle, KEY_HOUR12, bool_value(h12));
            }
            if let Some(hc) = resolved.hour_cycle {
                set_internal_field_from_raw_handle(&obj_handle, KEY_HOUR_CYCLE, string_value(&hc));
            }
            // ECMA-402 DefaultTimeZone(): when no `timeZone` option is given, use
            // the HOST time zone (Node returns e.g. "Europe/Berlin"), not UTC —
            // and an explicit invalid zone is a RangeError while an unrecognized
            // host default falls back to UTC. `resolved_date_time_zone` is the
            // single source of that logic (it canonicalizes offsets to `±HH:mm`
            // for FormatOffsetTimeZoneIdentifier and validates/canonicalizes
            // named zones against the compiled IANA database when the
            // `intl-datetime` feature is present).
            let time_zone = resolved_date_time_zone(opts.get_nanbox_f64());
            set_internal_field_from_raw_handle(
                &obj_handle,
                KEY_TIME_ZONE,
                string_value(&time_zone),
            );
            // Date/time component options (ECMA-402 Table 7), read in order. Each
            // out-of-range value is a RangeError.
            //
            // Two separate flags are tracked:
            //
            // • `any_component` — the ECMA-402 §11.1.2 `needDefaults` flag.
            //   Only the fields listed in steps 38a/38b count:
            //     date fields: weekday, year, month, day
            //     time fields: dayPeriod, hour, minute, second, fractionalSecondDigits
            //   `era` and `timeZoneName` are read and stored but do NOT affect
            //   this flag — an era-only or timeZoneName-only DTF still gets
            //   year/month/day defaults applied (spec step 40).
            //
            // • `has_explicit_component` — set by ALL of the above INCLUDING
            //   `era` and `timeZoneName`.  Used for the dateStyle/timeStyle
            //   conflict check (step 35.b: throw if style + any component option).
            let mut any_component = false;
            let mut has_explicit_component = false;
            let has_weekday = dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "weekday",
                &["narrow", "short", "long"],
                KEY_WEEKDAY,
            );
            any_component |= has_weekday;
            has_explicit_component |= has_weekday;
            // era counts toward the style-conflict check but NOT toward needDefaults.
            has_explicit_component |= dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "era",
                &["narrow", "short", "long"],
                KEY_ERA,
            );
            let has_year = dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "year",
                &["2-digit", "numeric"],
                KEY_YEAR,
            );
            any_component |= has_year;
            has_explicit_component |= has_year;
            let has_month = dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "month",
                &["2-digit", "numeric", "narrow", "short", "long"],
                KEY_MONTH,
            );
            any_component |= has_month;
            has_explicit_component |= has_month;
            let has_day = dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "day",
                &["2-digit", "numeric"],
                KEY_DAY,
            );
            any_component |= has_day;
            has_explicit_component |= has_day;
            let has_day_period = dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "dayPeriod",
                &["narrow", "short", "long"],
                KEY_DAY_PERIOD,
            );
            any_component |= has_day_period;
            has_explicit_component |= has_day_period;
            let has_hour = dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "hour",
                &["2-digit", "numeric"],
                KEY_HOUR,
            );
            any_component |= has_hour;
            has_explicit_component |= has_hour;
            let has_minute = dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "minute",
                &["2-digit", "numeric"],
                KEY_MINUTE,
            );
            any_component |= has_minute;
            has_explicit_component |= has_minute;
            let has_second = dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "second",
                &["2-digit", "numeric"],
                KEY_SECOND,
            );
            any_component |= has_second;
            has_explicit_component |= has_second;
            // fractionalSecondDigits is GetNumberOption(1, 3) — out of range or
            // non-numeric is a RangeError.
            if let Some(n) =
                get_number_option_coerced(opts.get_nanbox_f64(), "fractionalSecondDigits", 1.0, 3.0)
            {
                set_internal_field_from_raw_handle(&obj_handle, KEY_FRACTIONAL, n);
                any_component = true;
                has_explicit_component = true;
            }
            // timeZoneName counts toward the style-conflict check but NOT toward needDefaults.
            has_explicit_component |= dt_component_option_from_handle(
                &obj_handle,
                opts.get_nanbox_f64(),
                "timeZoneName",
                &[
                    "short",
                    "long",
                    "shortOffset",
                    "longOffset",
                    "shortGeneric",
                    "longGeneric",
                ],
                KEY_TIME_ZONE_NAME,
            );
            let _ = enum_option(
                opts.get_nanbox_f64(),
                "formatMatcher",
                &["basic", "best fit"],
                "best fit",
            );
            // dateStyle / timeStyle have no default (an absent style stays absent
            // in `resolvedOptions`); an out-of-range value is a RangeError.
            let date_style = get_option_string(opts.get_nanbox_f64(), "dateStyle");
            if let Some(ref ds) = date_style {
                if !["full", "long", "medium", "short"].contains(&ds.as_str()) {
                    throw_range_error(&format!(
                        "Value {ds} out of range for Intl options property dateStyle"
                    ));
                }
            }
            let time_style = get_option_string(opts.get_nanbox_f64(), "timeStyle");
            if let Some(ref ts) = time_style {
                if !["full", "long", "medium", "short"].contains(&ts.as_str()) {
                    throw_range_error(&format!(
                        "Value {ts} out of range for Intl options property timeStyle"
                    ));
                }
            }
            let has_style = date_style.is_some() || time_style.is_some();
            // ECMA-402 §11.1.2 step 35.b: combining a style with any explicit
            // component option (including era and timeZoneName) is a TypeError.
            if has_style && has_explicit_component {
                throw_type_error(
                    "Intl.DateTimeFormat: dateStyle/timeStyle cannot be used with explicit date-time component options",
                );
            }
            if let Some(ds) = date_style {
                set_internal_field_from_raw_handle(&obj_handle, KEY_DATE_STYLE, string_value(&ds));
            }
            if let Some(ts) = time_style {
                set_internal_field_from_raw_handle(&obj_handle, KEY_TIME_STYLE, string_value(&ts));
            }
            // ToDateTimeOptions(required="any", defaults="date"): when neither a
            // style nor any component was requested, fall back to numeric
            // year/month/day so `resolvedOptions` reports the default date shape.
            if !has_style && !any_component {
                set_internal_field_from_raw_handle(&obj_handle, KEY_YEAR, string_value("numeric"));
                set_internal_field_from_raw_handle(&obj_handle, KEY_MONTH, string_value("numeric"));
                set_internal_field_from_raw_handle(&obj_handle, KEY_DAY, string_value("numeric"));
                set_internal_field_from_raw_handle(
                    &obj_handle,
                    KEY_DT_IS_DEFAULT,
                    bool_value(true),
                );
            }
            let format_fn = install_bound_instance_function_from_handle(
                &obj_handle,
                "format",
                crate::fn_info!(date_time_format_bound_format_thunk, 1; with_declared(1)),
                1,
            );
            if !format_fn.is_null() {
                object::set_bound_native_closure_name(format_fn, "");
                set_internal_field_from_raw_handle(
                    &obj_handle,
                    KEY_DTF_BOUND_FORMAT,
                    js_nanbox_pointer(format_fn as i64),
                );
            }
            install_bound_instance_function_from_handle(
                &obj_handle,
                "formatToParts",
                crate::fn_info!(date_time_format_bound_to_parts_thunk, 1; with_declared(1)),
                1,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "formatRange",
                crate::fn_info!(date_time_format_bound_range_thunk, 2; with_declared(2)),
                2,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "formatRangeToParts",
                crate::fn_info!(date_time_format_bound_range_to_parts_thunk, 2; with_declared(2)),
                2,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "resolvedOptions",
                crate::fn_info!(date_time_format_bound_resolved_options_thunk, 0; with_declared(0)),
                0,
            );
        }
        KIND_COLLATOR => {
            // InitializeCollator reads options via `? ToObject(options)` (null →
            // TypeError) then GetOption in this exact order: usage, localeMatcher,
            // collation, numeric, caseFirst, sensitivity, ignorePunctuation
            // (constructor-options-throwing-getters / resolvedOptions order.js).
            let _ = coerce_options_reject_null(opts.get_nanbox_f64());
            let usage =
                enum_option_strict(opts.get_nanbox_f64(), "usage", &["sort", "search"], "sort");
            let _ = enum_option_strict(
                opts.get_nanbox_f64(),
                "localeMatcher",
                &["lookup", "best fit"],
                "best fit",
            );
            // `collation` is a `type` string: malformed, or the reserved `standard`
            // /`search` values, are a RangeError (the latter are only valid as a
            // `usage` selector, never an explicit collation). A valid value wins
            // over any `-u-co-` keyword; absent ⇒ fall back to the extension.
            let collation_opt =
                get_option_string_coerced(opts.get_nanbox_f64(), "collation").map(|v| {
                    if !is_well_formed_numbering_system(&v) || v == "standard" || v == "search" {
                        throw_range_error(&format!(
                            "Value {v} out of range for Intl options property collation"
                        ));
                    }
                    v
                });
            let numeric_opt = get_bool_option(opts.get_nanbox_f64(), "numeric");
            let case_first_opt =
                get_option_string_coerced(opts.get_nanbox_f64(), "caseFirst").map(|v| {
                    if ["upper", "lower", "false"].contains(&v.as_str()) {
                        v
                    } else {
                        throw_range_error(&format!(
                            "Value {v} out of range for Intl options property caseFirst"
                        ))
                    }
                });
            let sensitivity = enum_option_strict(
                opts.get_nanbox_f64(),
                "sensitivity",
                &["base", "accent", "case", "variant"],
                "variant",
            );
            let ignore_punct = get_bool_option(opts.get_nanbox_f64(), "ignorePunctuation")
                .unwrap_or_else(|| locale == "th" || locale.starts_with("th-"));
            let (resolved_locale, collation, numeric, case_first) =
                resolve_collator_locale(&locale, collation_opt, numeric_opt, case_first_opt);
            set_internal_field_from_raw_handle(&slots, KEY_LOCALE, string_value(&resolved_locale));
            set_internal_field_from_raw_handle(&slots, KEY_COL_USAGE, string_value(&usage));
            set_internal_field_from_raw_handle(
                &slots,
                KEY_COL_SENSITIVITY,
                string_value(&sensitivity),
            );
            set_internal_field_from_raw_handle(
                &slots,
                KEY_COL_IGNORE_PUNCT,
                bool_value(ignore_punct),
            );
            set_internal_field_from_raw_handle(&slots, KEY_COL_COLLATION, string_value(&collation));
            set_internal_field_from_raw_handle(&slots, KEY_COL_NUMERIC, bool_value(numeric));
            set_internal_field_from_raw_handle(
                &slots,
                KEY_COL_CASE_FIRST,
                string_value(&case_first),
            );
            // [[BoundCompare]]: read through the `Intl.Collator.prototype.compare`
            // getter; `resolvedOptions` is the prototype method (node).
            let compare_fn = obj_handle.with_mut_ptr(|obj| {
                bound_instance_function(
                    obj,
                    "",
                    crate::fn_info!(#[realm(realm_decl! { "%CollatorCompare%", provider = closure, effects = { coerce(arg(0), ToPrimitive); coerce(arg(1), ToPrimitive); returns(prim(num)) } })] export crate::intl::date_collator::collator_bound_compare_thunk, 2; with_declared(2)),
                    2,
                )
            });
            if !compare_fn.is_null() {
                set_internal_field_from_raw_handle(
                    &slots,
                    KEY_COL_BOUND_COMPARE,
                    js_nanbox_pointer(compare_fn as i64),
                );
            }
        }
        KIND_SEGMENTER => {
            // `? ToObject(options)` (null → TypeError), then GetOption in order:
            // localeMatcher, granularity (options-order.js / options-null.js).
            let _ = coerce_options_reject_null(opts.get_nanbox_f64());
            let _ = enum_option_strict(
                opts.get_nanbox_f64(),
                "localeMatcher",
                &["lookup", "best fit"],
                "best fit",
            );
            let granularity = normalize_granularity(get_option_string_coerced(
                opts.get_nanbox_f64(),
                "granularity",
            ));
            set_internal_field_from_raw_handle(
                &obj_handle,
                KEY_GRANULARITY,
                string_value(&granularity),
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "segment",
                crate::fn_info!(segmenter_bound_segment_thunk, 1; with_declared(1)),
                1,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "resolvedOptions",
                crate::fn_info!(segmenter_bound_resolved_options_thunk, 0; with_declared(0)),
                0,
            );
        }
        KIND_LIST_FORMAT => {
            // `? GetOptionsObject(options)` (any non-Object, non-undefined →
            // TypeError), then GetOption: localeMatcher, type, style
            // (options-getoptionsobject.js / options-order.js).
            let _ = get_options_object(opts.get_nanbox_f64());
            let _ = enum_option_strict(
                opts.get_nanbox_f64(),
                "localeMatcher",
                &["lookup", "best fit"],
                "best fit",
            );
            let list_type = enum_option_strict(
                opts.get_nanbox_f64(),
                "type",
                &["conjunction", "disjunction", "unit"],
                "conjunction",
            );
            let style = enum_option_strict(
                opts.get_nanbox_f64(),
                "style",
                &["long", "short", "narrow"],
                "long",
            );
            set_internal_field_from_raw_handle(&obj_handle, KEY_TYPE, string_value(&list_type));
            set_internal_field_from_raw_handle(&obj_handle, KEY_LF_STYLE, string_value(&style));
            install_bound_instance_function_from_handle(
                &obj_handle,
                "format",
                crate::fn_info!(list_format_bound_format_thunk, 1; with_declared(1)),
                1,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "formatToParts",
                crate::fn_info!(list_format_bound_to_parts_thunk, 1; with_declared(1)),
                1,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "resolvedOptions",
                crate::fn_info!(list_format_bound_resolved_options_thunk, 0; with_declared(0)),
                0,
            );
        }
        KIND_RELATIVE_TIME => {
            // `? ToObject(options)` (null → TypeError), then GetOption in order:
            // localeMatcher, numberingSystem, style, numeric (options-order.js).
            options_handle.set_nanbox_f64(to_object_for_options(coerce_options_reject_null(
                opts.get_nanbox_f64(),
            )));
            let _ = enum_option_strict(
                opts.get_nanbox_f64(),
                "localeMatcher",
                &["lookup", "best fit"],
                "best fit",
            );
            let opt_ns = match get_option_string_coerced(opts.get_nanbox_f64(), "numberingSystem") {
                Some(ns) => {
                    let lower = ns.to_ascii_lowercase();
                    if !is_well_formed_numbering_system(&lower) {
                        throw_range_error(&format!(
                            "Value {ns} out of range for Intl options property numberingSystem"
                        ));
                    }
                    Some(lower)
                }
                None => None,
            };
            let (resolved_locale, numbering) = resolve_numbering_system(&locale, opt_ns.as_deref());
            set_internal_field_from_raw_handle(
                &obj_handle,
                KEY_LOCALE,
                string_value(&resolved_locale),
            );
            set_internal_field_from_raw_handle(
                &obj_handle,
                KEY_RTF_NUMBERING,
                string_value(&numbering),
            );
            let style = enum_option_strict(
                opts.get_nanbox_f64(),
                "style",
                &["long", "short", "narrow"],
                "long",
            );
            let numeric = enum_option_strict(
                opts.get_nanbox_f64(),
                "numeric",
                &["always", "auto"],
                "always",
            );
            set_internal_field_from_raw_handle(&obj_handle, KEY_RTF_STYLE, string_value(&style));
            set_internal_field_from_raw_handle(&obj_handle, KEY_NUMERIC, string_value(&numeric));
            install_bound_instance_function_from_handle(
                &obj_handle,
                "format",
                crate::fn_info!(rtf_bound_format_thunk, 2; with_declared(2)),
                2,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "formatToParts",
                crate::fn_info!(rtf_bound_to_parts_thunk, 2; with_declared(2)),
                2,
            );
            install_bound_instance_function_from_handle(
                &obj_handle,
                "resolvedOptions",
                crate::fn_info!(rtf_bound_resolved_options_thunk, 0; with_declared(0)),
                0,
            );
        }
        KIND_PLURAL_RULES => {
            let obj = obj_handle.with_mut_ptr(|obj| {
                list_relative_plural::configure_plural_rules(obj, &options_handle)
            });
            obj_handle.set_raw_mut_ptr(obj);
        }
        KIND_DURATION_FORMAT => {
            obj_handle.with_mut_ptr(|obj| duration_format::configure(obj, opts.get_nanbox_f64()))
        }
        KIND_DISPLAY_NAMES => {
            obj_handle.with_mut_ptr(|obj| display_names::configure(obj, opts.get_nanbox_f64()))
        }
        _ => {}
    }

    let proto = closure_handle.with_const_ptr(constructor_target_prototype);
    if JSValue::from_bits(proto.to_bits()).is_pointer() {
        obj_handle.with_mut_ptr(|obj: *mut ObjectHeader| {
            object::prototype_chain::object_set_static_prototype(obj as usize, proto.to_bits())
        });
    }
    let instance = obj_handle.with_mut_ptr(|obj: *mut ObjectHeader| js_nanbox_pointer(obj as i64));
    // ChainNumberFormat / ChainDateTimeFormat only (see `chain_legacy_constructed`):
    // Intl.Collator ignores its this-value, so it is deliberately excluded.
    if matches!(kind, KIND_NUMBER | KIND_DATE_TIME) {
        if let Some(this_value) = closure_handle.with_const_ptr(|closure| {
            ctor_guard::chain_legacy_constructed(closure, this_handle.get_nanbox_f64(), instance)
        }) {
            return this_value;
        }
    }
    instance
}

mod constructor_thunks;
pub(super) use constructor_thunks::{
    collator_constructor_thunk, date_time_format_constructor_thunk, list_format_constructor_thunk,
    number_format_constructor_thunk, plural_rules_constructor_thunk,
    relative_time_format_constructor_thunk, segmenter_constructor_thunk,
};

fn supported_locales_array(locales: f64, options: f64) -> f64 {
    // `supportedLocalesOf(locales, options)`:
    //   1. requestedLocales = ? CanonicalizeLocaleList(locales)   ← runs FIRST,
    //      so a malformed locale errors before `options` is touched.
    //   2. SupportedLocales(..., options): when `options` is not undefined,
    //      `? ToObject(options)` (null → TypeError) then
    //      `? GetOption(options, "localeMatcher", …)` — an invalid localeMatcher
    //      is a RangeError even though the matcher choice does not affect Perry's
    //      lookup result.
    let requested = locales_from_value(locales);
    if !JSValue::from_bits(options.to_bits()).is_undefined() {
        // SupportedLocales step 1.a: ? ToObject(options). null throws; a
        // primitive is boxed so the localeMatcher read fires an Object.prototype
        // getter exactly once (options-toobject.js).
        let options = to_object_for_options(coerce_options_reject_null(options));
        let _ = enum_option_strict(
            options,
            "localeMatcher",
            &["lookup", "best fit"],
            "best fit",
        );
    }
    // BestAvailableLocale-filter the canonicalized request list: drop tags whose
    // primary language Perry can't service (e.g. `zxx`), keeping order + dedup.
    let mut arr = js_array_alloc(0);
    for locale in requested {
        if is_available_locale(&locale) {
            arr = js_array_push_f64(arr, string_value(&locale));
        }
    }
    js_nanbox_pointer(arr as i64)
}

extern "C" fn supported_locales_of_thunk(
    _closure: *const ClosureHeader,
    _this: closure::JsThis,
    rest: f64,
) -> f64 {
    supported_locales_array(rest_arg(rest, 0), rest_arg(rest, 1))
}

/// Set `proto[Symbol.toStringTag]` to `tag` (non-writable, non-enumerable,
/// configurable) so `Object.prototype.toString.call(instance)` yields
/// `[object <tag>]` — the ECMA-402 default for every `Intl.*` prototype.
fn set_proto_to_string_tag(proto: *mut ObjectHeader, tag: &str) {
    let sym = symbol::well_known_symbol("toStringTag");
    if sym.is_null() {
        return;
    }
    let tag_str = js_string_from_bytes(tag.as_ptr(), tag.len() as u32);
    unsafe {
        symbol::js_object_set_symbol_property(
            js_nanbox_pointer(proto as i64),
            f64::from_bits(JSValue::pointer(sym as *const u8).bits()),
            f64::from_bits(crate::js_nanbox_string(tag_str as i64).to_bits()),
        );
    }
    symbol::set_symbol_property_attrs(
        proto as usize,
        sym as usize,
        PropertyAttrs::new(false, false, true),
    );
}

pub use hooked::install_intl_namespace;
#[cfg(feature = "intl-namespace")]
pub(crate) use hooked::install_intl_namespace_feature;
pub(crate) use segmenter::install as install_intl_segmenter_feature;

/// The `Intl.*` members `install_intl_namespace` adds once the
/// `intl-namespace` install has filled its slot.
#[cfg(feature = "intl-namespace")]
fn install_intl_namespace_members(ns_obj: *mut ObjectHeader) {
    if ns_obj.is_null() {
        return;
    }
    // `Intl.getCanonicalLocales` / `Intl.supportedValuesOf` — plain namespace
    // functions (length 1 each).
    install_function(
        ns_obj,
        "getCanonicalLocales",
        crate::fn_info!(#[realm(Intl.getCanonicalLocales)] export crate::intl::locales::get_canonical_locales_thunk, 1; with_declared(1)),
        1,
    );
    install_function(
        ns_obj,
        "supportedValuesOf",
        crate::fn_info!(#[realm(Intl.supportedValuesOf)] export crate::intl::locales::supported_values_of_thunk, 1; with_declared(1)),
        1,
    );
    locale::install_locale(ns_obj);
    install_constructor(
        ns_obj,
        "NumberFormat",
        crate::fn_info!(#[realm(Intl.NumberFormat, kind = constructor, members = { supportedLocalesOf; })] export crate::intl::constructor_thunks::number_format_constructor_thunk, 1; with_rest(0)),
        0,
        &[
            (
                "formatToParts",
                crate::fn_info!(#[realm(Intl.NumberFormat.prototype.formatToParts)] export crate::intl::number_format::number_format_to_parts_thunk, 1; with_declared(1)),
                1,
            ),
            // `formatRange`/`formatRangeToParts` are plain (non-bound) prototype
            // methods (Intl.NumberFormat-v3): a detached reference loses `this`
            // and the `this_intl_object` guard throws, so they are installed on
            // the prototype only — never as own bound instance functions.
            (
                "formatRange",
                crate::fn_info!(number_format_range_thunk, 2; with_declared(2)),
                2,
            ),
            (
                "formatRangeToParts",
                crate::fn_info!(number_format_range_to_parts_thunk, 2; with_declared(2)),
                2,
            ),
            (
                "resolvedOptions",
                crate::fn_info!(#[realm(Intl.NumberFormat.prototype.resolvedOptions)] export crate::intl::number_format::number_format_resolved_options_thunk, 0; with_declared(0)),
                0,
            ),
        ],
        // `format` is an accessor (getter) per ECMA-402, not a plain method.
        &[(
            "format",
            crate::fn_info!(#[realm("Intl.NumberFormat.prototype.format.<get>", effects = { returns(islot(this, boundFormat)) })] export crate::intl::number_format::number_format_format_getter_thunk, 0; with_name("get format"), with_declared(0)),
        )],
    );
    install_constructor(
        ns_obj,
        "DateTimeFormat",
        crate::fn_info!(#[realm(Intl.DateTimeFormat, kind = constructor, members = { supportedLocalesOf; })] export crate::intl::constructor_thunks::date_time_format_constructor_thunk, 1; with_rest(0)),
        0,
        &[
            // `format` is an accessor (getter) per ECMA-402 §11.4.3 — see below.
            (
                "formatToParts",
                crate::fn_info!(#[realm(Intl.DateTimeFormat.prototype.formatToParts)] export crate::intl::date_collator::date_time_format_to_parts_thunk, 1; with_declared(1)),
                1,
            ),
            (
                "formatRange",
                crate::fn_info!(#[realm(Intl.DateTimeFormat.prototype.formatRange)] export crate::intl::date_collator::range::date_time_format_range_thunk, 2; with_declared(2)),
                2,
            ),
            (
                "formatRangeToParts",
                crate::fn_info!(#[realm(Intl.DateTimeFormat.prototype.formatRangeToParts)] export crate::intl::date_collator::range::date_time_format_range_to_parts_thunk, 2; with_declared(2)),
                2,
            ),
            (
                "resolvedOptions",
                crate::fn_info!(#[realm(Intl.DateTimeFormat.prototype.resolvedOptions)] export crate::intl::date_collator::date_time_format_resolved_options_thunk, 0; with_declared(0)),
                0,
            ),
        ],
        &[(
            "format",
            crate::fn_info!(#[realm("Intl.DateTimeFormat.prototype.format.<get>", effects = { returns(islot(this, boundFormat)) })] export crate::intl::date_collator::date_time_format_format_getter_thunk, 0; with_name("get format"), with_declared(0)),
        )],
    );
    install_constructor(
        ns_obj,
        "Collator",
        crate::fn_info!(#[realm(Intl.Collator, kind = constructor, members = { supportedLocalesOf; }, effects = { reads(elems(arg(0))); coerce(elems(arg(0)), ToPrimitive); reads(field(arg(1), usage), field(arg(1), localeMatcher), field(arg(1), collation), field(arg(1), numeric), field(arg(1), caseFirst), field(arg(1), sensitivity), field(arg(1), ignorePunctuation)); coerce(field(arg(1), usage), ToPrimitive); coerce(field(arg(1), localeMatcher), ToPrimitive); coerce(field(arg(1), collation), ToPrimitive); coerce(field(arg(1), caseFirst), ToPrimitive); coerce(field(arg(1), sensitivity), ToPrimitive); stores(fresh); returns(fresh(Intl.Collator.prototype, slots = {boundCompare: native("%CollatorCompare%")})) })] export crate::intl::constructor_thunks::collator_constructor_thunk, 1; with_rest(0)),
        0,
        &[(
            "resolvedOptions",
            crate::fn_info!(#[realm(Intl.Collator.prototype.resolvedOptions)] export crate::intl::date_collator::collator_resolved_options_thunk, 0; with_declared(0)),
            0,
        )],
        &[(
            "compare",
            crate::fn_info!(#[realm("Intl.Collator.prototype.compare.<get>", effects = { returns(islot(this, boundCompare)) })] export crate::intl::date_collator::collator_compare_getter_thunk, 0; with_name("get compare"), with_declared(0)),
        )],
    );
    install_constructor(
        ns_obj,
        "Segmenter",
        crate::fn_info!(#[realm(Intl.Segmenter, kind = constructor, members = { supportedLocalesOf; })] export crate::intl::constructor_thunks::segmenter_constructor_thunk, 1; with_rest(0)),
        0,
        &[
            (
                "segment",
                crate::fn_info!(#[realm(Intl.Segmenter.prototype.segment)] export crate::intl::segmenter::segmenter_segment_thunk, 1; with_declared(1)),
                1,
            ),
            (
                "resolvedOptions",
                crate::fn_info!(#[realm(Intl.Segmenter.prototype.resolvedOptions)] export crate::intl::segmenter::segmenter_resolved_options_thunk, 0; with_declared(0)),
                0,
            ),
        ],
        &[],
    );
    install_constructor(
        ns_obj,
        "ListFormat",
        crate::fn_info!(#[realm(Intl.ListFormat, kind = constructor, members = { supportedLocalesOf; })] export crate::intl::constructor_thunks::list_format_constructor_thunk, 1; with_rest(0)),
        0,
        &[
            (
                "format",
                crate::fn_info!(#[realm(Intl.ListFormat.prototype.format)] export crate::intl::list_relative_plural::list_format_format_thunk, 1; with_declared(1)),
                1,
            ),
            (
                "formatToParts",
                crate::fn_info!(#[realm(Intl.ListFormat.prototype.formatToParts)] export crate::intl::list_relative_plural::list_format_to_parts_thunk, 1; with_declared(1)),
                1,
            ),
            (
                "resolvedOptions",
                crate::fn_info!(#[realm(Intl.ListFormat.prototype.resolvedOptions)] export crate::intl::list_relative_plural::list_format_resolved_options_thunk, 0; with_declared(0)),
                0,
            ),
        ],
        &[],
    );
    install_constructor(
        ns_obj,
        "RelativeTimeFormat",
        crate::fn_info!(#[realm(Intl.RelativeTimeFormat, kind = constructor, members = { supportedLocalesOf; })] export crate::intl::constructor_thunks::relative_time_format_constructor_thunk, 1; with_rest(0)),
        0,
        &[
            (
                "format",
                crate::fn_info!(#[realm(Intl.RelativeTimeFormat.prototype.format)] export crate::intl::list_relative_plural::rtf_format_thunk, 2; with_declared(2)),
                2,
            ),
            (
                "formatToParts",
                crate::fn_info!(#[realm(Intl.RelativeTimeFormat.prototype.formatToParts)] export crate::intl::list_relative_plural::rtf_to_parts_thunk, 2; with_declared(2)),
                2,
            ),
            (
                "resolvedOptions",
                crate::fn_info!(#[realm(Intl.RelativeTimeFormat.prototype.resolvedOptions)] export crate::intl::list_relative_plural::rtf_resolved_options_thunk, 0; with_declared(0)),
                0,
            ),
        ],
        &[],
    );
    install_constructor(
        ns_obj,
        "PluralRules",
        crate::fn_info!(#[realm(Intl.PluralRules, kind = constructor, members = { supportedLocalesOf; })] export crate::intl::constructor_thunks::plural_rules_constructor_thunk, 1; with_rest(0)),
        0,
        &[
            (
                "select",
                crate::fn_info!(#[realm(Intl.PluralRules.prototype.select)] export crate::intl::list_relative_plural::plural_rules_select_thunk, 1; with_declared(1)),
                1,
            ),
            (
                "selectRange",
                crate::fn_info!(export crate::intl::list_relative_plural::plural_rules_select_range_thunk, 2; with_declared(2)),
                2,
            ),
            (
                "resolvedOptions",
                crate::fn_info!(#[realm(Intl.PluralRules.prototype.resolvedOptions)] export crate::intl::list_relative_plural::plural_rules_resolved_options_thunk, 0; with_declared(0)),
                0,
            ),
        ],
        &[],
    );
    install_constructor(
        ns_obj,
        "DurationFormat",
        crate::fn_info!(#[realm(Intl.DurationFormat, kind = constructor, members = { supportedLocalesOf; })] export crate::intl::duration_format::constructor_thunk, 1; with_rest(0)),
        0,
        &[
            (
                "format",
                crate::fn_info!(export crate::intl::duration_format::format_thunk, 1; with_declared(1)),
                1,
            ),
            (
                "formatToParts",
                crate::fn_info!(export crate::intl::duration_format::to_parts_thunk, 1; with_declared(1)),
                1,
            ),
            (
                "resolvedOptions",
                crate::fn_info!(export crate::intl::duration_format::resolved_options_thunk, 0; with_declared(0)),
                0,
            ),
        ],
        &[],
    );
    install_constructor(
        ns_obj,
        "DisplayNames",
        crate::fn_info!(#[realm(Intl.DisplayNames, kind = constructor, members = { supportedLocalesOf; }, spec = {length = 2}, emit = metadata(realm_intl_displaynames_metadata))] export crate::intl::display_names::constructor_thunk, 1; with_rest(0)),
        realm_intl_displaynames_metadata!(length),
        &[
            (
                "of",
                crate::fn_info!(#[realm(Intl.DisplayNames.prototype.of)] export crate::intl::display_names::of_thunk, 1; with_declared(1)),
                1,
            ),
            (
                "resolvedOptions",
                crate::fn_info!(#[realm(Intl.DisplayNames.prototype.resolvedOptions)] export crate::intl::display_names::resolved_options_thunk, 0; with_declared(0)),
                0,
            ),
        ],
        &[],
    );
}
