use super::*;

use crate::array::{js_array_alloc, js_array_push_f64};
use crate::closure::ClosureHeader;
use crate::object::{ObjectHeader, js_object_alloc};
use crate::value::{JSValue, js_nanbox_pointer};

/// Validate and canonicalize a `calendar` option per the Unicode Locale
/// Identifier `type` nonterminal: one or more `-`-joined segments, each 3–8
/// ASCII alphanumerics. Returns the lowercased + alias-resolved calendar ID, or
/// `None` if the input is malformed (the caller throws RangeError). Non-ASCII
/// input (e.g. capital dotted `İ`) fails the `is_ascii_alphanumeric` test, so it
/// is rejected rather than silently lowercased.
pub(crate) fn canonicalize_calendar_id(raw: &str) -> Option<String> {
    if raw.is_empty() {
        return None;
    }
    for segment in raw.split('-') {
        if segment.len() < 3
            || segment.len() > 8
            || !segment.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return None;
        }
    }
    let lower = raw.to_ascii_lowercase();
    // BCP-47 `-u-ca-` type aliases (TR35): deprecated IDs canonicalize to
    // their preferred form. Everything else passes through lowercased.
    let canonical = match lower.as_str() {
        "islamicc" => "islamic-civil",
        "ethiopic-amete-alem" => "ethioaa",
        other => other,
    };
    Some(canonical.to_string())
}

/// True when `tz` is a syntactically valid UTC-offset time-zone identifier for
/// `Intl.DateTimeFormat`: `±HH`, `±HHmm`, or `±HH:mm` with hour 00–23 and
/// minute 00–59. Sub-minute precision (seconds / fractions) is rejected, as are
/// 1-digit fields and mixed separators. Named zones (no leading sign) are not
/// the caller's concern — this is only consulted when `tz` begins with `+`/`-`.
pub(crate) fn is_valid_offset_time_zone(tz: &str) -> bool {
    let bytes = tz.as_bytes();
    if bytes.len() < 2 || (bytes[0] != b'+' && bytes[0] != b'-') {
        return false;
    }
    let rest = &bytes[1..];
    let hour_ok = |h: &[u8]| -> bool {
        h.len() == 2 && h.iter().all(|b| b.is_ascii_digit()) && {
            let v = (h[0] - b'0') * 10 + (h[1] - b'0');
            v <= 23
        }
    };
    let minute_ok = |m: &[u8]| -> bool {
        m.len() == 2 && m.iter().all(|b| b.is_ascii_digit()) && {
            let v = (m[0] - b'0') * 10 + (m[1] - b'0');
            v <= 59
        }
    };
    match rest.len() {
        2 => hour_ok(rest),
        4 => hour_ok(&rest[..2]) && minute_ok(&rest[2..]),
        5 => rest[2] == b':' && hour_ok(&rest[..2]) && minute_ok(&rest[3..]),
        _ => false,
    }
}

/// Canonicalize a *validated* offset time zone (`±HH`, `±HHmm`, `±HH:mm`) to the
/// `±HH:mm` form ECMA-402's FormatOffsetTimeZoneIdentifier emits. A zero offset
/// always normalizes to `+00:00` (the sign is forced positive, so `-00:00`
/// becomes `+00:00`). Assumes `is_valid_offset_time_zone(tz)` already passed.
pub(crate) fn canonicalize_offset_time_zone(tz: &str) -> String {
    let bytes = tz.as_bytes();
    let digits: Vec<u8> = bytes[1..]
        .iter()
        .copied()
        .filter(|b| b.is_ascii_digit())
        .collect();
    let hh = (digits[0] - b'0') * 10 + (digits[1] - b'0');
    let mm = if digits.len() == 4 {
        (digits[2] - b'0') * 10 + (digits[3] - b'0')
    } else {
        0
    };
    let sign = if hh == 0 && mm == 0 {
        '+'
    } else {
        bytes[0] as char
    };
    format!("{sign}{hh:02}:{mm:02}")
}

/// Drain a JS iterable into a `Vec<String>` per ECMA-402 StringListFromIterable:
/// step the iterator one value at a time and, on the FIRST non-String value,
/// IteratorClose (call the iterator's `return`) and throw a `TypeError`.
///
/// This must NOT pre-materialize the whole iterable: the abstract operation is
/// specified to stop at the first bad element (and close the iterator), so a
/// user iterator's `next` is called exactly as many times as the spec requires
/// — test262 `format/iterable-invalid.js` / `iterable-iteratorclose.js` assert
/// the observed `count` and that `return` fired.
pub(crate) fn collect_string_list(value: f64) -> Vec<String> {
    use crate::collection_iter::{is_null_or_undefined, iterator_close, iterator_next_value};
    // StringListFromIterable step 1: `undefined` is an empty list. Perry also
    // treats `null` as empty here (a ListFormat `format()`/`formatToParts()`
    // with no list), preserving the prior lenient behaviour.
    if is_null_or_undefined(value) {
        return Vec::new();
    }
    // GetIterator(iterable): a non-iterable throws TypeError.
    // The record is held across `next` and `return`, both user code.
    let scope = crate::gc::RuntimeHandleScope::new();
    let iter = scope.root_nanbox_f64(crate::symbol::js_get_iterator(value));
    let next = scope.root_nanbox_f64(crate::collection_iter::iterator_next_method(
        iter.get_nanbox_f64(),
    ));
    let mut out = Vec::new();
    while let Some(element) = iterator_next_value(iter.get_nanbox_f64(), next.get_nanbox_f64()) {
        if !JSValue::from_bits(element.to_bits()).is_any_string() {
            // IteratorClose(iteratorRecord, error): run `return`, then throw.
            iterator_close(iter.get_nanbox_f64());
            throw_type_error("Iterable yielded a non-string value for Intl.ListFormat");
        }
        out.push(string_from_string_value(element).unwrap_or_default());
    }
    out
}

