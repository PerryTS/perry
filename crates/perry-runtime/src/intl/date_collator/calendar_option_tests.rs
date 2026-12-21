//! Node 26.12.1 oracle cases for a `calendar` option that differs from the
//! locale's own calendar (#16436), in every `intl-datetime` build.

use super::locale_time_tests::check;

#[test]
fn calendar_option_reaches_the_formatter() {
    check(&[
        (
            "th-TH",
            r#"{"calendar":"gregory","timeZone":"UTC"}"#,
            1709647620000.0,
            "5/3/2024",
            "day=5;literal=/;month=3;literal=/;year=2024",
        ),
        (
            "th-TH",
            r#"{"calendar":"gregory","dateStyle":"long","timeZone":"UTC"}"#,
            1709647620000.0,
            "5 มีนาคม ค.ศ. 2024",
            "day=5;literal= ;month=มีนาคม;literal= ;era=ค.ศ.;literal= ;year=2024",
        ),
        (
            "th-TH",
            r#"{"calendar":"gregory","dateStyle":"short","timeStyle":"short","timeZone":"UTC"}"#,
            1709647620000.0,
            "5/3/24 14:07",
            "day=5;literal=/;month=3;literal=/;year=24;literal= ;hour=14;literal=:;minute=07",
        ),
        (
            "th-TH",
            r#"{"dateStyle":"long","timeZone":"UTC"}"#,
            1709647620000.0,
            "5 มีนาคม 2567",
            "day=5;literal= ;month=มีนาคม;literal= ;year=2567",
        ),
    ]);
}
