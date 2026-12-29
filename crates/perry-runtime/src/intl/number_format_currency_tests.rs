//! Node 26.12.1 oracle cases for `Intl.NumberFormat` style `currency` without
//! `intl-full-data`: the locale's CLDR currency pattern and symbol, ICU's
//! currency fraction digits (`TWD` 2, `JPY` 0, `KWD` 3) and half-expand
//! rounding of the shortest decimal (`0.125` -> `0.13`), and style `percent`
//! on the locale's CLDR percent pattern and sign.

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

/// `(format(value), formatToParts(value))` of a fresh NumberFormat.
fn format_and_parts(locale: &str, options: &str, value: f64) -> (String, String) {
    let global = crate::object::js_get_global_this();
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = get(get(global, "Intl"), "NumberFormat");
    let ctor = JSValue::from_bits(ctor.to_bits()).as_pointer::<ClosureHeader>();
    let locales = scope.root_nanbox_f64(string_value(locale));
    let options = scope.root_nanbox_f64({
        let ptr = js_string_from_bytes(options.as_ptr(), options.len() as u32);
        f64::from_bits(unsafe { crate::json::js_json_parse(ptr) }.bits())
    });
    let nf = scope.root_nanbox_f64(make_instance(
        ctor,
        KIND_NUMBER,
        locales.get_nanbox_f64(),
        options.get_nanbox_f64(),
    ));
    let text = value_to_string(call(nf.get_nanbox_f64(), "format", &[value]));
    let parts = scope.root_nanbox_f64(call(nf.get_nanbox_f64(), "formatToParts", &[value]));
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

#[test]
fn currency_uses_the_locale_pattern_symbol_and_digits() {
    let cases: &[(&str, &str, f64, &str, &str)] = &[
        (
            "zh-TW",
            r#"{"style":"currency","currency":"TWD"}"#,
            1234.5,
            "$1,234.50",
            "currency=$;integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"TWD"}"#,
            1234.5,
            "NT$1,234.50",
            "currency=NT$;integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "ja-JP",
            r#"{"style":"currency","currency":"JPY"}"#,
            1234.5,
            "￥1,235",
            "currency=￥;integer=1;group=,;integer=235",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"JPY"}"#,
            1234.5,
            "¥1,235",
            "currency=¥;integer=1;group=,;integer=235",
        ),
        (
            "de-DE",
            r#"{"style":"currency","currency":"JPY"}"#,
            1234.5,
            "1.235\u{a0}¥",
            "integer=1;group=.;integer=235;literal=\u{a0};currency=¥",
        ),
        (
            "ja-JP",
            r#"{"style":"currency","currency":"JPY"}"#,
            -1235.5,
            "-￥1,236",
            "minusSign=-;currency=￥;integer=1;group=,;integer=236",
        ),
        (
            "zh-TW",
            r#"{"style":"currency","currency":"USD"}"#,
            1234.5,
            "US$1,234.50",
            "currency=US$;integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"USD"}"#,
            0.125,
            "$0.13",
            "currency=$;integer=0;decimal=.;fraction=13",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"USD"}"#,
            2.675,
            "$2.68",
            "currency=$;integer=2;decimal=.;fraction=68",
        ),
        (
            "de-DE",
            r#"{"style":"currency","currency":"EUR"}"#,
            -1234.5,
            "-1.234,50\u{a0}€",
            "minusSign=-;integer=1;group=.;integer=234;decimal=,;fraction=50;literal=\u{a0};currency=€",
        ),
        (
            "fr-FR",
            r#"{"style":"currency","currency":"EUR"}"#,
            1234.5,
            "1\u{202f}234,50\u{a0}€",
            "integer=1;group=\u{202f};integer=234;decimal=,;fraction=50;literal=\u{a0};currency=€",
        ),
        (
            "en-GB",
            r#"{"style":"currency","currency":"GBP"}"#,
            1234.5,
            "£1,234.50",
            "currency=£;integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "ko-KR",
            r#"{"style":"currency","currency":"KRW"}"#,
            1234.5,
            "₩1,235",
            "currency=₩;integer=1;group=,;integer=235",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"CHF"}"#,
            1234.5,
            "CHF\u{a0}1,234.50",
            "currency=CHF;literal=\u{a0};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"KWD"}"#,
            1234.5,
            "KWD\u{a0}1,234.500",
            "currency=KWD;literal=\u{a0};integer=1;group=,;integer=234;decimal=.;fraction=500",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"USD","currencyDisplay":"code"}"#,
            1234.5,
            "USD\u{a0}1,234.50",
            "currency=USD;literal=\u{a0};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"TWD","currencyDisplay":"narrowSymbol"}"#,
            1234.5,
            "$1,234.50",
            "currency=$;integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "zh-TW",
            r#"{"style":"currency","currency":"TWD","signDisplay":"always"}"#,
            1234.5,
            "+$1,234.50",
            "plusSign=+;currency=$;integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "de-AT",
            r#"{"style":"currency","currency":"EUR"}"#,
            1234.5,
            "\u{20ac}\u{a0}1.234,50",
            "currency=\u{20ac};literal=\u{a0};integer=1;group=.;integer=234;decimal=,;fraction=50",
        ),
        (
            "fr-CH",
            r#"{"style":"currency","currency":"CHF"}"#,
            1234.5,
            "1'234.50\u{a0}CHF",
            "integer=1;group=';integer=234;decimal=.;fraction=50;literal=\u{a0};currency=CHF",
        ),
        (
            "en-DE",
            r#"{"style":"currency","currency":"EUR"}"#,
            1234.5,
            "\u{20ac}1,234.50",
            "currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-SE",
            r#"{"style":"currency","currency":"EUR"}"#,
            1234.5,
            "\u{20ac}1,234.50",
            "currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-SE",
            r#"{"style":"currency","currency":"SEK"}"#,
            1234.5,
            "1\u{a0}234,50\u{a0}kr",
            "integer=1;group=\u{a0};integer=234;decimal=,;fraction=50;literal=\u{a0};currency=kr",
        ),
        (
            "fa",
            r#"{"style":"currency","currency":"USD"}"#,
            -1234.5,
            "\u{200e}\u{2212}\u{200e}$\u{6f1}\u{66c}\u{6f2}\u{6f3}\u{6f4}\u{66b}\u{6f5}\u{6f0}",
            "literal=\u{200e};minusSign=\u{2212};literal=\u{200e};currency=$;integer=\u{6f1};group=\u{66c};integer=\u{6f2}\u{6f3}\u{6f4};decimal=\u{66b};fraction=\u{6f5}\u{6f0}",
        ),
        (
            "de-AT",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            -1234.5,
            "-\u{20ac}\u{a0}1.234,50",
            "minusSign=-;currency=\u{20ac};literal=\u{a0};integer=1;group=.;integer=234;decimal=,;fraction=50",
        ),
        (
            "de-AT",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            1234.5,
            "\u{20ac}\u{a0}1.234,50",
            "currency=\u{20ac};literal=\u{a0};integer=1;group=.;integer=234;decimal=,;fraction=50",
        ),
        (
            "de-AT",
            r#"{"style":"currency","currency":"EUR"}"#,
            -1234.5,
            "-\u{20ac}\u{a0}1.234,50",
            "minusSign=-;currency=\u{20ac};literal=\u{a0};integer=1;group=.;integer=234;decimal=,;fraction=50",
        ),
        (
            "fr-CH",
            r#"{"style":"currency","currency":"CHF","currencySign":"accounting"}"#,
            -1234.5,
            "(1'234.50\u{a0}CHF)",
            "literal=(;integer=1;group=';integer=234;decimal=.;fraction=50;literal=\u{a0};currency=CHF;literal=)",
        ),
        (
            "fr-CH",
            r#"{"style":"currency","currency":"CHF","currencySign":"accounting"}"#,
            1234.5,
            "1'234.50\u{a0}CHF",
            "integer=1;group=';integer=234;decimal=.;fraction=50;literal=\u{a0};currency=CHF",
        ),
        (
            "fr-CH",
            r#"{"style":"currency","currency":"CHF"}"#,
            -1234.5,
            "-1'234.50\u{a0}CHF",
            "minusSign=-;integer=1;group=';integer=234;decimal=.;fraction=50;literal=\u{a0};currency=CHF",
        ),
        (
            "en-DE",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            -1234.5,
            "-\u{20ac}1,234.50",
            "minusSign=-;currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-DE",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            1234.5,
            "\u{20ac}1,234.50",
            "currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-DE",
            r#"{"style":"currency","currency":"EUR"}"#,
            -1234.5,
            "-\u{20ac}1,234.50",
            "minusSign=-;currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-SE",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            -1234.5,
            "-\u{20ac}1,234.50",
            "minusSign=-;currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-SE",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            1234.5,
            "\u{20ac}1,234.50",
            "currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-SE",
            r#"{"style":"currency","currency":"EUR"}"#,
            -1234.5,
            "-\u{20ac}1,234.50",
            "minusSign=-;currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-CH",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            -1234.5,
            "-\u{20ac}1,234.50",
            "minusSign=-;currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-CH",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            1234.5,
            "\u{20ac}1,234.50",
            "currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "en-CH",
            r#"{"style":"currency","currency":"EUR"}"#,
            -1234.5,
            "-\u{20ac}1,234.50",
            "minusSign=-;currency=\u{20ac};integer=1;group=,;integer=234;decimal=.;fraction=50",
        ),
        (
            "de-DE",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            -1234.5,
            "-1.234,50\u{a0}\u{20ac}",
            "minusSign=-;integer=1;group=.;integer=234;decimal=,;fraction=50;literal=\u{a0};currency=\u{20ac}",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"USD","currencySign":"accounting"}"#,
            -1234.5,
            "($1,234.50)",
            "literal=(;currency=$;integer=1;group=,;integer=234;decimal=.;fraction=50;literal=)",
        ),
        (
            "en-US",
            r#"{"style":"currency","currency":"CHF","currencySign":"accounting"}"#,
            -1234.5,
            "(CHF\u{a0}1,234.50)",
            "literal=(;currency=CHF;literal=\u{a0};integer=1;group=,;integer=234;decimal=.;fraction=50;literal=)",
        ),
        (
            "nl-NL",
            r#"{"style":"currency","currency":"EUR"}"#,
            -1234.5,
            "\u{20ac}\u{a0}-1.234,50",
            "currency=\u{20ac};literal=\u{a0};minusSign=-;integer=1;group=.;integer=234;decimal=,;fraction=50",
        ),
        (
            "nl-NL",
            r#"{"style":"currency","currency":"EUR","currencySign":"accounting"}"#,
            -1234.5,
            "(\u{20ac}\u{a0}1.234,50)",
            "literal=(;currency=\u{20ac};literal=\u{a0};integer=1;group=.;integer=234;decimal=,;fraction=50;literal=)",
        ),
        (
            "ja-JP",
            r#"{"style":"currency","currency":"JPY","currencySign":"accounting"}"#,
            -1234.5,
            "(\u{ffe5}1,235)",
            "literal=(;currency=\u{ffe5};integer=1;group=,;integer=235;literal=)",
        ),
    ];
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|&(locale, options, value, format, parts)| {
            let got = format_and_parts(locale, options, value);
            (got != (format.to_string(), parts.to_string())).then(|| {
                format!(
                    "{locale} {options} {value}\n  node  {format:?} {parts:?}\n  perry {:?} {:?}",
                    got.0, got.1
                )
            })
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Style `percent` takes the locale's CLDR percent pattern and sign (#16111).
/// A numbering system the locale has no pattern for keeps the plain suffix
/// (Node: `\u{665}\u{660}\u{66a}\u{61c}`).
#[test]
fn percent_uses_the_locale_pattern_and_sign() {
    let cases: &[(&str, f64, &str, &str)] = &[
        (
            "de-CH",
            -0.12345,
            "-12%",
            "minusSign=-;integer=12;percentSign=%",
        ),
        ("de-CH", 0.5, "50%", "integer=50;percentSign=%"),
        (
            "de-DE",
            -0.12345,
            "-12\u{a0}%",
            "minusSign=-;integer=12;literal=\u{a0};percentSign=%",
        ),
        (
            "de-DE",
            0.5,
            "50\u{a0}%",
            "integer=50;literal=\u{a0};percentSign=%",
        ),
        (
            "fr-FR",
            -0.12345,
            "-12\u{a0}%",
            "minusSign=-;integer=12;literal=\u{a0};percentSign=%",
        ),
        (
            "fr-FR",
            0.5,
            "50\u{a0}%",
            "integer=50;literal=\u{a0};percentSign=%",
        ),
        (
            "sv",
            -0.12345,
            "\u{2212}12\u{a0}%",
            "minusSign=\u{2212};integer=12;literal=\u{a0};percentSign=%",
        ),
        (
            "sv",
            0.5,
            "50\u{a0}%",
            "integer=50;literal=\u{a0};percentSign=%",
        ),
        (
            "tr",
            -0.12345,
            "-%12",
            "minusSign=-;percentSign=%;integer=12",
        ),
        ("tr", 0.5, "%50", "percentSign=%;integer=50"),
        (
            "eu",
            -0.12345,
            "\u{2212}%\u{a0}12",
            "minusSign=\u{2212};percentSign=%;literal=\u{a0};integer=12",
        ),
        (
            "eu",
            0.5,
            "%\u{a0}50",
            "percentSign=%;literal=\u{a0};integer=50",
        ),
        (
            "ar-EG",
            -0.12345,
            "\u{61c}-\u{661}\u{662}\u{66a}\u{61c}",
            "literal=\u{61c};minusSign=-;integer=\u{661}\u{662};percentSign=\u{66a};literal=\u{61c}",
        ),
        (
            "ar-EG",
            0.5,
            "\u{665}\u{660}\u{66a}\u{61c}",
            "integer=\u{665}\u{660};percentSign=\u{66a};literal=\u{61c}",
        ),
        (
            "ar",
            -0.12345,
            "\u{200e}-12\u{200e}%\u{200e}",
            "literal=\u{200e};minusSign=-;integer=12;literal=\u{200e};percentSign=%;literal=\u{200e}",
        ),
        (
            "ar",
            0.5,
            "50\u{200e}%\u{200e}",
            "integer=50;literal=\u{200e};percentSign=%;literal=\u{200e}",
        ),
        (
            "fa",
            -0.12345,
            "\u{200e}\u{2212}\u{6f1}\u{6f2}\u{66a}",
            "literal=\u{200e};minusSign=\u{2212};integer=\u{6f1}\u{6f2};percentSign=\u{66a}",
        ),
        (
            "fa",
            0.5,
            "\u{6f5}\u{6f0}\u{66a}",
            "integer=\u{6f5}\u{6f0};percentSign=\u{66a}",
        ),
        (
            "ru",
            -0.12345,
            "-12\u{a0}%",
            "minusSign=-;integer=12;literal=\u{a0};percentSign=%",
        ),
        (
            "ru",
            0.5,
            "50\u{a0}%",
            "integer=50;literal=\u{a0};percentSign=%",
        ),
        (
            "es",
            -0.12345,
            "-12\u{a0}%",
            "minusSign=-;integer=12;literal=\u{a0};percentSign=%",
        ),
        (
            "es",
            0.5,
            "50\u{a0}%",
            "integer=50;literal=\u{a0};percentSign=%",
        ),
        (
            "en-US",
            -0.12345,
            "-12%",
            "minusSign=-;integer=12;percentSign=%",
        ),
        ("en-US", 0.5, "50%", "integer=50;percentSign=%"),
        (
            "ku",
            -0.12345,
            "-%12",
            "minusSign=-;percentSign=%;integer=12",
        ),
        ("ku", 0.5, "%50", "percentSign=%;integer=50"),
        (
            "fr-FR",
            f64::NAN,
            "NaN\u{a0}%",
            "nan=NaN;literal=\u{a0};percentSign=%",
        ),
        (
            "tr-u-nu-arab",
            0.5,
            "\u{665}\u{660}%",
            "integer=\u{665}\u{660};percentSign=%",
        ),
    ];
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|&(locale, value, text, parts)| {
            let got = format_and_parts(locale, r#"{"style":"percent"}"#, value);
            (got != (text.to_string(), parts.to_string()))
                .then(|| format!("{locale} {value}\n  node  {text:?} {parts:?}\n  perry {got:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