/// en-US `listPattern` connectors as `(pair, middle, last)` separators, where
/// `pair` joins a 2-element list, `middle` joins all but the final boundary of a
/// 3+-element list, and `last` joins the final boundary.
pub(crate) fn list_separators(
    locale: &str,
    list_type: &str,
    style: &str,
) -> (&'static str, &'static str, &'static str) {
    // Spanish (`es`) `unit` list patterns (CLDR): the last boundary joins with
    // " y " for long, but 3+-element short/narrow lists are comma/space-joined
    // like the base. The 2-element `pair` uses " y " for long AND short.
    // (The "y" -> "e" euphonic rule before /i/ words is not exercised here.)
    if list_type == "unit" && (locale == "es" || locale.starts_with("es-")) {
        match style {
            "long" => return (" y ", ", ", " y "),
            "short" => return (" y ", ", ", ", "),
            // narrow: space-joined, identical to the base — fall through.
            _ => {}
        }
    }
    match list_type {
        "unit" => {
            if style == "narrow" {
                (" ", " ", " ")
            } else {
                (", ", ", ", ", ")
            }
        }
        "disjunction" => (" or ", ", ", ", or "),
        // conjunction (default)
        _ => match style {
            "short" => (" & ", ", ", ", & "),
            "narrow" => (", ", ", ", ", "),
            _ => (" and ", ", ", ", and "),
        },
    }
}

pub(crate) fn list_format_parts(
    locale: &str,
    items: &[String],
    list_type: &str,
    style: &str,
) -> Vec<(&'static str, String)> {
    #[cfg(feature = "intl-full-data")]
    if let Some(parts) = super::list_data::list_parts(locale, items, list_type, style) {
        return parts;
    }
    let (pair, middle, last) = list_separators(locale, list_type, style);
    let mut parts: Vec<(&'static str, String)> = Vec::new();
    let n = items.len();
    if n == 0 {
        return parts;
    }
    if n == 1 {
        parts.push(("element", items[0].clone()));
        return parts;
    }
    if n == 2 {
        parts.push(("element", items[0].clone()));
        parts.push(("literal", pair.to_string()));
        parts.push(("element", items[1].clone()));
        return parts;
    }
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            let sep = if i == n - 1 { last } else { middle };
            parts.push(("literal", sep.to_string()));
        }
        parts.push(("element", item.clone()));
    }
    parts
}

pub(crate) fn list_format_instance_parts(
    obj: *const ObjectHeader,
    value: f64,
) -> Vec<(&'static str, String)> {
    let items = collect_string_list(value);
    let locale = get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string());
    let list_type = get_string_field(obj, KEY_TYPE).unwrap_or_else(|| "conjunction".to_string());
    let style = get_string_field(obj, KEY_LF_STYLE).unwrap_or_else(|| "long".to_string());
    list_format_parts(&locale, &items, &list_type, &style)
}

pub(crate) extern "C" fn list_format_format_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let obj = this_intl_object(this, "format", KIND_LIST_FORMAT);
    string_value(
        &list_format_instance_parts(obj, value)
            .iter()
            .map(|(_, v)| v.as_str())
            .collect::<String>(),
    )
}

pub(crate) extern "C" fn list_format_bound_format_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let obj = captured_intl_object(closure, "format", KIND_LIST_FORMAT);
    string_value(
        &list_format_instance_parts(obj, value)
            .iter()
            .map(|(_, v)| v.as_str())
            .collect::<String>(),
    )
}

pub(crate) extern "C" fn list_format_to_parts_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let obj = this_intl_object(this, "formatToParts", KIND_LIST_FORMAT);
    parts_to_js_array(&list_format_instance_parts(obj, value))
}

pub(crate) extern "C" fn list_format_bound_to_parts_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let obj = captured_intl_object(closure, "formatToParts", KIND_LIST_FORMAT);
    parts_to_js_array(&list_format_instance_parts(obj, value))
}

pub(crate) fn list_format_resolved_options_object(obj: *const ObjectHeader) -> f64 {
    let out = js_object_alloc(0, 3);
    set_field(
        out,
        "locale",
        string_value(&get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string())),
    );
    set_field(
        out,
        "type",
        string_value(&get_string_field(obj, KEY_TYPE).unwrap_or_else(|| "conjunction".to_string())),
    );
    set_field(
        out,
        "style",
        string_value(&get_string_field(obj, KEY_LF_STYLE).unwrap_or_else(|| "long".to_string())),
    );
    js_nanbox_pointer(out as i64)
}

pub(crate) extern "C" fn list_format_resolved_options_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let obj = this_intl_object(this, "resolvedOptions", KIND_LIST_FORMAT);
    list_format_resolved_options_object(obj)
}

pub(crate) extern "C" fn list_format_bound_resolved_options_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let obj = captured_intl_object(closure, "resolvedOptions", KIND_LIST_FORMAT);
    list_format_resolved_options_object(obj)
}

// ---- Intl.RelativeTimeFormat ----------------------------------------------

const RTF_SINGULAR_UNITS: &[&str] = &[
    "second", "minute", "hour", "day", "week", "month", "quarter", "year",
];

/// Normalize a RelativeTimeFormat unit argument (singular or plural) to its
/// singular sanctioned form, or `None` if unrecognized (caller raises RangeError).
pub(crate) fn rtf_singular_unit(unit: &str) -> Option<&'static str> {
    // The sanctioned units are case-sensitive (ECMA-402 IsSanctionedSingularUnit):
    // `"second"`/`"seconds"` are accepted, `"SECOND"` is not (format/unit-invalid.js).
    let candidate = unit.strip_suffix('s').unwrap_or(unit);
    RTF_SINGULAR_UNITS.iter().copied().find(|u| *u == candidate)
}

