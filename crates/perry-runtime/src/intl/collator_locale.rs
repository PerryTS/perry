//! What ICU's collation data gives a language, as V8 reports it in
//! `Intl.Collator`'s `resolvedOptions()` (ICU 78): the collation types it
//! provides, and the defaults a tailoring sets (`zh` sorts by `pinyin`,
//! `zh-TW` by `stroke`; Danish puts upper case first).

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
    is_root(collation) || language_types(&lang).contains(&collation)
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

/// Collations that only the root has: they replace the locale's own tailoring,
/// with its defaults.
pub(crate) fn is_root(collation: &str) -> bool {
    matches!(collation, "emoji" | "eor")
}

/// The tailoring's own `caseFirst` default (CLDR `[caseFirst upper]`).
pub(crate) fn default_case_first(base: &str, collation: &str) -> &'static str {
    match base.split('-').next().unwrap_or("") {
        _ if is_root(collation) => "false",
        "da" | "mt" => "upper",
        _ => "false",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Electron 44 (out/js-semantics-intl-full-electron-20261101-1, Collator|*|resolved).
    #[test]
    fn defaults_match_v8() {
        assert_eq!(default_type("zh-CN"), "pinyin");
        assert_eq!(default_type("zh-TW"), "stroke");
        assert_eq!(default_type("de"), "default");
        assert!(supports("es", "trad") && supports("zh", "stroke") && supports("de", "eor"));
        assert!(!supports("en", "phonebk") && !supports("sv", "reformed"));
        assert_eq!(default_case_first("da", "default"), "upper");
        assert_eq!(default_case_first("da", "emoji"), "false");
    }
}
