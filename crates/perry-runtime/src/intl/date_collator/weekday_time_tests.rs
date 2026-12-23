//! Node 26.12.1 oracle cases for a weekday with a time (#16438): CLDR's
//! `availableFormats` pattern (`E, HH:mm`, `H:mm (E)`), not the date-time
//! glue. Only `intl-full-data` has the locale's time patterns.

use super::locale_time_tests::check;

#[test]
fn weekday_with_time_uses_the_locale_pattern() {
    check(&[
        (
            "de-DE",
            r#"{"weekday":"long","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "Dienstag, 14:07",
            "weekday=Dienstag;literal=, ;hour=14;literal=:;minute=07",
        ),
        (
            "fr-FR",
            r#"{"weekday":"long","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "mardi 14:07",
            "weekday=mardi;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "ja-JP",
            r#"{"weekday":"long","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "14:07 (火曜日)",
            "hour=14;literal=:;minute=07;literal= (;weekday=火曜日;literal=)",
        ),
        (
            "de-DE",
            r#"{"weekday":"short","hour":"numeric","minute":"2-digit","second":"2-digit","timeZone":"UTC"}"#,
            1709629629000.0,
            "Di., 09:07:09",
            "weekday=Di.;literal=, ;hour=09;literal=:;minute=07;literal=:;second=09",
        ),
        (
            "de-DE",
            r#"{"weekday":"long","hour":"numeric","minute":"2-digit","hour12":true,"timeZone":"UTC"}"#,
            1709647620000.0,
            "Dienstag 2:07 PM",
            "weekday=Dienstag;literal= ;hour=2;literal=:;minute=07;literal= ;dayPeriod=PM",
        ),
        (
            "ja-JP",
            r#"{"weekday":"short","hour":"numeric","minute":"2-digit","hour12":true,"timeZone":"UTC"}"#,
            1709647620000.0,
            "午後2:07 (火)",
            "dayPeriod=午後;hour=2;literal=:;minute=07;literal= (;weekday=火;literal=)",
        ),
        (
            "en-US",
            r#"{"weekday":"long","hour":"2-digit","minute":"2-digit","timeZone":"UTC"}"#,
            1709629620000.0,
            "Tuesday 09:07 AM",
            "weekday=Tuesday;literal= ;hour=09;literal=:;minute=07;literal= ;dayPeriod=AM",
        ),
        (
            "af-ZA",
            r#"{"weekday":"long","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1709629620000.0,
            "Dinsdag 09:07",
            "weekday=Dinsdag;literal= ;hour=09;literal=:;minute=07",
        ),
        (
            "de-DE",
            r#"{"weekday":"long","hour":"numeric","minute":"2-digit","hourCycle":"h24","timeZone":"UTC"}"#,
            1709597220000.0,
            "Dienstag, 24:07",
            "weekday=Dienstag;literal=, ;hour=24;literal=:;minute=07",
        ),
        (
            "ko-KR",
            r#"{"weekday":"short","hour":"numeric","minute":"2-digit","timeZone":"UTC"}"#,
            1709647620000.0,
            "(화) 오후 2:07",
            "literal=(;weekday=화;literal=) ;dayPeriod=오후;literal= ;hour=2;literal=:;minute=07",
        ),
    ]);
}