/// en-US CLDR relative word form for `numeric: "auto"` when one exists for
/// `(value, unit, style)`. Returns a single full phrase (e.g. `"yesterday"`,
/// `"last week"`); `None` means fall through to the numeric form. Only the
/// discrete integer values that CLDR actually names for en are covered —
/// everything else (including non-integers and |value| > 1) stays numeric.
///
/// `style` is `"long"` / `"short"` / `"narrow"`; short and narrow differ from
/// long for `week`/`month`/`quarter`/`year` abbreviations (`wk.` / `mo.` /
/// `qtr.` / `yr.`), matching ICU en.
fn rtf_auto_word(value: f64, unit: &str, style: &str) -> Option<&'static str> {
    // Auto forms apply only to exact integers. `0.0` is fine; `0.5` is not.
    if value.fract() != 0.0 {
        return None;
    }
    let n = value as i64;
    let shortish = style == "short" || style == "narrow";
    match (unit, n) {
        ("second", 0) => Some("now"),
        ("minute", 0) => Some("this minute"),
        ("hour", 0) => Some("this hour"),
        ("day", -1) => Some("yesterday"),
        ("day", 0) => Some("today"),
        ("day", 1) => Some("tomorrow"),
        ("week", -1) => Some(if shortish { "last wk." } else { "last week" }),
        ("week", 0) => Some(if shortish { "this wk." } else { "this week" }),
        ("week", 1) => Some(if shortish { "next wk." } else { "next week" }),
        ("month", -1) => Some(if shortish { "last mo." } else { "last month" }),
        ("month", 0) => Some(if shortish { "this mo." } else { "this month" }),
        ("month", 1) => Some(if shortish { "next mo." } else { "next month" }),
        ("quarter", -1) => Some(if shortish {
            "last qtr."
        } else {
            "last quarter"
        }),
        ("quarter", 0) => Some(if shortish {
            "this qtr."
        } else {
            "this quarter"
        }),
        ("quarter", 1) => Some(if shortish {
            "next qtr."
        } else {
            "next quarter"
        }),
        ("year", -1) => Some(if shortish { "last yr." } else { "last year" }),
        ("year", 0) => Some(if shortish { "this yr." } else { "this year" }),
        ("year", 1) => Some(if shortish { "next yr." } else { "next year" }),
        _ => None,
    }
}

fn intl_language(locale: &str) -> &str {
    locale.split(['-', '_']).next().unwrap_or(locale)
}

fn polish_plural(value: f64) -> &'static str {
    let abs = value.abs();
    if abs.fract() != 0.0 {
        return "other";
    }
    let i = abs as u64;
    if i == 1 {
        "one"
    } else if matches!(i % 10, 2..=4) && !matches!(i % 100, 12..=14) {
        "few"
    } else {
        "many"
    }
}

fn polish_unit(unit: &str, style: &str, category: &str) -> &'static str {
    if style != "long" {
        return match (style, unit, category) {
            ("narrow", "second", _) => "s",
            (_, "second", _) => "sek.",
            (_, "minute", _) => "min",
            ("narrow", "hour", _) => "g.",
            (_, "hour", _) => "godz.",
            (_, "day", "one") => "dzień",
            (_, "day", "other") => "dnia",
            (_, "day", _) => "dni",
            (_, "week", "one") => "tydz.",
            (_, "week", "other") => "tyg.",
            (_, "week", _) => "tyg.",
            (_, "month", _) => "mies.",
            (_, "quarter", _) => "kw.",
            (_, "year", "one") => "rok",
            (_, "year", "few") => "lata",
            (_, "year", "other") => "roku",
            (_, "year", _) => "lat",
            _ => "",
        };
    }
    match (unit, category) {
        ("second", "one") => "sekundę",
        ("second", "few" | "other") => "sekundy",
        ("second", _) => "sekund",
        ("minute", "one") => "minutę",
        ("minute", "few" | "other") => "minuty",
        ("minute", _) => "minut",
        ("hour", "one") => "godzinę",
        ("hour", "few" | "other") => "godziny",
        ("hour", _) => "godzin",
        ("day", "one") => "dzień",
        ("day", "other") => "dnia",
        ("day", _) => "dni",
        ("week", "one") => "tydzień",
        ("week", "few") => "tygodnie",
        ("week", "other") => "tygodnia",
        ("week", _) => "tygodni",
        ("month", "one") => "miesiąc",
        ("month", "few") => "miesiące",
        ("month", "other") => "miesiąca",
        ("month", _) => "miesięcy",
        ("quarter", "one") => "kwartał",
        ("quarter", "few") => "kwartały",
        ("quarter", "other") => "kwartału",
        ("quarter", _) => "kwartałów",
        ("year", "one") => "rok",
        ("year", "few") => "lata",
        ("year", "other") => "roku",
        ("year", _) => "lat",
        _ => "",
    }
}

fn english_unit(unit: &str, style: &str, singular: bool) -> String {
    if style == "long" {
        return if singular {
            unit.to_string()
        } else {
            format!("{unit}s")
        };
    }
    match (unit, singular) {
        ("second", _) => "sec.".to_string(),
        ("minute", _) => "min.".to_string(),
        ("hour", _) => "hr.".to_string(),
        ("day", true) => "day".to_string(),
        ("day", false) => "days".to_string(),
        ("week", _) => "wk.".to_string(),
        ("month", _) => "mo.".to_string(),
        ("quarter", true) => "qtr.".to_string(),
        ("quarter", false) => "qtrs.".to_string(),
        ("year", _) => "yr.".to_string(),
        _ => unit.to_string(),
    }
}

