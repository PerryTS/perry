//! Node oracle cases for `Intl.DateTimeFormat` component formats with time
//! fields (#16301), with an era (#16300) and with `timeZoneName` (#16325),
//! in every `intl-datetime` build.
//! Each row is what Node 26.12.1 printed for
//! `new Intl.DateTimeFormat(locale, options)` at `ms`: `format(ms)` and
//! `formatToParts(ms)` as `type=value` pairs.
//!
//! Not covered, because they still differ from Node: `ja-JP` with an era pads
//! the date (`西暦1970/01/01 0:00`, Node `西暦1970/1/1 0:00`). ICU4X 2.x has no
//! classical `GyMd` skeleton at runtime and its semantic short date pads
//! Japanese fields; matching Node needs CLDR's `GyMd` patterns as data. And
//! `fr-FR` `{hour: "numeric"}` alone prints `00` where Node prints `00 h`:
//! ICU4X's compiled French hour pattern has no ` h` suffix.
//! With `timeZoneName` and seconds, Node prints `0:00:00 UTC` in en-GB,
//! de-DE and fr-FR; Perry keeps the zone-less pattern's `00:00:00 UTC`.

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
pub(super) fn format_and_parts(locale: &str, options: &str, ms: f64) -> (String, String) {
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

pub(super) fn check(cases: &[(&str, &str, f64, &str, &str)]) {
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

/// Locale layouts, era placement and hour-cycle options, all on `Date` values.
#[test]
fn component_time_and_era_formats_match_node() {
    check(&[
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026, 2:07 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1.1.1970, 00:00",
            "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "5.1.2026, 14:07",
            "day=5;literal=.;month=1;literal=.;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1970/1/1 0:00",
            "year=1970;literal=/;month=1;literal=/;day=1;literal= ;hour=0;literal=:;minute=00",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "2026/1/5 14:07",
            "year=2026;literal=/;month=1;literal=/;day=5;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;hour=00;literal=:;minute=00",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970, 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026, 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970, 12:00:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal=, ;hour=12;literal=:;minute=00;literal=:;second=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026, 2:07:03 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal=, ;hour=2;literal=:;minute=07;literal=:;second=03;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1.1.1970, 00:00:00",
            "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=00;literal=:;minute=00;literal=:;second=00",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "5.1.2026, 14:07:03",
            "day=5;literal=.;month=1;literal=.;year=2026;literal=, ;hour=14;literal=:;minute=07;literal=:;second=03",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1970/1/1 0:00:00",
            "year=1970;literal=/;month=1;literal=/;day=1;literal= ;hour=0;literal=:;minute=00;literal=:;second=00",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "2026/1/5 14:07:03",
            "year=2026;literal=/;month=1;literal=/;day=5;literal= ;hour=14;literal=:;minute=07;literal=:;second=03",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 00:00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;hour=00;literal=:;minute=00;literal=:;second=00",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 14:07:03",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;hour=14;literal=:;minute=07;literal=:;second=03",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970, 00:00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal=, ;hour=00;literal=:;minute=00;literal=:;second=00",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","second":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026, 14:07:03",
            "day=05;literal=/;month=01;literal=/;year=2026;literal=, ;hour=14;literal=:;minute=07;literal=:;second=03",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 AD, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026 AD, 2:07 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal= ;era=AD;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01.01.1970 n. Chr., 00:00",
            "day=01;literal=.;month=01;literal=.;year=1970;literal= ;era=n. Chr.;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "de-DE",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05.01.2026 n. Chr., 14:07",
            "day=05;literal=.;month=01;literal=.;year=2026;literal= ;era=n. Chr.;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 ap. J.-C. 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=ap. J.-C.;literal= ;hour=00;literal=:;minute=00",
        ),
        (
            "fr-FR",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 ap. J.-C. 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=ap. J.-C.;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "en-GB",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 AD, 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "en-GB",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 AD, 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=AD;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "en-US",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 Anno Domini, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=Anno Domini;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026 Anno Domini, 2:07 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal= ;era=Anno Domini;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01.01.1970 n. Chr., 00:00",
            "day=01;literal=.;month=01;literal=.;year=1970;literal= ;era=n. Chr.;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "de-DE",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05.01.2026 n. Chr., 14:07",
            "day=05;literal=.;month=01;literal=.;year=2026;literal= ;era=n. Chr.;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 après Jésus-Christ 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=après Jésus-Christ;literal= ;hour=00;literal=:;minute=00",
        ),
        (
            "fr-FR",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 après Jésus-Christ 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=après Jésus-Christ;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "en-GB",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 Anno Domini, 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=Anno Domini;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "en-GB",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 Anno Domini, 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=Anno Domini;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "en-US",
            r#"{"era":"narrow","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 A, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=A;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"era":"narrow","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026 A, 2:07 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal= ;era=A;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"era":"narrow","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01.01.1970 n. Chr., 00:00",
            "day=01;literal=.;month=01;literal=.;year=1970;literal= ;era=n. Chr.;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "de-DE",
            r#"{"era":"narrow","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05.01.2026 n. Chr., 14:07",
            "day=05;literal=.;month=01;literal=.;year=2026;literal= ;era=n. Chr.;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "en-GB",
            r#"{"era":"narrow","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 A, 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=A;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "en-GB",
            r#"{"era":"narrow","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 A, 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=A;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 AD",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026 AD",
            "month=1;literal=/;day=5;literal=/;year=2026;literal= ;era=AD",
        ),
        (
            "de-DE",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01.01.1970 n. Chr.",
            "day=01;literal=.;month=01;literal=.;year=1970;literal= ;era=n. Chr.",
        ),
        (
            "de-DE",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05.01.2026 n. Chr.",
            "day=05;literal=.;month=01;literal=.;year=2026;literal= ;era=n. Chr.",
        ),
        (
            "fr-FR",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 ap. J.-C.",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=ap. J.-C.",
        ),
        (
            "fr-FR",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 ap. J.-C.",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=ap. J.-C.",
        ),
        (
            "en-GB",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 AD",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=AD",
        ),
        (
            "en-GB",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 AD",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=AD",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "1/1/1970, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026, 2:07 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "1.1.1970, 12:00 AM",
            "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "5.1.2026, 2:07 PM",
            "day=5;literal=.;month=1;literal=.;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "1970/1/1 午前0:00",
            "year=1970;literal=/;month=1;literal=/;day=1;literal= ;dayPeriod=午前;hour=0;literal=:;minute=00",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "2026/1/5 午後2:07",
            "year=2026;literal=/;month=1;literal=/;day=5;literal= ;dayPeriod=午後;hour=2;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 12:00 AM",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 2:07 PM",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "01/01/1970, 12:00 am",
            "day=01;literal=/;month=01;literal=/;year=1970;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=am",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026, 2:07 pm",
            "day=05;literal=/;month=01;literal=/;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=pm",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            0.0,
            "1/1/1970, 00:00",
            "month=1;literal=/;day=1;literal=/;year=1970;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026, 14:07",
            "month=1;literal=/;day=5;literal=/;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            0.0,
            "1.1.1970, 00:00",
            "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            1767622023000.0,
            "5.1.2026, 14:07",
            "day=5;literal=.;month=1;literal=.;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            0.0,
            "1970/1/1 0:00",
            "year=1970;literal=/;month=1;literal=/;day=1;literal= ;hour=0;literal=:;minute=00",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            1767622023000.0,
            "2026/1/5 14:07",
            "year=2026;literal=/;month=1;literal=/;day=5;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;hour=00;literal=:;minute=00",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            0.0,
            "01/01/1970, 00:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal=, ;hour=00;literal=:;minute=00",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":false,"timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026, 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970, 0:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal=, ;hour=0;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026, 2:07 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            0.0,
            "1.1.1970, 0:00 AM",
            "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=0;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            1767622023000.0,
            "5.1.2026, 2:07 PM",
            "day=5;literal=.;month=1;literal=.;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            0.0,
            "1970/1/1 午前0:00",
            "year=1970;literal=/;month=1;literal=/;day=1;literal= ;dayPeriod=午前;hour=0;literal=:;minute=00",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            1767622023000.0,
            "2026/1/5 午後2:07",
            "year=2026;literal=/;month=1;literal=/;day=5;literal= ;dayPeriod=午後;hour=2;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 0:00 AM",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;hour=0;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 2:07 PM",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970, 0:00 am",
            "day=01;literal=/;month=01;literal=/;year=1970;literal=, ;hour=0;literal=:;minute=00;literal= ;dayPeriod=am",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h11","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026, 2:07 pm",
            "day=05;literal=/;month=01;literal=/;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=pm",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h24","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970, 24:00",
            "month=1;literal=/;day=1;literal=/;year=1970;literal=, ;hour=24;literal=:;minute=00",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h24","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026, 14:07",
            "month=1;literal=/;day=5;literal=/;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h24","timeZone":"UTC"}"#,
            0.0,
            "1.1.1970, 24:00",
            "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=24;literal=:;minute=00",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hourCycle":"h24","timeZone":"UTC"}"#,
            1767622023000.0,
            "5.1.2026, 14:07",
            "day=5;literal=.;month=1;literal=.;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 AD, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026 AD, 2:07 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal= ;era=AD;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "01.01.1970 n. Chr., 12:00 AM",
            "day=01;literal=.;month=01;literal=.;year=1970;literal= ;era=n. Chr.;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "de-DE",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "05.01.2026 n. Chr., 2:07 PM",
            "day=05;literal=.;month=01;literal=.;year=2026;literal= ;era=n. Chr.;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "fr-FR",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 ap. J.-C. 12:00 AM",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=ap. J.-C.;literal= ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "fr-FR",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 ap. J.-C. 2:07 PM",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=ap. J.-C.;literal= ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "en-GB",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 AD, 12:00 am",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=am",
        ),
        (
            "en-GB",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 AD, 2:07 pm",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=AD;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=pm",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026, 2:07 PM",
            "month=1;literal=/;day=5;literal=/;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            0.0,
            "1.1.1970, 0:00",
            "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=0;literal=:;minute=00",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1767622023000.0,
            "5.1.2026, 14:07",
            "day=5;literal=.;month=1;literal=.;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            0.0,
            "1970/1/1 0:00",
            "year=1970;literal=/;month=1;literal=/;day=1;literal= ;hour=0;literal=:;minute=00",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1767622023000.0,
            "2026/1/5 14:07",
            "year=2026;literal=/;month=1;literal=/;day=5;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 0:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;hour=0;literal=:;minute=00",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970, 0:00",
            "day=01;literal=/;month=01;literal=/;year=1970;literal=, ;hour=0;literal=:;minute=00",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026, 14:07",
            "day=05;literal=/;month=01;literal=/;year=2026;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "en-US",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "12:00 AM",
            "hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "2:07 PM",
            "hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "00:00",
            "hour=00;literal=:;minute=00",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "14:07",
            "hour=14;literal=:;minute=07",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "0:00",
            "hour=0;literal=:;minute=00",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "14:07",
            "hour=14;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "00:00",
            "hour=00;literal=:;minute=00",
        ),
        (
            "fr-FR",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "14:07",
            "hour=14;literal=:;minute=07",
        ),
        (
            "en-GB",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "00:00",
            "hour=00;literal=:;minute=00",
        ),
        (
            "en-GB",
            r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "14:07",
            "hour=14;literal=:;minute=07",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","timeZone":"UTC"}"#,
            0.0,
            "00 Uhr",
            "hour=00;literal= Uhr",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "14 Uhr",
            "hour=14;literal= Uhr",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","timeZone":"UTC"}"#,
            0.0,
            "0時",
            "hour=0;literal=時",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","timeZone":"UTC"}"#,
            1767622023000.0,
            "14時",
            "hour=14;literal=時",
        ),
    ]);
}

