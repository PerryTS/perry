//! Node 26.12.1 oracle cases for `{year: "numeric", month: "2-digit", day:
//! "2-digit"}` (#16437), in every `intl-datetime` build: the locale's
//! pattern, calendar and digits.

use super::locale_time_tests::check;

#[test]
fn two_digit_month_and_day_use_the_locale_pattern() {
    check(&[
        (
            "de-DE",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "05.03.2024",
            "day=05;literal=.;month=03;literal=.;year=2024",
        ),
        (
            "th-TH",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "05/03/2567",
            "day=05;literal=/;month=03;literal=/;year=2567",
        ),
        (
            "ar-EG",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "٠٥‏/٠٣‏/٢٠٢٤",
            "day=٠٥;literal=‏/;month=٠٣;literal=‏/;year=٢٠٢٤",
        ),
        (
            "en-US",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "03/05/2024",
            "month=03;literal=/;day=05;literal=/;year=2024",
        ),
        (
            "ja-JP",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "2024/03/05",
            "year=2024;literal=/;month=03;literal=/;day=05",
        ),
        (
            "fa-IR",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "۱۴۰۲/۱۲/۱۵",
            "year=۱۴۰۲;literal=/;month=۱۲;literal=/;day=۱۵",
        ),
        (
            "sr-RS",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "05.03.2024.",
            "day=05;literal=.;month=03;literal=.;year=2024;literal=.",
        ),
        (
            "it-CH",
            r#"{"year":"numeric","month":"2-digit","day":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "05.03.2024",
            "day=05;literal=.;month=03;literal=.;year=2024",
        ),
    ]);
}