/// Build relative-time parts around the shared NumberFormat rendering core.
/// This keeps digit substitution, grouping, separators, and typed number parts
/// identical to `new Intl.NumberFormat(locale).formatToParts(value)`.
pub(crate) fn rtf_parts(
    value: f64,
    unit: &str,
    numeric: &str,
    style: &str,
    locale: &str,
    numbering_system: &str,
) -> Vec<(&'static str, String)> {
    #[cfg(feature = "intl-full-data")]
    if let Some(parts) =
        super::relative_data::relative_parts(value, unit, numeric, style, locale, numbering_system)
    {
        return parts;
    }
    let language = intl_language(locale);
    if language == "en"
        && numeric == "auto"
        && let Some(word) = rtf_auto_word(value, unit, style)
    {
        return vec![("literal", word.to_string())];
    }
    let abs = value.abs();
    let mut resolved = nf_resolved_default(locale);
    resolved.numbering_system = numbering_system.to_string();
    if language == "pl" {
        resolved.use_grouping = "min2".to_string();
    }
    let number_parts = number_parts_from_resolved(&resolved, &abs.into());
    // The unit form follows the plural category of the number as rendered
    // (CLDR rules on the formatted operands, as ICU's relative-time formatter
    // selects it), not of the raw value.
    let category = rendered_plural_category(locale, &number_parts).unwrap_or_else(|| {
        if language == "pl" {
            polish_plural(abs)
        } else {
            plural_select_en(abs, false)
        }
    });
    let unit_display = if language == "pl" {
        polish_unit(unit, style, category).to_string()
    } else {
        english_unit(unit, style, category == "one")
    };
    let past = value.is_sign_negative();
    let mut parts: Vec<(&'static str, String)> = Vec::new();
    if language == "pl" {
        if !past {
            parts.push(("literal", "za ".to_string()));
        }
        parts.extend(number_parts);
        parts.push((
            "literal",
            if past {
                format!(" {unit_display} temu")
            } else {
                format!(" {unit_display}")
            },
        ));
    } else {
        if !past {
            parts.push(("literal", "in ".to_string()));
        }
        parts.extend(number_parts);
        parts.push((
            "literal",
            if past {
                format!(" {unit_display} ago")
            } else {
                format!(" {unit_display}")
            },
        ));
    }
    parts
}

/// Cardinal plural category of a rendered number (`formatToParts` segments):
/// the integer and fraction digits are reassembled into the decimal string the
/// CLDR operands are read from. `None` without plural data.
fn rendered_plural_category(
    locale: &str,
    parts: &[(&'static str, String)],
) -> Option<&'static str> {
    #[cfg(feature = "intl-full-data")]
    {
        let mut digits = String::new();
        let mut fraction = String::new();
        for (kind, value) in parts {
            match *kind {
                "integer" => digits.push_str(value),
                "fraction" => fraction.push_str(value),
                _ => {}
            }
        }
        if !digits.chars().all(|c| c.is_ascii_digit())
            || !fraction.chars().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        if !fraction.is_empty() {
            digits.push('.');
            digits.push_str(&fraction);
        }
        super::plural_data::select(locale, false, &digits, 0)
    }
    #[cfg(not(feature = "intl-full-data"))]
    {
        let _ = (locale, parts);
        None
    }
}

/// Shared steps of `format`/`formatToParts`: `value = ? ToNumber(value)` (a
/// Symbol or BigInt throws TypeError; an object's `valueOf` is honoured), then
/// `unit = ? ToString(unit)`, then the RangeError guards for a non-finite value
/// or an unsanctioned unit. Reads the instance's `[[Numeric]]` / `[[Style]]`
/// slots so `numeric: "auto"` can select CLDR word forms (#6960). Returns the
/// rendered parts together with the resolved singular `unit` (the `[[Unit]]`
/// field formatToParts attaches — omitted for pure-literal auto words).
pub(crate) fn rtf_instance_parts_and_unit(
    obj: *const ObjectHeader,
    value: f64,
    unit_arg: f64,
) -> (Vec<(&'static str, String)>, &'static str) {
    // Read `[[Numeric]]` / `[[Style]]` before ToNumber/ToString: those ops can
    // invoke user `valueOf`/`toString`/`Symbol.toPrimitive`, which may allocate
    // and evacuate `obj`. The slots are immutable after construction, so
    // reading them first is observationally identical and keeps `obj` from
    // being held as a raw pointer across a GC-capable call (#6960 / CodeRabbit).
    let numeric = get_string_field(obj, KEY_NUMERIC).unwrap_or_else(|| "always".to_string());
    let style = get_string_field(obj, KEY_RTF_STYLE).unwrap_or_else(|| "long".to_string());
    let locale = get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string());
    let numbering_system =
        get_string_field(obj, KEY_RTF_NUMBERING).unwrap_or_else(|| "latn".to_string());
    // ToNumber: a Symbol/BigInt value throws TypeError *before* the finite-ness
    // RangeError (format/value-symbol.js); an object's valueOf is invoked.
    let number = crate::builtins::js_number_coerce(value);
    // ToString(unit): a Symbol throws TypeError (before the RangeError enum
    // guard), matching ECMA-262 ToString — format/unit-invalid.js.
    if unsafe { crate::symbol::js_is_symbol(unit_arg) != 0 } {
        throw_type_error("Cannot convert a Symbol value to a string");
    }
    let unit_str = value_to_string(unit_arg);
    if !number.is_finite() {
        #[cfg(not(feature = "intl-full-data"))]
        throw_range_error("Value need to be finite number for Intl.RelativeTimeFormat.format()");
        #[cfg(feature = "intl-full-data")]
        throw_range_error(
            "Value need to be finite number for Intl.RelativeTimeFormat.prototype.format()",
        );
    }
    let Some(unit) = rtf_singular_unit(&unit_str) else {
        #[cfg(not(feature = "intl-full-data"))]
        throw_range_error(&format!(
            "Value {unit_str} out of range for Intl.RelativeTimeFormat.format() unit"
        ));
        #[cfg(feature = "intl-full-data")]
        throw_range_error(&format!(
            "Invalid unit argument for Intl.RelativeTimeFormat.prototype.format() '{unit_str}'"
        ));
    };
    (
        rtf_parts(number, unit, &numeric, &style, &locale, &numbering_system),
        unit,
    )
}

pub(crate) fn rtf_instance_parts(
    obj: *const ObjectHeader,
    value: f64,
    unit_arg: f64,
) -> Vec<(&'static str, String)> {
    rtf_instance_parts_and_unit(obj, value, unit_arg).0
}

/// Build the `formatToParts` array, attaching the `[[Unit]]` field to every part
/// derived from the formatted number (i.e. every non-`"literal"` part) per
/// FormatRelativeTimeToParts (formatToParts/result-type.js).
fn rtf_parts_to_js_array(parts: &[(&'static str, String)], unit: &str) -> f64 {
    let mut arr = js_array_alloc(parts.len() as u32);
    for (ty, val) in parts {
        let obj = js_object_alloc(0, 3);
        set_field(obj, "type", string_value(ty));
        set_field(obj, "value", string_value(val));
        if *ty != "literal" {
            set_field(obj, "unit", string_value(unit));
        }
        arr = js_array_push_f64(arr, js_nanbox_pointer(obj as i64));
    }
    js_nanbox_pointer(arr as i64)
}

pub(crate) extern "C" fn rtf_format_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
    unit: f64,
) -> f64 {
    let obj = this_intl_object(this, "format", KIND_RELATIVE_TIME);
    string_value(
        &rtf_instance_parts(obj, value, unit)
            .iter()
            .map(|(_, v)| v.as_str())
            .collect::<String>(),
    )
}

pub(crate) extern "C" fn rtf_bound_format_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    unit: f64,
) -> f64 {
    let obj = captured_intl_object(closure, "format", KIND_RELATIVE_TIME);
    string_value(
        &rtf_instance_parts(obj, value, unit)
            .iter()
            .map(|(_, v)| v.as_str())
            .collect::<String>(),
    )
}

pub(crate) extern "C" fn rtf_to_parts_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
    unit: f64,
) -> f64 {
    let obj = this_intl_object(this, "formatToParts", KIND_RELATIVE_TIME);
    let (parts, unit) = rtf_instance_parts_and_unit(obj, value, unit);
    rtf_parts_to_js_array(&parts, unit)
}

pub(crate) extern "C" fn rtf_bound_to_parts_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    unit: f64,
) -> f64 {
    let obj = captured_intl_object(closure, "formatToParts", KIND_RELATIVE_TIME);
    let (parts, unit) = rtf_instance_parts_and_unit(obj, value, unit);
    rtf_parts_to_js_array(&parts, unit)
}

