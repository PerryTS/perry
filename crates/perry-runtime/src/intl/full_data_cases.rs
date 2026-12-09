//! Electron-oracle cases for the Intl formatters (`intl-full-data`).
//!
//! Each case is one line of `tools/semantics-libs/repro-intl-full.js` as Electron 44
//! (V8, ICU 78.2, CLDR 48) logged it:
//! `<Kind>|<locale>|<options JSON>|<method>|<args JSON>=<result JSON>`.
//! The runner below builds the instance through the runtime's own constructor
//! path, calls the method the way JS does (`js_native_call_method`) and renders
//! the result exactly like the repro (`vis`, JSON.stringify), so a line passes
//! only if Perry prints what V8 prints.
//!
//! `full_data_cases.txt` holds the curated cases every build must pass, except
//! lines starting with `!`: known differences where Perry follows Node, the
//! shipped default's oracle, instead of Electron. Chromium trims ICU data that
//! Node keeps, so Electron's `DisplayNames` has no name for currency XXX and
//! prints the code where Node prints `Unknown Currency`. A `!` row holds only
//! the differing input, so the rest of Electron's row stays checked. The
//! complete Electron reference (`out/js-semantics-intl-full-electron-20261101-1/
//! electron-lines.txt`, ~5,700 lines) runs through the ignored
//! `electron_reference_report` test with `INTL_FULL_REFERENCE=<path>`.

use super::*;
use crate::value::JSValue;

fn js_str(s: &str) -> f64 {
    string_value(s)
}

fn json_parse(text: &str) -> f64 {
    let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let value = unsafe { crate::json::js_json_parse(ptr) };
    f64::from_bits(value.bits())
}

/// The repro spells NaN / ±Infinity / -0 as `"#NaN"` etc. inside JSON.
fn decode_special(value: f64) -> f64 {
    let Some(text) = string_from_string_value(value).filter(|_| is_string(value)) else {
        return value;
    };
    match text.as_str() {
        "#NaN" => f64::NAN,
        "#Infinity" => f64::INFINITY,
        "#-Infinity" => f64::NEG_INFINITY,
        "#-0" => -0.0,
        _ => value,
    }
}

fn is_string(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_any_string()
}

fn array_items(value: f64) -> Vec<f64> {
    let Some(arr) = array_ptr_from_value(value) else {
        return Vec::new();
    };
    let len = crate::array::js_array_length(arr);
    (0..len)
        .map(|i| crate::array::js_array_get_f64(arr, i))
        .collect()
}

fn get(value: f64, key: &str) -> f64 {
    unsafe { crate::value::js_get_property(value, key.as_ptr() as i64, key.len() as i64) }
}

