//! Node oracle cases for `Intl.DateTimeFormat` era placement (#16300). Each
//! row is what Node 26.12.1 printed for
//! `new Intl.DateTimeFormat(locale, options)` at `ms`: `format(ms)` and
//! `formatToParts(ms)` as `type=value` pairs.

use super::*;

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

fn json_parse(text: &str) -> f64 {
    let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let value = unsafe { crate::json::js_json_parse(ptr) };
    f64::from_bits(value.bits())
}

/// `(format(ms), formatToParts(ms))` of a fresh DateTimeFormat.
fn format_and_parts(locale: &str, options: &str, ms: f64) -> (String, String) {
    let global = crate::object::js_get_global_this();
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = get(get(global, "Intl"), "DateTimeFormat");
    let ctor = JSValue::from_bits(ctor.to_bits()).as_pointer::<ClosureHeader>();
    let locales = scope.root_nanbox_f64(string_value(locale));
    let options = scope.root_nanbox_f64(json_parse(options));
    let dtf = scope.root_nanbox_f64(make_instance(
        ctor,
        KIND_DATE_TIME,
        locales.get_nanbox_f64(),
        options.get_nanbox_f64(),
    ));
    let text = value_to_string(call(dtf.get_nanbox_f64(), "format", &[ms]));
    let parts = scope.root_nanbox_f64(call(dtf.get_nanbox_f64(), "formatToParts", &[ms]));
    let arr = array_ptr_from_value(parts.get_nanbox_f64()).expect("formatToParts array");
    let parts = (0..crate::array::js_array_length(arr))
        .map(|i| {
            let part = crate::array::js_array_get_f64(arr, i);
            format!(
                "{}={}",
                value_to_string(get(part, "type")),
                value_to_string(get(part, "value"))
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    (text, parts)
}

fn check(cases: &[(&str, &str, f64, &str, &str)]) {
    let mut failures = Vec::new();
    for &(locale, options, ms, format, parts) in cases {
        let got = format_and_parts(locale, options, ms);
        if got != (format.to_string(), parts.to_string()) {
            failures.push(format!(
                "{locale} {options} @{ms}\n  node  {format:?} {parts:?}\n  perry {:?} {:?}",
                got.0, got.1
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases differ from Node:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

/// The era goes right after the date, before the date-time glue, in
/// `format` and `formatToParts`, also after a weekday.
#[test]
fn era_follows_the_date() {
    check(&[
    ("en-US", r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#, 0.0, "1/1/1970 AD, 12:00 AM", "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM"),
    ("en-US", r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#, 0.0, "1/1/1970 Anno Domini, 12:00 AM", "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=Anno Domini;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM"),
    ("en-US", r#"{"era":"narrow","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#, 0.0, "1/1/1970 A, 12:00 AM", "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=A;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM"),
    ("en-US", r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#, 0.0, "1/1/1970 AD", "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD"),
    ("en-US", r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#, 0.0, "1/1/1970 AD, 12:00 AM", "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM"),
        (
            "en-US",
            r#"{"weekday":"long","era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "Thursday, 1/1/1970 AD, 12:00 AM",
            "weekday=Thursday;literal=, ;month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
    ]);
}