pub(crate) fn rtf_resolved_options_object(obj: *const ObjectHeader) -> f64 {
    let out = js_object_alloc(0, 4);
    set_field(
        out,
        "locale",
        string_value(&get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string())),
    );
    set_field(
        out,
        "style",
        string_value(&get_string_field(obj, KEY_RTF_STYLE).unwrap_or_else(|| "long".to_string())),
    );
    set_field(
        out,
        "numeric",
        string_value(&get_string_field(obj, KEY_NUMERIC).unwrap_or_else(|| "always".to_string())),
    );
    set_field(
        out,
        "numberingSystem",
        string_value(
            &get_string_field(obj, KEY_RTF_NUMBERING).unwrap_or_else(|| "latn".to_string()),
        ),
    );
    js_nanbox_pointer(out as i64)
}

pub(crate) extern "C" fn rtf_resolved_options_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let obj = this_intl_object(this, "resolvedOptions", KIND_RELATIVE_TIME);
    rtf_resolved_options_object(obj)
}

pub(crate) extern "C" fn rtf_bound_resolved_options_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let obj = captured_intl_object(closure, "resolvedOptions", KIND_RELATIVE_TIME);
    rtf_resolved_options_object(obj)
}

// ---- Intl.PluralRules ------------------------------------------------------

fn plural_digit_integer(number: f64, min: f64, max: f64) -> Option<f64> {
    (number.is_finite() && number >= min && number <= max).then(|| number.floor())
}

fn plural_digit_option(options: f64, key: &str, min: f64, max: f64) -> Option<f64> {
    let value = get_option_value(options, key);
    if JSValue::from_bits(value.to_bits()).is_undefined() {
        return None;
    }
    let number = crate::builtins::js_number_coerce(value);
    let Some(integer) = plural_digit_integer(number, min, max) else {
        throw_range_error(&format!(
            "Value {number} out of range for Intl.PluralRules options property {key}"
        ));
    };
    Some(integer)
}