/// The era goes right after the date, before the date-time glue, in
/// `format` and `formatToParts`, also after a weekday.
#[test]
fn era_follows_the_date() {
    check(&[
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 AD, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"era":"long","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 Anno Domini, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=Anno Domini;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"era":"narrow","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 A, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=A;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 AD",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","hour12":true,"timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 AD, 12:00 AM",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
        (
            "en-US",
            r#"{"weekday":"long","era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            0.0,
            "Thursday, 1/1/1970 AD, 12:00 AM",
            "weekday=Thursday;literal=, ;month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM",
        ),
    ]);
}

/// `timeZoneName` with locale time fields: the zone follows the locale's
/// time, after a space, and runs into a trailing literal (`00 Uhr UTC`).
#[test]
fn time_zone_name_follows_the_locale_time() {
    check(&[
        (
            "en-US",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "12:00 AM UTC",
            "hour=12;literal=:;minute=00;literal= ;dayPeriod=AM;literal= ;timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "2:07 PM UTC",
            "hour=2;literal=:;minute=07;literal= ;dayPeriod=PM;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "00:00 UTC",
            "hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "14:07 UTC",
            "hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "0:00 UTC",
            "hour=0;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "14:07 UTC",
            "hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "fr-FR",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "00:00 UTC",
            "hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "fr-FR",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "14:07 UTC",
            "hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "en-GB",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "00:00 UTC",
            "hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "en-GB",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "14:07 UTC",
            "hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970, 12:00 AM UTC",
            "month=1;literal=/;day=1;literal=/;year=1970;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM;literal= ;timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026, 2:07 PM UTC",
            "month=1;literal=/;day=5;literal=/;year=2026;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "1.1.1970, 00:00 UTC",
            "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "5.1.2026, 14:07 UTC",
            "day=5;literal=.;month=1;literal=.;year=2026;literal=, ;hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "1970/1/1 0:00 UTC",
            "year=1970;literal=/;month=1;literal=/;day=1;literal= ;hour=0;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "2026/1/5 14:07 UTC",
            "year=2026;literal=/;month=1;literal=/;day=5;literal= ;hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 00:00 UTC",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 14:07 UTC",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970, 00:00 UTC",
            "day=01;literal=/;month=01;literal=/;year=1970;literal=, ;hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "en-GB",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026, 14:07 UTC",
            "day=05;literal=/;month=01;literal=/;year=2026;literal=, ;hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "1/1/1970 AD, 12:00 AM UTC",
            "month=1;literal=/;day=1;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=12;literal=:;minute=00;literal= ;dayPeriod=AM;literal= ;timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "1/5/2026 AD, 2:07 PM UTC",
            "month=1;literal=/;day=5;literal=/;year=2026;literal= ;era=AD;literal=, ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "01.01.1970 n. Chr., 00:00 UTC",
            "day=01;literal=.;month=01;literal=.;year=1970;literal= ;era=n. Chr.;literal=, ;hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "05.01.2026 n. Chr., 14:07 UTC",
            "day=05;literal=.;month=01;literal=.;year=2026;literal= ;era=n. Chr.;literal=, ;hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "fr-FR",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 ap. J.-C. 00:00 UTC",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=ap. J.-C.;literal= ;hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "fr-FR",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 ap. J.-C. 14:07 UTC",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=ap. J.-C.;literal= ;hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "en-GB",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "01/01/1970 AD, 00:00 UTC",
            "day=01;literal=/;month=01;literal=/;year=1970;literal= ;era=AD;literal=, ;hour=00;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "en-GB",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "05/01/2026 AD, 14:07 UTC",
            "day=05;literal=/;month=01;literal=/;year=2026;literal= ;era=AD;literal=, ;hour=14;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","minute":"numeric","hour12":true,"timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "12:00 AM UTC",
            "hour=12;literal=:;minute=00;literal= ;dayPeriod=AM;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","minute":"numeric","hour12":true,"timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "2:07 PM UTC",
            "hour=2;literal=:;minute=07;literal= ;dayPeriod=PM;literal= ;timeZoneName=UTC",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","minute":"numeric","hour12":true,"timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "午前0:00 UTC",
            "dayPeriod=午前;hour=0;literal=:;minute=00;literal= ;timeZoneName=UTC",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","minute":"numeric","hour12":true,"timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "午後2:07 UTC",
            "dayPeriod=午後;hour=2;literal=:;minute=07;literal= ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "00 Uhr UTC",
            "hour=00;literal= Uhr ;timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "14 Uhr UTC",
            "hour=14;literal= Uhr ;timeZoneName=UTC",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            0.0,
            "0時 UTC",
            "hour=0;literal=時 ;timeZoneName=UTC",
        ),
        (
            "ja-JP",
            r#"{"hour":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            1767622023000.0,
            "14時 UTC",
            "hour=14;literal=時 ;timeZoneName=UTC",
        ),
    ]);
}

