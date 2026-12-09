//! `timeStyle: "full"` in the locales whose CLDR full time pattern is not the
//! long one with a long zone name.
//!
//! ICU4X formats a full time as its long time pattern with the specific long
//! zone name (`15:05:09 中央ヨーロッパ標準時`). CLDR's classical full time
//! pattern, which V8 on ICU4C formats (and Electron 44 shows), differs in
//! seven base locales: Japanese spells the fields out (`H時mm分ss秒 zzzz`),
//! Spanish/Catalan/Croatian parenthesize the zone, Czech/Belarusian join it
//! with a comma, Belarusian/Croatian/Yoruba pad the hour. ICU4X data has no
//! classical full patterns, so the patterns are this table (CLDR 48, derived
//! from ICU 78's `timeStyle: "full"` against `"long"` for every locale; region
//! variants with the base locale's 24-hour default share it, except the
//! Latin-American Spanish family, whose parent is `es-419`).
//!
//! Applied to the parts ICU4X produced (hour, minute, second and zone name
//! values), only for a time-only full style in the locale's own 24-hour cycle.

/// One element of a full time pattern.
#[derive(Clone, Copy)]
enum Tok {
    /// The hour, at least this many digits.
    Hour(usize),
    Minute,
    Second,
    Zone,
    Lit(&'static str),
}

use Tok::{Hour, Lit, Minute, Second, Zone};

const PARENS: &[Tok] = &[
    Hour(1),
    Lit(":"),
    Minute,
    Lit(":"),
    Second,
    Lit(" ("),
    Zone,
    Lit(")"),
];

fn template(language: &str) -> Option<&'static [Tok]> {
    Some(match language {
        "be" => &[Hour(2), Lit(":"), Minute, Lit(":"), Second, Lit(", "), Zone],
        "ca" | "es" => PARENS,
        "cs" => &[Hour(1), Lit(":"), Minute, Lit(":"), Second, Lit(", "), Zone],
        "hr" => &[
            Hour(2),
            Lit(":"),
            Minute,
            Lit(":"),
            Second,
            Lit(" ("),
            Zone,
            Lit(")"),
        ],
        "ja" => &[
            Hour(1),
            Lit("時"),
            Minute,
            Lit("分"),
            Second,
            Lit("秒 "),
            Zone,
        ],
        "yo" => &[Hour(2), Lit(":"), Minute, Lit(":"), Second, Lit(" "), Zone],
        _ => return None,
    })
}

/// CLDR `parentLocales`: Spanish regions whose parent is `es-419`.
const ES_419_REGIONS: &[&str] = &[
    "419", "AR", "BO", "BR", "BZ", "CL", "CO", "CR", "CU", "DO", "EC", "GT", "HN", "JP", "MX",
    "NI", "PA", "PE", "PR", "PY", "SV", "US", "UY", "VE",
];

fn locale_template(locale: &str) -> Option<&'static [Tok]> {
    let mut subtags = locale.split(['-', '_']);
    let language = subtags.next()?.to_ascii_lowercase();
    if language == "es" {
        let region = subtags.find(|s| {
            (s.len() == 2 && s.chars().all(|c| c.is_ascii_alphabetic()))
                || (s.len() == 3 && s.chars().all(|c| c.is_ascii_digit()))
        });
        if region.is_some_and(|r| ES_419_REGIONS.contains(&r.to_ascii_uppercase().as_str())) {
            return None;
        }
    }
    template(&language)
}

/// The full-time parts of `parts` re-composed in the locale's CLDR full time
/// pattern, or `None` when the locale has none of its own (the ICU4X parts
/// stand) or a field is missing.
pub(super) fn recompose(
    locale: &str,
    default_hour_cycle: Option<&str>,
    hour_cycle: &str,
    parts: &[(&'static str, String)],
) -> Option<Vec<(&'static str, String)>> {
    let tokens = locale_template(locale)?;
    if default_hour_cycle != Some("h23") || hour_cycle != "h23" {
        return None;
    }
    let value = |kind: &str| {
        parts
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, v)| v.clone())
    };
    let (hour, minute, second, zone) = (
        value("hour")?,
        value("minute")?,
        value("second")?,
        value("timeZoneName")?,
    );
    Some(
        tokens
            .iter()
            .map(|token| match *token {
                Hour(width) => (
                    "hour",
                    if hour.chars().count() < width && hour.chars().all(|c| c.is_ascii_digit()) {
                        format!("{hour:0>width$}")
                    } else {
                        hour.clone()
                    },
                ),
                Minute => ("minute", minute.clone()),
                Second => ("second", second.clone()),
                Zone => ("timeZoneName", zone.clone()),
                Lit(text) => ("literal", text.to_string()),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icu_parts(hour: &str) -> Vec<(&'static str, String)> {
        vec![
            ("hour", hour.to_string()),
            ("literal", ":".to_string()),
            ("minute", "05".to_string()),
            ("literal", ":".to_string()),
            ("second", "09".to_string()),
            ("literal", " ".to_string()),
            ("timeZoneName", "Z".to_string()),
        ]
    }

    fn joined(locale: &str, hour: &str) -> Option<String> {
        recompose(locale, Some("h23"), "h23", &icu_parts(hour))
            .map(|parts| parts.into_iter().map(|(_, v)| v).collect())
    }

    /// Electron 44 (V8 on ICU4C, CLDR 48), `timeStyle: "full"`, Europe/Berlin.
    #[test]
    fn full_time_patterns_match_electron() {
        assert_eq!(joined("ja-JP", "15").as_deref(), Some("15時05分09秒 Z"));
        assert_eq!(joined("ja", "5").as_deref(), Some("5時05分09秒 Z"));
        assert_eq!(joined("es-ES", "15").as_deref(), Some("15:05:09 (Z)"));
        assert_eq!(
            joined("ca-ES-valencia", "15").as_deref(),
            Some("15:05:09 (Z)")
        );
        assert_eq!(joined("cs-CZ", "5").as_deref(), Some("5:05:09, Z"));
        assert_eq!(joined("be", "5").as_deref(), Some("05:05:09, Z"));
        assert_eq!(joined("hr-BA", "5").as_deref(), Some("05:05:09 (Z)"));
        assert_eq!(joined("yo", "5").as_deref(), Some("05:05:09 Z"));
    }

    #[test]
    fn other_locales_and_cycles_keep_the_icu4x_parts() {
        assert_eq!(joined("de-DE", "15"), None);
        assert_eq!(joined("en-US", "3"), None);
        // es-419 family (es-BR has a 24-hour default but es-419's pattern).
        assert_eq!(joined("es-BR", "15"), None);
        assert_eq!(joined("es-419", "15"), None);
        assert!(recompose("ja", Some("h23"), "h11", &icu_parts("3")).is_none());
        assert!(recompose("es-MX", Some("h12"), "h23", &icu_parts("15")).is_none());
    }
}
