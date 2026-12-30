//! Node 26.12.1 oracle cases for a numeric date with time fields and for
//! `Date.prototype.toLocale{,Time}String` with a locale, in every
//! `intl-datetime` build: the `yMd`/`yMMdd` date and the time joined by the
//! locale's short dateTimeFormat, a `2-digit` hour in every clock, and the
//! `a` day period (`上午`) for component formats.
//! The instant is 2026-01-31T16:30:05Z, 00:30:05 on 2026-02-01 in Asia/Taipei.
//!
//! Not covered, because they still differ from Node: a `numeric` hour on a
//! clock outside the locale's family (zh-TW `hour12: false` gives `0:30:05`,
//! Node `00:30:05`; ko-KR, th-TH, my and ne differ the other way).

use super::locale_time_tests::check;
use super::*;

#[test]
fn numeric_date_with_time_uses_the_locale_glue() {
    check(&[
        (
            "zh-TW",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026/02/01\u{2009}00:30",
            "year=2026;literal=/;month=02;literal=/;day=01;literal=\u{2009};hour=00;literal=:;minute=30",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "02/01/2026, 00:30",
            "month=02;literal=/;day=01;literal=/;year=2026;literal=, ;hour=00;literal=:;minute=30",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026/02/01 00:30",
            "year=2026;literal=/;month=02;literal=/;day=01;literal= ;hour=00;literal=:;minute=30",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "01.02.2026, 00:30",
            "day=01;literal=.;month=02;literal=.;year=2026;literal=, ;hour=00;literal=:;minute=30",
        ),
        (
            "ko-KR",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026. 02. 01. 00:30",
            "year=2026;literal=. ;month=02;literal=. ;day=01;literal=. ;hour=00;literal=:;minute=30",
        ),
        (
            "fr-FR",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "01/02/2026 00:30",
            "day=01;literal=/;month=02;literal=/;year=2026;literal= ;hour=00;literal=:;minute=30",
        ),
        (
            "zh-TW",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","second":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026/02/01\u{2009}上午12:30:05",
            "year=2026;literal=/;month=02;literal=/;day=01;literal=\u{2009};dayPeriod=上午;hour=12;literal=:;minute=30;literal=:;second=05",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","second":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "02/01/2026, 12:30:05 AM",
            "month=02;literal=/;day=01;literal=/;year=2026;literal=, ;hour=12;literal=:;minute=30;literal=:;second=05;literal= ;dayPeriod=AM",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","second":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "01.02.2026, 00:30:05",
            "day=01;literal=.;month=02;literal=.;year=2026;literal=, ;hour=00;literal=:;minute=30;literal=:;second=05",
        ),
        (
            "ko-KR",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","second":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026. 02. 01. 오전 12:30:05",
            "year=2026;literal=. ;month=02;literal=. ;day=01;literal=. ;dayPeriod=오전;literal= ;hour=12;literal=:;minute=30;literal=:;second=05",
        ),
        (
            "zh-TW",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026/2/1\u{2009}上午12:30",
            "year=2026;literal=/;month=2;literal=/;day=1;literal=\u{2009};dayPeriod=上午;hour=12;literal=:;minute=30",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2/1/2026, 12:30 AM",
            "month=2;literal=/;day=1;literal=/;year=2026;literal=, ;hour=12;literal=:;minute=30;literal= ;dayPeriod=AM",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026/2/1 0:30",
            "year=2026;literal=/;month=2;literal=/;day=1;literal= ;hour=0;literal=:;minute=30",
        ),
        (
            "de-DE",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "1.2.2026, 0:30",
            "day=1;literal=.;month=2;literal=.;year=2026;literal=, ;hour=0;literal=:;minute=30",
        ),
        (
            "ko-KR",
            r#"{"year":"numeric","month":"numeric","day":"numeric","hour":"numeric","minute":"2-digit","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026. 2. 1. 오전 12:30",
            "year=2026;literal=. ;month=2;literal=. ;day=1;literal=. ;dayPeriod=오전;literal= ;hour=12;literal=:;minute=30",
        ),
        (
            "zh-TW",
            r#"{"hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "00:30",
            "hour=00;literal=:;minute=30",
        ),
        (
            "en-US",
            r#"{"hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "00:30",
            "hour=00;literal=:;minute=30",
        ),
        (
            "ko-KR",
            r#"{"hour":"2-digit","minute":"2-digit","hourCycle":"h23","timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "00:30",
            "hour=00;literal=:;minute=30",
        ),
        (
            "de-DE",
            r#"{"hour":"2-digit","minute":"2-digit","hourCycle":"h12","timeZone":"UTC"}"#,
            1769877005000.0,
            "04:30 PM",
            "hour=04;literal=:;minute=30;literal= ;dayPeriod=PM",
        ),
        (
            "ja-JP",
            r#"{"hour":"2-digit","minute":"2-digit","hourCycle":"h12","timeZone":"UTC"}"#,
            1769877005000.0,
            "午後04:30",
            "dayPeriod=午後;hour=04;literal=:;minute=30",
        ),
        (
            "zh-HK",
            r#"{"hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1769877005000.0,
            "下午4:30",
            "dayPeriod=下午;hour=4;literal=:;minute=30",
        ),
    ]);
}