pub(super) fn configure_plural_rules(
    obj: *mut ObjectHeader,
    options_handle: &crate::gc::RuntimeHandle<'_>,
) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_raw_mut_ptr(obj);
    // `? GetOptionsObject(options)`, then GetOption in the exact order asserted
    // by constructor-option-read-order.js. Every read reloads the rooted Proxy:
    // its getter appends to a JS array and can therefore move both arguments and
    // the partially initialized result during GC.
    let _ = get_options_object(options_handle.get_nanbox_f64());
    let _ = enum_option_strict(
        options_handle.get_nanbox_f64(),
        "localeMatcher",
        &["lookup", "best fit"],
        "best fit",
    );
    let pr_type = enum_option_strict(
        options_handle.get_nanbox_f64(),
        "type",
        &["cardinal", "ordinal"],
        "cardinal",
    );
    set_internal_field_from_raw_handle(&obj_handle, KEY_TYPE, string_value(&pr_type));
    let notation = enum_option_strict(
        options_handle.get_nanbox_f64(),
        "notation",
        &["standard", "scientific", "engineering", "compact"],
        "standard",
    );
    let compact_display = enum_option_strict(
        options_handle.get_nanbox_f64(),
        "compactDisplay",
        &["short", "long"],
        "short",
    );
    set_internal_field_from_raw_handle(&obj_handle, KEY_PR_NOTATION, string_value(&notation));
    if notation == "compact" {
        set_internal_field_from_raw_handle(
            &obj_handle,
            KEY_PR_COMPACT_DISPLAY,
            string_value(&compact_display),
        );
    }
    let min_int = plural_digit_option(
        options_handle.get_nanbox_f64(),
        "minimumIntegerDigits",
        1.0,
        21.0,
    )
    .unwrap_or(1.0);
    let min_frac_read = plural_digit_option(
        options_handle.get_nanbox_f64(),
        "minimumFractionDigits",
        0.0,
        100.0,
    );
    let max_frac_read = plural_digit_option(
        options_handle.get_nanbox_f64(),
        "maximumFractionDigits",
        0.0,
        100.0,
    );
    let min_sig = plural_digit_option(
        options_handle.get_nanbox_f64(),
        "minimumSignificantDigits",
        1.0,
        21.0,
    );
    let max_sig = plural_digit_option(
        options_handle.get_nanbox_f64(),
        "maximumSignificantDigits",
        1.0,
        21.0,
    );
    let _ = get_option_value(options_handle.get_nanbox_f64(), "roundingIncrement");
    let _ = get_option_value(options_handle.get_nanbox_f64(), "roundingMode");
    let _ = get_option_value(options_handle.get_nanbox_f64(), "roundingPriority");
    let _ = get_option_value(options_handle.get_nanbox_f64(), "trailingZeroDisplay");
    set_internal_field_from_raw_handle(&obj_handle, KEY_PR_MIN_INT, min_int);
    if min_sig.is_some() || max_sig.is_some() {
        let min_sig = min_sig.unwrap_or(1.0);
        let max_sig = max_sig.unwrap_or(21.0);
        if max_sig < min_sig {
            throw_range_error(
                "maximumSignificantDigits is below minimumSignificantDigits for Intl.PluralRules",
            );
        }
        set_internal_field_from_raw_handle(&obj_handle, KEY_PR_USE_SIG, bool_value(true));
        set_internal_field_from_raw_handle(&obj_handle, KEY_PR_MIN_SIG, min_sig);
        set_internal_field_from_raw_handle(&obj_handle, KEY_PR_MAX_SIG, max_sig);
    } else {
        set_internal_field_from_raw_handle(&obj_handle, KEY_PR_USE_SIG, bool_value(false));
        let min_frac = min_frac_read.unwrap_or(0.0);
        let max_frac = max_frac_read.unwrap_or_else(|| min_frac.max(3.0));
        if max_frac < min_frac {
            throw_range_error(
                "maximumFractionDigits is below minimumFractionDigits for Intl.PluralRules",
            );
        }
        set_internal_field_from_raw_handle(&obj_handle, KEY_PR_MIN_FRAC, min_frac);
        set_internal_field_from_raw_handle(&obj_handle, KEY_PR_MAX_FRAC, max_frac);
    }
    obj_handle.with_mut_ptr(|obj| {
        install_bound_instance_function(
            obj,
            "select",
            crate::fn_info!(export crate::intl::list_relative_plural::plural_rules_bound_select_thunk, 1; with_declared(1)),
            1,
        )
    });
    obj_handle
        .with_mut_ptr(|obj| install_function(obj, "selectRange", instance_select_range_info(), 2));
    let (_, obj) = obj_handle.across_mut::<ObjectHeader, _>(|| {
        obj_handle.with_mut_ptr(|obj| {
            install_bound_instance_function(
                obj,
                "resolvedOptions",
                crate::fn_info!(export crate::intl::list_relative_plural::plural_rules_bound_resolved_options_thunk, 0; with_declared(0)),
                0,
            )
        })
    });
    obj
}

/// en plural-category selection. Cardinal: `i == 1 && v == 0` → "one". Ordinal
/// (UTS #35 en ordinal rules): 1st→"one", 2nd→"two", 3rd→"few", else "other".
pub(crate) fn plural_select_en(n: f64, is_ordinal: bool) -> &'static str {
    if !n.is_finite() {
        return "other";
    }
    let abs = n.abs();
    if !is_ordinal {
        return if abs == 1.0 { "one" } else { "other" };
    }
    if abs.fract() != 0.0 {
        return "other";
    }
    let i = abs as u64;
    let m10 = i % 10;
    let m100 = i % 100;
    if m10 == 1 && m100 != 11 {
        "one"
    } else if m10 == 2 && m100 != 12 {
        "two"
    } else if m10 == 3 && m100 != 13 {
        "few"
    } else {
        "other"
    }
}

/// `resolvedOptions().pluralCategories`: CLDR data when linked, else the
/// built-in tables below.
pub(crate) fn plural_categories(locale: &str, is_ordinal: bool) -> Vec<&'static str> {
    #[cfg(feature = "intl-full-data")]
    if let Some(categories) = super::plural_data::categories(locale, is_ordinal) {
        return categories;
    }
    builtin_plural_categories(locale, is_ordinal).to_vec()
}

fn builtin_plural_categories(locale: &str, is_ordinal: bool) -> &'static [&'static str] {
    if is_ordinal {
        return if intl_language(locale) == "en" {
            &["one", "two", "few", "other"]
        } else {
            &["other"]
        };
    }
    match intl_language(locale) {
        "ar" => &["zero", "one", "two", "few", "many", "other"],
        "fa" | "en" => &["one", "other"],
        "fr" => &["one", "many", "other"],
        "gv" => &["one", "two", "few", "many", "other"],
        "ko" => &["other"],
        "sl" => &["one", "two", "few", "other"],
        _ => &["one", "other"],
    }
}

fn plural_category(language: &str, is_ordinal: bool, notation: &str, n: f64) -> &'static str {
    if is_ordinal {
        return if language == "en" {
            plural_select_en(n, true)
        } else {
            "other"
        };
    }
    if !n.is_finite() {
        return "other";
    }
    let abs = n.abs();
    if language == "fr" {
        return if abs < 2.0 {
            "one"
        } else if (notation == "compact" && abs >= 1_000_000.0)
            || (abs.fract() == 0.0 && abs != 0.0 && abs % 1_000_000.0 == 0.0)
        {
            "many"
        } else {
            "other"
        };
    }
    let integer = abs.fract() == 0.0;
    let i = abs as u64;
    match language {
        "ar" if abs == 0.0 => "zero",
        "ar" if abs == 1.0 => "one",
        "ar" if abs == 2.0 => "two",
        "ar" if integer && matches!(i % 100, 3..=10) => "few",
        "ar" if integer && matches!(i % 100, 11..=99) => "many",
        "ar" => "other",
        "fa" if i == 0 || abs == 1.0 => "one",
        "fa" => "other",
        "gv" if !integer => "many",
        "gv" if i % 10 == 1 => "one",
        "gv" if i % 10 == 2 => "two",
        "gv" if matches!(i % 100, 0 | 20 | 40 | 60 | 80) => "few",
        "gv" => "other",
        "ko" => "other",
        "sl" if integer && i % 100 == 1 => "one",
        "sl" if integer && i % 100 == 2 => "two",
        "sl" if !integer || matches!(i % 100, 3..=4) => "few",
        "sl" => "other",
        _ => plural_select_en(n, false),
    }
}