/// `formatRange` / `formatRangeToParts` text of a fresh DateTimeFormat over
/// `[0, end]`, parts as `source:type=value`.
pub(super) fn range_and_parts(locale: &str, options: &str, end: f64) -> (String, String) {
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
    let text = value_to_string(call(dtf.get_nanbox_f64(), "formatRange", &[0.0, end]));
    let parts = scope.root_nanbox_f64(call(
        dtf.get_nanbox_f64(),
        "formatRangeToParts",
        &[0.0, end],
    ));
    let arr = array_ptr_from_value(parts.get_nanbox_f64()).expect("formatRangeToParts array");
    let parts = (0..crate::array::js_array_length(arr))
        .map(|i| {
            let part = crate::array::js_array_get_f64(arr, i);
            format!(
                "{}:{}={}",
                value_to_string(get(part, "source")),
                value_to_string(get(part, "type")),
                value_to_string(get(part, "value"))
            )
        })
        .collect::<Vec<_>>()
        .join(";");
    (text, parts)
}

/// A same-day range on the locale time path writes the shared day period
/// and zone name once, after the end time.
#[test]
fn time_zone_name_is_shared_across_a_locale_time_range() {
    let cases: &[(&str, &str, f64, &str, &str)] = &[
        (
            "en-US",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            3600000.0,
            "12:00\u{2009}–\u{2009}1:00 AM UTC",
            "startRange:hour=12;startRange:literal=:;startRange:minute=00;shared:literal=\u{2009}–\u{2009};endRange:hour=1;endRange:literal=:;endRange:minute=00;shared:literal= ;shared:dayPeriod=AM;shared:literal= ;shared:timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            46800000.0,
            "12:00 AM\u{2009}–\u{2009}1:00 PM UTC",
            "startRange:hour=12;startRange:literal=:;startRange:minute=00;startRange:literal= ;startRange:dayPeriod=AM;shared:literal=\u{2009}–\u{2009};endRange:hour=1;endRange:literal=:;endRange:minute=00;endRange:literal= ;endRange:dayPeriod=PM;shared:literal= ;shared:timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            3600000.0,
            "1/1/1970, 12:00\u{2009}–\u{2009}1:00 AM UTC",
            "shared:month=1;shared:literal=/;shared:day=1;shared:literal=/;shared:year=1970;shared:literal=, ;startRange:hour=12;startRange:literal=:;startRange:minute=00;shared:literal=\u{2009}–\u{2009};endRange:hour=1;endRange:literal=:;endRange:minute=00;shared:literal= ;shared:dayPeriod=AM;shared:literal= ;shared:timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            46800000.0,
            "1/1/1970, 12:00 AM\u{2009}–\u{2009}1:00 PM UTC",
            "shared:month=1;shared:literal=/;shared:day=1;shared:literal=/;shared:year=1970;shared:literal=, ;startRange:hour=12;startRange:literal=:;startRange:minute=00;startRange:literal= ;startRange:dayPeriod=AM;shared:literal=\u{2009}–\u{2009};endRange:hour=1;endRange:literal=:;endRange:minute=00;endRange:literal= ;endRange:dayPeriod=PM;shared:literal= ;shared:timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            3600000.0,
            "1/1/1970 AD, 12:00\u{2009}–\u{2009}1:00 AM UTC",
            "shared:month=1;shared:literal=/;shared:day=1;shared:literal=/;shared:year=1970;shared:literal= ;shared:era=AD;shared:literal=, ;startRange:hour=12;startRange:literal=:;startRange:minute=00;shared:literal=\u{2009}–\u{2009};endRange:hour=1;endRange:literal=:;endRange:minute=00;shared:literal= ;shared:dayPeriod=AM;shared:literal= ;shared:timeZoneName=UTC",
        ),
        (
            "en-US",
            r#"{"era":"short","year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            46800000.0,
            "1/1/1970 AD, 12:00 AM\u{2009}–\u{2009}1:00 PM UTC",
            "shared:month=1;shared:literal=/;shared:day=1;shared:literal=/;shared:year=1970;shared:literal= ;shared:era=AD;shared:literal=, ;startRange:hour=12;startRange:literal=:;startRange:minute=00;startRange:literal= ;startRange:dayPeriod=AM;shared:literal=\u{2009}–\u{2009};endRange:hour=1;endRange:literal=:;endRange:minute=00;endRange:literal= ;endRange:dayPeriod=PM;shared:literal= ;shared:timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            3600000.0,
            "00–01 Uhr UTC",
            "startRange:hour=00;shared:literal=–;endRange:hour=01;shared:literal= Uhr ;shared:timeZoneName=UTC",
        ),
        (
            "de-DE",
            r#"{"hour":"numeric","minute":"numeric","timeZoneName":"short","timeZone":"UTC"}"#,
            3600000.0,
            "00:00–01:00 Uhr UTC",
            "startRange:hour=00;startRange:literal=:;startRange:minute=00;shared:literal=–;endRange:hour=01;endRange:literal=:;endRange:minute=00;shared:literal= Uhr ;shared:timeZoneName=UTC",
        ),
    ];
    for &(locale, options, end, text, parts) in cases {
        let got = range_and_parts(locale, options, end);
        assert_eq!(
            got,
            (text.to_string(), parts.to_string()),
            "{locale} {options} [0, {end}]"
        );
    }
}