fn call(receiver: f64, method: &str, args: &[f64]) -> f64 {
    unsafe {
        crate::object::js_native_call_method(
            receiver,
            method.as_ptr() as *const i8,
            method.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

/// The repro's `describe(e)`: `"<name>: <message>"` for error objects.
fn describe(error: f64) -> String {
    let jv = JSValue::from_bits(error.to_bits());
    if jv.is_undefined() {
        return "undefined".into();
    }
    if jv.is_any_string() || jv.is_number() {
        return format!(
            "{}:{}",
            if jv.is_number() { "number" } else { "string" },
            value_to_string(error)
        );
    }
    let name = get(error, "name");
    let name = if JSValue::from_bits(name.to_bits()).is_undefined() {
        "Object".to_string()
    } else {
        value_to_string(name)
    };
    format!("{name}: {}", value_to_string(get(error, "message")))
}

/// The repro's `vis(s)`.
fn vis(s: &str) -> String {
    s.replace('\u{202f}', "<NNBSP>")
        .replace('\u{a0}', "<NBSP>")
        .replace('\u{2009}', "<THSP>")
        .replace('\u{200e}', "<LRM>")
        .replace('\u{200f}', "<RLM>")
        .replace('\u{61c}', "<ALM>")
}

/// JSON.stringify of a string (V8: escapes `"`, `\`, controls; keeps the rest).
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| json_string(s)).collect();
    format!("[{}]", inner.join(","))
}

fn caught<F: FnOnce() -> String>(f: F) -> String {
    match crate::exception::catch_js_throw(f) {
        Ok(text) => text,
        Err(error) => format!("THROW {}", describe(error)),
    }
}

fn parts_text(parts: f64, with_unit: bool) -> String {
    array_items(parts)
        .into_iter()
        .map(|part| {
            let mut text = format!(
                "{}:{}",
                value_to_string(get(part, "type")),
                vis(&value_to_string(get(part, "value")))
            );
            if with_unit {
                let unit = get(part, "unit");
                if !JSValue::from_bits(unit.to_bits()).is_undefined() {
                    text.push('@');
                    text.push_str(&value_to_string(unit));
                }
            }
            text
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn compare_sign(instance: f64, a: f64, b: f64) -> i32 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let a = scope.root_nanbox_f64(a);
    let b = scope.root_nanbox_f64(b);
    let compare = get(instance, "compare");
    let closure =
        JSValue::from_bits(compare.to_bits()).as_pointer::<crate::closure::ClosureHeader>();
    let args = [a.get_nanbox_f64(), b.get_nanbox_f64()];
    let r = unsafe {
        crate::closure::js_closure_call_array(
            closure as i64,
            crate::closure::JsThis::UNDEFINED,
            args.as_ptr(),
            2,
        )
    };
    if r < 0.0 {
        -1
    } else if r > 0.0 {
        1
    } else {
        0
    }
}

/// The realm's `Intl.<kind>` constructor closure: an instance takes its
/// [[Prototype]] from the constructor's `prototype` (a Collator keeps no own
/// keys, so a constructor-less instance would see no `compare`).
fn intl_constructor(kind: &str) -> *const crate::closure::ClosureHeader {
    let global = crate::object::js_get_global_this();
    let intl = get(global, "Intl");
    let ctor = get(intl, kind);
    let jv = JSValue::from_bits(ctor.to_bits());
    assert!(jv.is_pointer(), "Intl.{kind} is a constructor");
    jv.as_pointer::<crate::closure::ClosureHeader>()
}

/// Run one repro line's construct; returns the result text the repro logs.
pub(super) fn run_case(
    kind: &str,
    locale: &str,
    options: &str,
    method: &str,
    args: &str,
) -> String {
    let _ = crate::object::js_get_global_this();
    let scope = crate::gc::RuntimeHandleScope::new();
    let locales = scope.root_nanbox_f64(if locale == "default" {
        undefined()
    } else {
        js_str(locale)
    });
    let options = scope.root_nanbox_f64(if options.is_empty() {
        undefined()
    } else {
        json_parse(options)
    });
    let args = scope.root_nanbox_f64(json_parse(args));
    let kind_const = match kind {
        "NumberFormat" => KIND_NUMBER,
        "DateTimeFormat" => KIND_DATE_TIME,
        "Collator" => KIND_COLLATOR,
        "ListFormat" => KIND_LIST_FORMAT,
        "PluralRules" => KIND_PLURAL_RULES,
        "RelativeTimeFormat" => KIND_RELATIVE_TIME,
        "DurationFormat" => KIND_DURATION_FORMAT,
        "DisplayNames" => KIND_DISPLAY_NAMES,
        other => return format!("<unknown kind {other}>"),
    };
    caught(|| {
        let ctor = intl_constructor(kind);
        let instance = scope.root_nanbox_f64(make_instance(
            ctor,
            kind_const,
            locales.get_nanbox_f64(),
            options.get_nanbox_f64(),
        ));
        let items = scope.root_nanbox_f64_slice(&array_items(args.get_nanbox_f64()));
        match method {
            "formatEach" => {
                let name = if kind == "DisplayNames" {
                    "of"
                } else {
                    "format"
                };
                let out: Vec<String> = items
                    .into_iter()
                    .map(|x| {
                        caught(|| {
                            vis(&value_to_string(call(
                                instance.get_nanbox_f64(),
                                name,
                                &[decode_special(x.get_nanbox_f64())],
                            )))
                        })
                    })
                    .collect();
                json_list(&out)
            }
            "partsEach" => {
                let out: Vec<String> = items
                    .into_iter()
                    .map(|x| {
                        caught(|| {
                            parts_text(
                                call(
                                    instance.get_nanbox_f64(),
                                    "formatToParts",
                                    &[decode_special(x.get_nanbox_f64())],
                                ),
                                false,
                            )
                        })
                    })
                    .collect();
                json_list(&out)
            }
            "rtfEach" | "rtfParts" => {
                let unit = &items[0];
                let out: Vec<String> = scope
                    .root_nanbox_f64_slice(&array_items(items[1].get_nanbox_f64()))
                    .into_iter()
                    .map(|x| {
                        let x = decode_special(x.get_nanbox_f64());
                        caught(|| {
                            if method == "rtfEach" {
                                vis(&value_to_string(call(
                                    instance.get_nanbox_f64(),
                                    "format",
                                    &[x, unit.get_nanbox_f64()],
                                )))
                            } else {
                                parts_text(
                                    call(
                                        instance.get_nanbox_f64(),
                                        "formatToParts",
                                        &[x, unit.get_nanbox_f64()],
                                    ),
                                    true,
                                )
                            }
                        })
                    })
                    .collect();
                json_list(&out)
            }
            "rangeEach" => {
                let out: Vec<String> = items
                    .into_iter()
                    .map(|pair| {
                        let p = array_items(pair.get_nanbox_f64());
                        caught(|| {
                            vis(&value_to_string(call(
                                instance.get_nanbox_f64(),
                                "formatRange",
                                &[decode_special(p[0]), decode_special(p[1])],
                            )))
                        })
                    })
                    .collect();
                json_list(&out)
            }
            "sort" => {
                let mut list = items;
                list.sort_by(|a, b| {
                    compare_sign(
                        instance.get_nanbox_f64(),
                        a.get_nanbox_f64(),
                        b.get_nanbox_f64(),
                    )
                    .cmp(&0)
                });
                let out: Vec<String> = list
                    .into_iter()
                    .map(|x| value_to_string(x.get_nanbox_f64()))
                    .collect();
                json_list(&out)
            }
            "compare" => {
                let out: Vec<String> = items
                    .into_iter()
                    .map(|pair| {
                        let p = array_items(pair.get_nanbox_f64());
                        compare_sign(instance.get_nanbox_f64(), p[0], p[1]).to_string()
                    })
                    .collect();
                format!("[{}]", out.join(","))
            }
            "resolved" => {
                let value = call(instance.get_nanbox_f64(), "resolvedOptions", &[]);
                let text = unsafe { crate::json::js_json_stringify(value, 0) };
                unsafe { string_header_to_owned(text) }
            }
            other => format!("<unknown method {other}>"),
        }
    })
}

/// Split `<Kind>|<locale>|<options>|<method>|<args>=<result>`.
pub(super) fn parse_line(line: &str) -> Option<(&str, &str, &str, &str, &str, &str)> {
    let mut rest = line;
    let mut fields = [""; 4];
    for field in fields.iter_mut() {
        let bar = rest.find('|')?;
        *field = &rest[..bar];
        rest = &rest[bar + 1..];
    }
    // The args JSON never contains '=' (the repro's inputs are '='-free).
    let eq = rest.find('=')?;
    Some((
        fields[0],
        fields[1],
        fields[2],
        fields[3],
        &rest[..eq],
        &rest[eq + 1..],
    ))
}

/// Run every case line of `text`; returns (passed, failures).
pub(super) fn run_lines(text: &str) -> (usize, Vec<String>) {
    let mut passed = 0;
    let mut failures = Vec::new();
    for line in text.lines().filter(|line| !line.starts_with('!')) {
        let Some((kind, locale, options, method, args, expected)) = parse_line(line) else {
            continue;
        };
        if kind == "Collator" && !cfg!(feature = "intl-collation") {
            continue;
        }
        let got = run_case(kind, locale, options, method, args);
        if got == expected {
            passed += 1;
        } else {
            failures.push(format!(
                "{kind}|{locale}|{options}|{method}|{args}\n  electron {expected}\n  perry    {got}"
            ));
        }
    }
    (passed, failures)
}

#[test]
fn electron_cases() {
    let (passed, failures) = run_lines(include_str!("full_data_cases.txt"));
    assert!(
        failures.is_empty(),
        "{} of {} Electron cases differ:\n{}",
        failures.len(),
        passed + failures.len(),
        failures.join("\n")
    );
}

/// `INTL_FULL_REFERENCE=<electron-lines.txt> [INTL_FULL_FILTER=<prefix>]
/// [INTL_FULL_OUT=<file>] cargo test ... electron_reference_report -- --ignored`
#[test]
#[ignore]
fn electron_reference_report() {
    let path = std::env::var("INTL_FULL_REFERENCE").expect("INTL_FULL_REFERENCE");
    let text = std::fs::read_to_string(path).expect("reference");
    let filter = std::env::var("INTL_FULL_FILTER").unwrap_or_default();
    let selected: String = text
        .lines()
        .filter(|l| l.starts_with(filter.as_str()))
        .map(|l| format!("{l}\n"))
        .collect();
    let (passed, failures) = run_lines(&selected);
    let report = format!(
        "passed {passed} failed {}\n{}\n",
        failures.len(),
        failures.join("\n")
    );
    if let Ok(out) = std::env::var("INTL_FULL_OUT") {
        std::fs::write(out, &report).expect("report");
    }
    eprintln!("passed {passed} failed {}", failures.len());
}

#[test]
#[cfg(feature = "intl-collation")]
fn node_locale_examples() {
    let mut lines = Vec::new();
    for (locale, a, b, opts) in [
        ("sv", "ä", "z", "{}"),
        (
            "de",
            "ä",
            "ae",
            r#"{"usage":"search","sensitivity":"base"}"#,
        ),
        ("en", "file10", "file2", r#"{"numeric":true}"#),
    ] {
        let scope = crate::gc::RuntimeHandleScope::new();
        let loc = scope.root_nanbox_f64(js_str(locale));
        let options = scope.root_nanbox_f64(json_parse(opts));
        let ctor = intl_constructor("Collator");
        let instance = scope.root_nanbox_f64(make_instance(
            ctor,
            KIND_COLLATOR,
            loc.get_nanbox_f64(),
            options.get_nanbox_f64(),
        ));
        let left = scope.root_nanbox_f64(js_str(a));
        let right = scope.root_nanbox_f64(js_str(b));
        let bound = compare_sign(
            instance.get_nanbox_f64(),
            left.get_nanbox_f64(),
            right.get_nanbox_f64(),
        );
        let direct = call(
            left.get_nanbox_f64(),
            "localeCompare",
            &[
                right.get_nanbox_f64(),
                loc.get_nanbox_f64(),
                options.get_nanbox_f64(),
            ],
        );
        lines.push(format!("{locale} {bound} {direct}"));
    }
    for locale in ["de-CH", "ar-EG", "en-IN"] {
        let text = call(1234567.5, "toLocaleString", &[js_str(locale)]);
        lines.push(format!("{locale} {}", value_to_string(text)));
    }
    assert_eq!(
        lines,
        [
            "sv 1 1",
            "de 0 0",
            "en 1 1",
            "de-CH 1'234'567.5",
            "ar-EG ١٬٢٣٤٬٥٦٧٫٥",
            "en-IN 12,34,567.5",
        ]
    );
}