pub(crate) fn plural_rules_select(obj: *const ObjectHeader, value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_const_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let is_ordinal = get_string_field_from_raw_handle(&obj, KEY_TYPE).as_deref() == Some("ordinal");
    let locale =
        get_string_field_from_raw_handle(&obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string());
    let notation = get_string_field_from_raw_handle(&obj, KEY_PR_NOTATION)
        .unwrap_or_else(|| "standard".to_string());
    let n = crate::builtins::js_number_coerce(value.get_nanbox_f64());
    #[cfg(feature = "intl-full-data")]
    if n.is_finite() {
        let (digits, exponent) = plural_operand_digits(&obj, n.abs(), &notation);
        if let Some(category) = super::plural_data::select(&locale, is_ordinal, &digits, exponent) {
            return string_value(category);
        }
    }
    let language = intl_language(&locale);
    string_value(plural_category(language, is_ordinal, &notation, n))
}

/// The own `selectRange` of a PluralRules instance: the exact record a native
/// host authenticates (`intl::host_auth`).
pub(crate) fn instance_select_range_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm(Intl.PluralRules.prototype.selectRange)] plural_rules_select_range_thunk, 2; with_declared(2))
}

pub(crate) extern "C" fn plural_rules_select_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let obj = this_intl_object(this, "select", KIND_PLURAL_RULES);
    plural_rules_select(obj, value)
}

pub(crate) extern "C" fn plural_rules_bound_select_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let obj = captured_intl_object(closure, "select", KIND_PLURAL_RULES);
    plural_rules_select(obj, value)
}

pub(crate) extern "C" fn plural_rules_select_range_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    start: f64,
    end: f64,
) -> f64 {
    let obj = this_intl_object(this, "selectRange", KIND_PLURAL_RULES);
    plural_select_range(obj, start, end)
}

pub(crate) fn plural_select_range(obj: *const ObjectHeader, start: f64, end: f64) -> f64 {
    // PluralRules.prototype.selectRange(start, end): a `undefined` endpoint is a
    // TypeError (step 3), evaluated *before* the `? ToNumber` coercions — and
    // ToNumber itself throws TypeError for a Symbol (selectRange/
    // undefined-arguments-throws.js, argument-tonumber-throws.js).
    if JSValue::from_bits(start.to_bits()).is_undefined()
        || JSValue::from_bits(end.to_bits()).is_undefined()
    {
        throw_type_error("Intl.PluralRules.prototype.selectRange: start and end must be defined");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    #[cfg(feature = "intl-full-data")]
    let obj = scope.root_raw_const_ptr(obj);
    let end = scope.root_nanbox_f64(end);
    let s = crate::builtins::js_number_coerce(start);
    let e = crate::builtins::js_number_coerce(end.get_nanbox_f64());
    if s.is_nan() || e.is_nan() {
        throw_range_error("Invalid values for Intl.PluralRules.selectRange()");
    }
    #[cfg(feature = "intl-full-data")]
    if s.is_finite() && e.is_finite() {
        let is_ordinal =
            get_string_field_from_raw_handle(&obj, KEY_TYPE).as_deref() == Some("ordinal");
        let locale = get_string_field_from_raw_handle(&obj, KEY_LOCALE)
            .unwrap_or_else(|| "en-US".to_string());
        let notation = get_string_field_from_raw_handle(&obj, KEY_PR_NOTATION)
            .unwrap_or_else(|| "standard".to_string());
        let (start_digits, _) = plural_operand_digits(&obj, s.abs(), &notation);
        let (end_digits, _) = plural_operand_digits(&obj, e.abs(), &notation);
        if let Some(category) =
            super::plural_data::select_range(&locale, is_ordinal, &start_digits, &end_digits)
        {
            return string_value(category);
        }
    }
    let _ = obj;
    // Without plural range data: "other" (the English range rule).
    string_value("other")
}

pub(crate) fn plural_rules_resolved_options_object(obj: *const ObjectHeader) -> f64 {
    let out = js_object_alloc(0, 11);
    let requested = get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string());
    // Plural rules are CLDR data per language (with a few regional
    // exceptions); report the locale the rules come from, as V8 does.
    #[cfg(feature = "intl-full-data")]
    let resolved = super::plural_data::resolved_locale(&requested);
    #[cfg(not(feature = "intl-full-data"))]
    let resolved = requested;
    set_field(out, "locale", string_value(&resolved));
    let is_ordinal = get_string_field(obj, KEY_TYPE).as_deref() == Some("ordinal");
    set_field(
        out,
        "type",
        string_value(if is_ordinal { "ordinal" } else { "cardinal" }),
    );
    let notation = get_string_field(obj, KEY_PR_NOTATION).unwrap_or_else(|| "standard".to_string());
    set_field(out, "notation", string_value(&notation));
    // `compactDisplay` surfaces only when notation is "compact".
    if notation == "compact" {
        set_field(
            out,
            "compactDisplay",
            string_value(
                &get_string_field(obj, KEY_PR_COMPACT_DISPLAY)
                    .unwrap_or_else(|| "short".to_string()),
            ),
        );
    }
    set_field(
        out,
        "minimumIntegerDigits",
        get_number_field(obj, KEY_PR_MIN_INT).unwrap_or(1.0),
    );
    let use_sig = get_field(obj, KEY_PR_USE_SIG).to_bits() == crate::value::TAG_TRUE;
    if use_sig {
        set_field(
            out,
            "minimumSignificantDigits",
            get_number_field(obj, KEY_PR_MIN_SIG).unwrap_or(1.0),
        );
        set_field(
            out,
            "maximumSignificantDigits",
            get_number_field(obj, KEY_PR_MAX_SIG).unwrap_or(21.0),
        );
    } else {
        set_field(
            out,
            "minimumFractionDigits",
            get_number_field(obj, KEY_PR_MIN_FRAC).unwrap_or(0.0),
        );
        set_field(
            out,
            "maximumFractionDigits",
            get_number_field(obj, KEY_PR_MAX_FRAC).unwrap_or(3.0),
        );
    }
    let mut categories = js_array_alloc(0);
    let locale = get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string());
    for cat in plural_categories(&locale, is_ordinal) {
        categories = js_array_push_f64(categories, string_value(cat));
    }
    set_field(
        out,
        "pluralCategories",
        js_nanbox_pointer(categories as i64),
    );
    set_field(out, "roundingIncrement", 1.0);
    set_field(out, "roundingMode", string_value("halfExpand"));
    set_field(out, "roundingPriority", string_value("auto"));
    set_field(out, "trailingZeroDisplay", string_value("auto"));
    js_nanbox_pointer(out as i64)
}