/// `h24` midnight writes `24` in the format's digits.
#[test]
fn h24_midnight_keeps_the_numbering_system() {
    check(&[
        (
            "ar-EG-u-nu-arab",
            r#"{"hour":"numeric","minute":"numeric","hourCycle":"h24","timeZone":"UTC"}"#,
            0.0,
            "\u{662}\u{664}:\u{660}\u{660}",
            "hour=\u{662}\u{664};literal=:;minute=\u{660}\u{660}",
        ),
        (
            "en-US-u-nu-hanidec",
            r#"{"hour":"numeric","minute":"numeric","hourCycle":"h24","timeZone":"UTC"}"#,
            0.0,
            "\u{4e8c}\u{56db}:\u{3007}\u{3007}",
            "hour=\u{4e8c}\u{56db};literal=:;minute=\u{3007}\u{3007}",
        ),
    ]);
}

/// A shape the locale time path leaves to the hand formatter (here a weekday)
/// still draws the hour cycle `resolvedOptions()` reports: Node prints
/// `Donnerstag, 00:00`, `hourCycle: "h23"`. Full-data builds compose it.
#[cfg(not(feature = "intl-full-data"))]
#[test]
fn hand_formatted_time_uses_the_resolved_hour_cycle() {
    let (text, parts) = format_and_parts(
        "de-DE",
        r#"{"weekday":"long","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
        0.0,
    );
    assert!(text.ends_with(", 00:00"), "{text}");
    assert!(!parts.contains("dayPeriod"), "{parts}");
    assert!(parts.ends_with("hour=00;literal=:;minute=00"), "{parts}");
    // Node: `Thursday 24:00` (h24) and `Thursday 0:00 AM` (h11).
    for (cycle, tail, hour) in [
        ("h24", " 24:00", "hour=24;"),
        ("h11", " 0:00 AM", "hour=0;"),
    ] {
        let options = format!(
            r#"{{"weekday":"long","hour":"numeric","minute":"numeric","hourCycle":"{cycle}","timeZone":"UTC"}}"#
        );
        let (text, parts) = format_and_parts("en-US", &options, 0.0);
        assert!(text.ends_with(tail), "{cycle}: {text}");
        assert!(parts.contains(hour), "{cycle}: {parts}");
    }
}

