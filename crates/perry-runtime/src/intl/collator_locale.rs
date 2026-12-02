//! ICU's collation locale data as V8 reports it in `Intl.Collator`'s
//! `resolvedOptions()` (Electron 44, ICU 78): the collator's data locale
//! (`en-GB` → `en`, `de-DE` → `de`, but `fr-CA` and the `zh` regions keep
//! their own tailorings), the collation types a language provides, and the
//! defaults a tailoring sets (`zh` sorts by `pinyin`, `zh-TW` by `stroke`;
//! Danish puts upper case first).

/// Locales with their own entry in ICU's collation data (`coll/*.txt`); every
/// other region falls back to its language.
pub(super) const REGIONAL: &[&str] = &[
    "de-AT", "en-US", "fa-AF", "fr-CA", "zh-CN", "zh-HK", "zh-MO", "zh-SG", "zh-TW",
];

/// The collator data locale for a base name without extensions.
pub(crate) fn data_locale(base: &str) -> String {
    let mut parts = base.split('-');
    let lang = parts.next().unwrap_or("").to_ascii_lowercase();
    let rest: Vec<&str> = parts.collect();
    let region = rest
        .iter()
        .find(|p| p.len() == 2 || (p.len() == 3 && p.chars().all(|c| c.is_ascii_digit())))
        .map(|p| p.to_ascii_uppercase());
    if let Some(region) = region {
        let candidate = format!("{lang}-{region}");
        if REGIONAL.contains(&candidate.as_str()) {
            return candidate;
        }
    }
    lang
}

/// Collation types (`-u-co-`) Chromium's ICU data provides for a language,
/// beyond the root-wide `emoji` and `eor` (Intl.supportedValuesOf("collation")
/// in Electron 44 lists exactly these ten).
fn language_types(lang: &str) -> &'static [&'static str] {
    match lang {
        "ar" => &["compat"],
        "bn" | "fi" | "kn" | "vi" => &["trad"],
        "de" => &["phonebk"],
        "es" => &["trad"],
        "ja" => &["unihan"],
        "ko" => &["searchjl", "unihan"],
        "zh" => &["pinyin", "stroke", "unihan", "zhuyin"],
        _ => &[],
    }
}

pub(crate) fn supports(base: &str, collation: &str) -> bool {
    let lang = base.split('-').next().unwrap_or("").to_ascii_lowercase();
    matches!(collation, "emoji" | "eor") || language_types(&lang).contains(&collation)
}

/// The collation `resolvedOptions().collation` reports for `default`.
pub(crate) fn default_type(base: &str) -> &'static str {
    let lower = base.to_ascii_lowercase();
    if lower == "zh-tw" || lower == "zh-hk" || lower == "zh-mo" || lower.starts_with("zh-hant") {
        "stroke"
    } else if lower == "zh" || lower.starts_with("zh-") {
        "pinyin"
    } else {
        "default"
    }
}

/// The tailoring's own `caseFirst` default (CLDR `[caseFirst upper]`).
pub(crate) fn default_case_first(base: &str) -> &'static str {
    match base.split('-').next().unwrap_or("") {
        "da" | "mt" => "upper",
        _ => "false",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Electron 44 (out/js-semantics-intl-full-electron-20261101-1, Collator|*|resolved).
    #[test]
    fn data_locales_match_v8() {
        for (requested, resolved) in [
            ("en-US", "en-US"),
            ("en-GB", "en"),
            ("de-DE", "de"),
            ("fr-CA", "fr-CA"),
            ("zh-CN", "zh-CN"),
            ("zh-TW", "zh-TW"),
            ("ja-JP", "ja"),
            ("sv", "sv"),
        ] {
            assert_eq!(data_locale(requested), resolved, "{requested}");
        }
        assert_eq!(default_type("zh-CN"), "pinyin");
        assert_eq!(default_type("zh-TW"), "stroke");
        assert_eq!(default_type("de"), "default");
        assert!(supports("es", "trad") && supports("zh", "stroke") && supports("de", "eor"));
        assert!(!supports("en", "phonebk") && !supports("sv", "reformed"));
        assert_eq!(default_case_first("da"), "upper");
    }
}