/// `Date.prototype[method](locale, options)` at `ms`, through the formatter
/// the `Date` thunk calls.
fn date_to_locale(method: &str, locale: &str, options: &str, ms: f64) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let locales = scope.root_nanbox_f64(string_value(locale));
    let text = options.as_bytes();
    let options = scope.root_nanbox_f64({
        let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(unsafe { crate::json::js_json_parse(ptr) }.bits())
    });
    let ctx = match method {
        "toLocaleString" => TemporalLocaleCtx::PlainDateTime,
        "toLocaleDateString" => TemporalLocaleCtx::PlainDate,
        "toLocaleTimeString" => TemporalLocaleCtx::PlainTime,
        _ => unreachable!(),
    };
    let tz = crate::intl::resolved_date_time_zone(options.get_nanbox_f64());
    let secs = (ms as i64).div_euclid(1000);
    let shifted = (secs + crate::date::zone_offset_seconds(&tz, secs)) as f64 * 1000.0;
    value_to_string(temporal_locale_string_at(
        shifted,
        locales.get_nanbox_f64(),
        options.get_nanbox_f64(),
        ctx,
        Some((ms, &tz)),
    ))
}

#[test]
fn date_to_locale_string_uses_the_locale_pattern() {
    let cases: &[(&str, &str, &str, f64, &str)] = &[
        (
            "toLocaleString",
            "zh-TW",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026/2/1\u{2009}上午12:30:05",
        ),
        (
            "toLocaleString",
            "en-US",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2/1/2026, 12:30:05 AM",
        ),
        (
            "toLocaleString",
            "ja-JP",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026/2/1 0:30:05",
        ),
        (
            "toLocaleString",
            "de-DE",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "1.2.2026, 00:30:05",
        ),
        (
            "toLocaleString",
            "ko-KR",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "2026. 2. 1. 오전 12:30:05",
        ),
        (
            "toLocaleString",
            "en-GB",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "01/02/2026, 00:30:05",
        ),
        (
            "toLocaleString",
            "fr-FR",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "01/02/2026 00:30:05",
        ),
        (
            "toLocaleString",
            "zh-TW",
            r#"{"timeZone":"UTC"}"#,
            1769877005000.0,
            "2026/1/31\u{2009}下午4:30:05",
        ),
        (
            "toLocaleTimeString",
            "zh-TW",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "上午12:30:05",
        ),
        (
            "toLocaleTimeString",
            "de-DE",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "00:30:05",
        ),
        (
            "toLocaleTimeString",
            "en-US",
            r#"{"timeZone":"Asia/Taipei"}"#,
            1769877005000.0,
            "12:30:05 AM",
        ),
        (
            "toLocaleString",
            "en-US",
            r#"{"timeZone":"Asia/Taipei","hour12":false}"#,
            1769877005000.0,
            "2/1/2026, 00:30:05",
        ),
        (
            "toLocaleString",
            "de-DE",
            r#"{"timeZone":"Asia/Taipei","hour12":false}"#,
            1769877005000.0,
            "1.2.2026, 00:30:05",
        ),
        (
            "toLocaleString",
            "en-US",
            r#"{"timeZone":"Asia/Taipei","hourCycle":"h23"}"#,
            1769877005000.0,
            "2/1/2026, 00:30:05",
        ),
        (
            "toLocaleString",
            "zh-TW",
            r#"{"timeZone":"Asia/Taipei","year":"numeric","month":"2-digit","day":"2-digit","hour":"2-digit","minute":"2-digit","hourCycle":"h23"}"#,
            1769877005000.0,
            "2026/02/01\u{2009}00:30",
        ),
    ];
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|&(method, locale, options, ms, node)| {
            let got = date_to_locale(method, locale, options, ms);
            (got != node)
                .then(|| format!("{method} {locale} {options}\n  node  {node:?}\n  perry {got:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// test262 intl402/Temporal/Instant/prototype/toLocaleString/era.js and
/// intl402/DateTimeFormat/prototype/format/temporal-objects-format-with-era.js:
/// an Instant formatted with only an `era` (or no option at all) takes a
/// Date's `any`/`all` defaults, date and time, as the Date of the same instant
/// does. (Node 26.12.1 prints the era alone for the Instant; its Date prints
/// `1/1/1970 A, 12:00:00 AM`.)
#[test]
fn an_era_only_instant_formats_as_the_date_of_the_same_instant() {
    let date = date_to_locale(
        "toLocaleString",
        "en",
        r#"{"era":"narrow","timeZone":"UTC"}"#,
        0.0,
    );
    assert_eq!(date, "1/1/1970 A, 12:00:00 AM");
    let scope = crate::gc::RuntimeHandleScope::new();
    let locales = scope.root_nanbox_f64(string_value("en"));
    let text = r#"{"era":"narrow","timeZone":"UTC"}"#;
    let options = scope.root_nanbox_f64({
        let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(unsafe { crate::json::js_json_parse(ptr) }.bits())
    });
    let instant = value_to_string(super::temporal::temporal_locale_string(
        0.0,
        locales.get_nanbox_f64(),
        options.get_nanbox_f64(),
        TemporalLocaleCtx::Instant,
    ));
    assert_eq!(instant, date, "Temporal.Instant.prototype.toLocaleString");
    let global = crate::object::js_get_global_this();
    let ctor = unsafe {
        let intl = crate::value::js_get_property(global, "Intl".as_ptr() as i64, 4);
        crate::value::js_get_property(intl, "DateTimeFormat".as_ptr() as i64, 14)
    };
    let ctor = JSValue::from_bits(ctor.to_bits()).as_pointer::<ClosureHeader>();
    let dtf = scope.root_nanbox_f64(make_instance(
        ctor,
        KIND_DATE_TIME,
        locales.get_nanbox_f64(),
        options.get_nanbox_f64(),
    ));
    let obj = crate::intl::number_format::intl_object_from_value(
        dtf.get_nanbox_f64(),
        "format",
        KIND_DATE_TIME,
    );
    let kind = Some(crate::temporal::TemporalKind::Instant);
    assert_eq!(
        format_ms_with_dtf_obj(&dtf_slots(obj), 0.0, kind),
        date,
        "format(Instant)"
    );
    let parts: String = format_parts_with_dtf_obj(&dtf_slots(obj), 0.0, kind)
        .into_iter()
        .map(|(_, v)| v)
        .collect();
    assert_eq!(parts, date, "formatToParts(Instant)");
}

/// A component time formats with the `a` period (zh-TW `上午`), while its
/// range takes the interval pattern's flexible `B` (`凌晨`), as Node writes it.
#[test]
fn a_component_time_range_writes_the_flexible_day_period() {
    let hm = r#"{"hour":"numeric","minute":"numeric","timeZone":"UTC"}"#;
    let h = r#"{"hour":"numeric","timeZone":"UTC"}"#;
    check(&[(
        "zh-TW",
        hm,
        0.0,
        "上午12:00",
        "dayPeriod=上午;hour=12;literal=:;minute=00",
    )]);
    let cases: &[(&str, f64, &str, &str)] = &[
        (
            hm,
            3600000.0,
            "凌晨12:00至1:00",
            "shared:dayPeriod=凌晨;startRange:hour=12;startRange:literal=:;startRange:minute=00;shared:literal=至;endRange:hour=1;endRange:literal=:;endRange:minute=00",
        ),
        (
            h,
            3600000.0,
            "凌晨12時至1時",
            "shared:dayPeriod=凌晨;startRange:hour=12;shared:literal=時至;endRange:hour=1;shared:literal=時",
        ),
        (
            hm,
            46800000.0,
            "凌晨12:00至下午1:00",
            "startRange:dayPeriod=凌晨;startRange:hour=12;startRange:literal=:;startRange:minute=00;shared:literal=至;endRange:dayPeriod=下午;endRange:hour=1;endRange:literal=:;endRange:minute=00",
        ),
    ];
    for &(options, end, text, parts) in cases {
        let got = super::locale_time_tests::range_and_parts("zh-TW", options, end);
        assert_eq!(
            got,
            (text.to_string(), parts.to_string()),
            "zh-TW {options} [0, {end}]"
        );
    }
}

/// An Instant's default date and time follow the DateTimeFormat's locale, and
/// `toLocaleString` reads its wall clock in the `timeZone` option.
#[test]
fn an_instant_takes_the_locale_pattern_and_the_time_zone() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let json = |text: &str| {
        let ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(unsafe { crate::json::js_json_parse(ptr) }.bits())
    };
    let locales = scope.root_nanbox_f64(string_value("en"));
    let options = scope.root_nanbox_f64(json(r#"{"era":"short","timeZone":"Asia/Taipei"}"#));
    let instant = value_to_string(super::temporal::temporal_locale_string(
        0.0,
        locales.get_nanbox_f64(),
        options.get_nanbox_f64(),
        TemporalLocaleCtx::Instant,
    ));
    assert_eq!(
        instant,
        date_to_locale(
            "toLocaleString",
            "en",
            r#"{"era":"short","timeZone":"Asia/Taipei"}"#,
            0.0
        )
    );
    assert_eq!(instant, "1/1/1970 AD, 8:00:00 AM");

    let global = crate::object::js_get_global_this();
    let ctor = unsafe {
        let intl = crate::value::js_get_property(global, "Intl".as_ptr() as i64, 4);
        crate::value::js_get_property(intl, "DateTimeFormat".as_ptr() as i64, 14)
    };
    let ctor = JSValue::from_bits(ctor.to_bits()).as_pointer::<ClosureHeader>();
    let de = scope.root_nanbox_f64(string_value("de-DE"));
    let utc = scope.root_nanbox_f64(json(r#"{"timeZone":"UTC"}"#));
    let dtf = scope.root_nanbox_f64(make_instance(
        ctor,
        KIND_DATE_TIME,
        de.get_nanbox_f64(),
        utc.get_nanbox_f64(),
    ));
    let obj = crate::intl::number_format::intl_object_from_value(
        dtf.get_nanbox_f64(),
        "format",
        KIND_DATE_TIME,
    );
    let kind = Some(crate::temporal::TemporalKind::Instant);
    assert_eq!(
        format_ms_with_dtf_obj(&dtf_slots(obj), 0.0, kind),
        "1.1.1970, 00:00:00"
    );
    let parts: Vec<String> = format_parts_with_dtf_obj(&dtf_slots(obj), 0.0, kind)
        .into_iter()
        .map(|(kind, value)| format!("{kind}={value}"))
        .collect();
    assert_eq!(
        parts.join(";"),
        "day=1;literal=.;month=1;literal=.;year=1970;literal=, ;hour=00;literal=:;minute=00;literal=:;second=00"
    );
}