/// `resolvedOptions().numberingSystem` of a fresh DateTimeFormat.
fn resolved_numbering_system(locale: &str, options: &str) -> String {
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
    let resolved = scope.root_nanbox_f64(call(dtf.get_nanbox_f64(), "resolvedOptions", &[]));
    value_to_string(get(resolved.get_nanbox_f64(), "numberingSystem"))
}

/// A `numberingSystem` option the locale does not default to draws every
/// field in it, though the resolved locale carries no `nu` keyword (#16433).
#[test]
fn numbering_system_option_replaces_the_locale_default() {
    let at = 1709647620000.0; // 2024-03-05T14:07Z
    check(&[
        (
            "ar-EG",
            r#"{"numberingSystem":"latn","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            at,
            "2:07 م",
            "hour=2;literal=:;minute=07;literal= ;dayPeriod=م",
        ),
        (
            "ar-EG",
            r#"{"numberingSystem":"latn","timeZone":"UTC"}"#,
            at,
            "5\u{200f}/3\u{200f}/2024",
            "day=5;literal=\u{200f}/;month=3;literal=\u{200f}/;year=2024",
        ),
        (
            "ar-EG",
            r#"{"numberingSystem":"latn","dateStyle":"long","timeZone":"UTC"}"#,
            at,
            "5 مارس 2024",
            "day=5;literal= ;month=مارس;literal= ;year=2024",
        ),
        (
            "ar-EG",
            r#"{"timeZone":"UTC"}"#,
            at,
            "٥\u{200f}/٣\u{200f}/٢٠٢٤",
            "day=٥;literal=\u{200f}/;month=٣;literal=\u{200f}/;year=٢٠٢٤",
        ),
        (
            "en-US",
            r#"{"numberingSystem":"arab","year":"numeric","month":"numeric","day":"numeric","timeZone":"UTC"}"#,
            at,
            "٣/٥/٢٠٢٤",
            "month=٣;literal=/;day=٥;literal=/;year=٢٠٢٤",
        ),
    ]);
    assert_eq!(
        resolved_numbering_system("ar-EG", r#"{"numberingSystem":"latn"}"#),
        "latn"
    );
    assert_eq!(resolved_numbering_system("ar-EG", "{}"), "arab");
    assert_eq!(resolved_numbering_system("en-US", "{}"), "latn");
}

/// `shortOffset` / `longOffset` write the zone's offset at the formatted
/// instant, for named and offset zones alike (#16434).
#[test]
fn offset_time_zone_names_carry_the_offset() {
    let at = 1709647620000.0; // 2024-03-05T14:07Z
    let short = |tz: &str| {
        format!(
            r#"{{"hour":"numeric","minute":"2-digit","timeZoneName":"shortOffset","timeZone":"{tz}"}}"#
        )
    };
    let long = |tz: &str| format!(r#"{{"timeZoneName":"longOffset","timeZone":"{tz}"}}"#);
    let cases = [
        (
            short("America/New_York"),
            "9:07 AM GMT-5",
            "hour=9;literal=:;minute=07;literal= ;dayPeriod=AM;literal= ;timeZoneName=GMT-5",
        ),
        (
            short("Asia/Kolkata"),
            "7:37 PM GMT+5:30",
            "hour=7;literal=:;minute=37;literal= ;dayPeriod=PM;literal= ;timeZoneName=GMT+5:30",
        ),
        (
            short("UTC"),
            "2:07 PM GMT+0",
            "hour=2;literal=:;minute=07;literal= ;dayPeriod=PM;literal= ;timeZoneName=GMT+0",
        ),
        (
            short("+03:00"),
            "5:07 PM GMT+3",
            "hour=5;literal=:;minute=07;literal= ;dayPeriod=PM;literal= ;timeZoneName=GMT+3",
        ),
        (
            long("America/New_York"),
            "3/5/2024, GMT-05:00",
            "month=3;literal=/;day=5;literal=/;year=2024;literal=, ;timeZoneName=GMT-05:00",
        ),
        (
            long("Asia/Kolkata"),
            "3/5/2024, GMT+05:30",
            "month=3;literal=/;day=5;literal=/;year=2024;literal=, ;timeZoneName=GMT+05:30",
        ),
        (
            long("UTC"),
            "3/5/2024, GMT+00:00",
            "month=3;literal=/;day=5;literal=/;year=2024;literal=, ;timeZoneName=GMT+00:00",
        ),
    ];
    let cases: Vec<_> = cases
        .iter()
        .map(|(options, text, parts)| ("en-US", options.as_str(), at, *text, *parts))
        .collect();
    check(&cases);
    // Paris local mean time, +00:09:21, keeps its seconds.
    let lmt = -2208988800000.0; // 1900-01-01T00:00Z
    check(&[
        (
            "en-US",
            r#"{"timeZoneName":"shortOffset","timeZone":"Europe/Paris"}"#,
            lmt,
            "1/1/1900, GMT+0:09:21",
            "month=1;literal=/;day=1;literal=/;year=1900;literal=, ;timeZoneName=GMT+0:09:21",
        ),
        (
            "en-US",
            r#"{"timeZoneName":"longOffset","timeZone":"Europe/Paris"}"#,
            lmt,
            "1/1/1900, GMT+00:09:21",
            "month=1;literal=/;day=1;literal=/;year=1900;literal=, ;timeZoneName=GMT+00:09:21",
        ),
    ]);
}

/// A `numberingSystem` option reaches the date a range rebuilds, not only
/// its endpoints (#16433).
#[test]
fn numbering_system_option_reaches_a_range() {
    let cases: &[(&str, f64, &str, &str)] = &[
        (
            r#"{"numberingSystem":"arab","dateStyle":"medium","timeStyle":"short","timeZone":"UTC"}"#,
            3600000.0,
            "Jan ١, ١٩٧٠, ١٢:٠٠\u{2009}–\u{2009}١:٠٠ AM",
            "shared:month=Jan;shared:literal= ;shared:day=١;shared:literal=, ;shared:year=١٩٧٠;shared:literal=, ;startRange:hour=١٢;startRange:literal=:;startRange:minute=٠٠;shared:literal=\u{2009}–\u{2009};endRange:hour=١;endRange:literal=:;endRange:minute=٠٠;shared:literal= ;shared:dayPeriod=AM",
        ),
        (
            r#"{"numberingSystem":"arab","hour":"numeric","minute":"numeric","timeZone":"UTC"}"#,
            90000000.0,
            "١/١/١٩٧٠, ١٢:٠٠ AM\u{2009}–\u{2009}١/٢/١٩٧٠, ١:٠٠ AM",
            "startRange:month=١;startRange:literal=/;startRange:day=١;startRange:literal=/;startRange:year=١٩٧٠;startRange:literal=, ;startRange:hour=١٢;startRange:literal=:;startRange:minute=٠٠;startRange:literal= ;startRange:dayPeriod=AM;shared:literal=\u{2009}–\u{2009};endRange:month=١;endRange:literal=/;endRange:day=٢;endRange:literal=/;endRange:year=١٩٧٠;endRange:literal=, ;endRange:hour=١;endRange:literal=:;endRange:minute=٠٠;endRange:literal= ;endRange:dayPeriod=AM",
        ),
    ];
    let mut failures = Vec::new();
    for &(options, end, text, parts) in cases {
        let got = range_and_parts("en-US", options, end);
        if got != (text.to_string(), parts.to_string()) {
            failures.push(format!(
                "{options}\n  node  {text:?} {parts:?}\n  perry {got:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `(format(t), formatToParts(t) joined)` for `Temporal.PlainTime.from(time)`.
#[cfg(feature = "temporal")]
fn format_plain_time(locale: &str, options: &str, time: &str) -> (String, String) {
    let global = crate::object::js_get_global_this();
    let scope = crate::gc::RuntimeHandleScope::new();
    let plain_time = scope.root_nanbox_f64(get(get(global, "Temporal"), "PlainTime"));
    let text = scope.root_nanbox_f64(string_value(time));
    let value = scope.root_nanbox_f64(call(
        plain_time.get_nanbox_f64(),
        "from",
        &[text.get_nanbox_f64()],
    ));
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
    let formatted = value_to_string(call(
        dtf.get_nanbox_f64(),
        "format",
        &[value.get_nanbox_f64()],
    ));
    let parts = scope.root_nanbox_f64(call(
        dtf.get_nanbox_f64(),
        "formatToParts",
        &[value.get_nanbox_f64()],
    ));
    let arr = array_ptr_from_value(parts.get_nanbox_f64()).expect("formatToParts array");
    let joined = (0..crate::array::js_array_length(arr))
        .map(|i| value_to_string(get(crate::array::js_array_get_f64(arr, i), "value")))
        .collect::<String>();
    (formatted, joined)
}

/// A Temporal value reads the `hourCycle` option only as a 12- or 24-hour
/// clock, in the locale's own cycle of that kind; a `-u-hc` keyword keeps its
/// exact cycle (#16435).
#[test]
#[cfg(feature = "temporal")]
fn temporal_values_take_the_locale_cycle_for_an_hour_cycle_option() {
    let hm = |hc: &str| format!(r#"{{"hour":"numeric","minute":"2-digit","hourCycle":"{hc}"}}"#);
    let mut failures = Vec::new();
    for (locale, options, time, node) in [
        ("en-US", hm("h11"), "00:30", "12:30 AM"),
        ("en-US", hm("h11"), "12:30", "12:30 PM"),
        ("en-US", hm("h12"), "00:30", "12:30 AM"),
        ("en-US", hm("h23"), "00:30", "00:30"),
        ("en-US", hm("h24"), "00:30", "00:30"),
        ("ja", hm("h12"), "00:30", "午前0:30"),
        (
            "en-US-u-hc-h11",
            r#"{"hour":"numeric","minute":"numeric"}"#.to_string(),
            "00:30",
            "0:30 AM",
        ),
    ] {
        let got = format_plain_time(locale, &options, time);
        if got != (node.to_string(), node.to_string()) {
            failures.push(format!(
                "{locale} {options} {time}: node {node:?}, perry {got:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