pub(crate) extern "C" fn plural_rules_resolved_options_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let obj = this_intl_object(this, "resolvedOptions", KIND_PLURAL_RULES);
    plural_rules_resolved_options_object(obj)
}

pub(crate) extern "C" fn plural_rules_bound_resolved_options_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let obj = captured_intl_object(closure, "resolvedOptions", KIND_PLURAL_RULES);
    plural_rules_resolved_options_object(obj)
}

/// ECMA-402 ResolvePlural's `FormatNumericToString` for the operands: `abs`
/// rendered with the instance's digit options, plus the compact/scientific
/// exponent (CLDR `c`/`e`) when the notation scales the value.
#[cfg(feature = "intl-full-data")]
use super::number_format::{
    decimal_msd_exponent, round_to_fraction, round_to_significant, set_round_ctx, trim_fraction,
};

#[cfg(feature = "intl-full-data")]
fn plural_operand_digits(
    obj: &crate::gc::RuntimeHandle<'_>,
    abs: f64,
    notation: &str,
) -> (String, u8) {
    let num = |key: &str, default: f64| {
        let raw = get_field_from_raw_handle(obj, key);
        if JSValue::from_bits(raw.to_bits()).is_number() {
            raw
        } else {
            default
        }
    };
    let use_sig =
        get_field_from_raw_handle(obj, KEY_PR_USE_SIG).to_bits() == crate::value::TAG_TRUE;
    let (min_sig, max_sig) = (
        num(KEY_PR_MIN_SIG, 1.0) as u32,
        num(KEY_PR_MAX_SIG, 21.0) as u32,
    );
    let (min_frac, max_frac) = (
        num(KEY_PR_MIN_FRAC, 0.0) as usize,
        num(KEY_PR_MAX_FRAC, 3.0) as usize,
    );
    set_round_ctx("halfExpand", false);
    let shortest = format!("{abs}");
    let (int_part, frac_part) = shortest.split_once('.').unwrap_or((&shortest, ""));
    let mut exponent = 0usize;
    if notation != "standard" && abs >= 1.0 && !(notation == "compact" && abs < 1000.0) {
        let msd = decimal_msd_exponent(int_part, frac_part).max(0) as usize;
        exponent = match notation {
            "scientific" => msd,
            // Compact patterns step by thousands up to trillions.
            "compact" => (msd / 3 * 3).min(12),
            _ => msd / 3 * 3,
        };
    }
    let split = int_part.len() - exponent.min(int_part.len());
    let int_s = &int_part[..split];
    let frac_s = format!("{}{}", &int_part[split..], frac_part);
    let (i, f) = if notation == "compact" && !use_sig {
        // Compact's default rounding: the more precise of zero fraction
        // digits and two significant digits (roundingPriority morePrecision).
        let (fi, _) = round_to_fraction(int_s, &frac_s, 0);
        let (si, sf) = round_to_significant(int_s, &frac_s, 1, 2);
        if sf.is_empty() {
            (fi, String::new())
        } else {
            (si, sf)
        }
    } else if use_sig {
        round_to_significant(int_s, &frac_s, min_sig, max_sig)
    } else {
        let (i, f) = round_to_fraction(int_s, &frac_s, max_frac);
        (i, trim_fraction(&f, min_frac))
    };
    let i = if i.is_empty() { "0".to_string() } else { i };
    let digits = if f.is_empty() { i } else { format!("{i}.{f}") };
    (digits, exponent as u8)
}

#[cfg(test)]
mod plural_category_tests {
    use super::*;

    #[test]
    fn digit_options_validate_before_flooring() {
        assert_eq!(plural_digit_integer(20.9, 1.0, 21.0), Some(20.0));
        assert_eq!(plural_digit_integer(21.9, 1.0, 21.0), None);
        assert_eq!(plural_digit_integer(100.5, 0.0, 100.0), None);
        assert_eq!(plural_digit_integer(-0.5, 0.0, 100.0), None);
        assert_eq!(plural_digit_integer(f64::INFINITY, 0.0, 100.0), None);
    }

    #[test]
    fn locale_selectors_only_return_advertised_categories() {
        let samples = [
            0.0,
            0.5,
            1.0,
            2.0,
            3.0,
            4.0,
            5.0,
            10.0,
            11.0,
            20.0,
            21.0,
            100.0,
            1_000_000.0,
        ];
        for locale in ["ar", "en", "fa", "fr", "gv", "ko", "sl"] {
            for is_ordinal in [false, true] {
                for value in samples {
                    let category = plural_category(locale, is_ordinal, "standard", value);
                    assert!(
                        builtin_plural_categories(locale, is_ordinal).contains(&category),
                        "{locale} ordinal={is_ordinal} value={value} returned {category}"
                    );
                }
            }
        }
    }

    #[test]
    fn locale_specific_cardinal_rules_cover_their_extra_categories() {
        assert_eq!(plural_category("ar", false, "standard", 0.0), "zero");
        assert_eq!(plural_category("ar", false, "standard", 2.0), "two");
        assert_eq!(plural_category("ar", false, "standard", 7.0), "few");
        assert_eq!(plural_category("ar", false, "standard", 15.0), "many");
        assert_eq!(plural_category("gv", false, "standard", 1.5), "many");
        assert_eq!(plural_category("sl", false, "standard", 3.0), "few");
        assert_eq!(plural_category("ko", true, "standard", 1.0), "other");
    }
}
