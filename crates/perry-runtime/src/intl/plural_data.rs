//! CLDR plural rules (ICU4X `icu_plurals` compiled data) for `Intl.PluralRules`
//! and the plural-dependent forms of the other formatters.
//!
//! Selection follows ECMA-402 ResolvePlural: the caller first renders the value
//! with the formatter's digit options (`FormatNumericToString`, so `1` with
//! `minimumFractionDigits: 2` is the string `1.00`), and the category is chosen
//! from the operands of that decimal string. Compact/scientific notation also
//! carries the CLDR `c`/`e` exponent operand (French `1 M` is "many").

use fixed_decimal::{CompactDecimal, Decimal};
use icu_locale_core::Locale;
use icu_plurals::provider::{PluralsCardinalV1, PluralsOrdinalV1};
use icu_plurals::{
    PluralCategory, PluralOperands, PluralRuleType, PluralRules, PluralRulesOptions,
    PluralRulesPreferences, PluralRulesWithRanges,
};
use icu_provider::{DataIdentifierBorrowed, DataLocale, DataProvider, DataRequest};

pub(crate) fn category_name(category: PluralCategory) -> &'static str {
    match category {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

fn preferences(locale: &str) -> Option<PluralRulesPreferences> {
    let locale: Locale = locale.parse().ok()?;
    Some((&locale).into())
}

fn options(ordinal: bool) -> PluralRulesOptions {
    let mut options = PluralRulesOptions::default();
    options.rule_type = Some(if ordinal {
        PluralRuleType::Ordinal
    } else {
        PluralRuleType::Cardinal
    });
    options
}

fn rules(locale: &str, ordinal: bool) -> Option<PluralRules> {
    PluralRules::try_new(preferences(locale)?, options(ordinal)).ok()
}

/// The locale's plural categories in ECMA-402 order (zero, one, two, few,
/// many, other) — `resolvedOptions().pluralCategories`.
pub(crate) fn categories(locale: &str, ordinal: bool) -> Option<Vec<&'static str>> {
    Some(
        rules(locale, ordinal)?
            .categories()
            .map(category_name)
            .collect(),
    )
}

/// Operands for a non-negative decimal digit string (`"1.50"`) scaled by the
/// compact/scientific exponent `exponent` (0 for standard notation).
fn operands(digits: &str, exponent: u8) -> Option<PluralOperands> {
    let decimal = Decimal::try_from_str(digits).ok()?;
    Some(if exponent == 0 {
        PluralOperands::from(&decimal)
    } else {
        PluralOperands::from(&CompactDecimal::from_significand_and_exponent(
            decimal, exponent,
        ))
    })
}

/// Category of the already-formatted decimal `digits` (no grouping, ASCII
/// digits, `.` decimal point, no sign).
pub(crate) fn select(
    locale: &str,
    ordinal: bool,
    digits: &str,
    exponent: u8,
) -> Option<&'static str> {
    let rules = rules(locale, ordinal)?;
    Some(category_name(
        rules.category_for(operands(digits, exponent)?),
    ))
}

/// The cardinal rules of `locale` and the operands of `digits` (for ICU4X
/// plural-element data such as currency long names).
#[cfg(feature = "intl-full-data")]
pub(crate) fn rules_and_operands(
    locale: &str,
    digits: &str,
    exponent: u8,
) -> Option<(PluralRules, PluralOperands)> {
    Some((rules(locale, false)?, operands(digits, exponent)?))
}

/// `PluralRules.prototype.selectRange` category from the CLDR plural ranges.
pub(crate) fn select_range(
    locale: &str,
    ordinal: bool,
    start_digits: &str,
    end_digits: &str,
) -> Option<&'static str> {
    let ranges = PluralRulesWithRanges::try_new(preferences(locale)?, options(ordinal)).ok()?;
    Some(category_name(ranges.category_for_range(
        operands(start_digits, 0)?,
        operands(end_digits, 0)?,
    )))
}

fn same_rules(locale: &str, parent: &str, ordinal: bool) -> bool {
    fn load<M>(locale: &str) -> Option<icu_provider::DataPayload<M>>
    where
        M: icu_provider::DataMarker,
        icu_plurals::provider::Baked: DataProvider<M>,
    {
        let locale: Locale = locale.parse().ok()?;
        let data_locale = DataLocale::from(&locale);
        icu_plurals::provider::Baked
            .load(DataRequest {
                id: DataIdentifierBorrowed::for_locale(&data_locale),
                ..Default::default()
            })
            .ok()
            .map(|response| response.payload)
    }
    if ordinal {
        let (Some(a), Some(b)) = (
            load::<PluralsOrdinalV1>(locale),
            load::<PluralsOrdinalV1>(parent),
        ) else {
            return false;
        };
        a.get() == b.get()
    } else {
        let (Some(a), Some(b)) = (
            load::<PluralsCardinalV1>(locale),
            load::<PluralsCardinalV1>(parent),
        ) else {
            return false;
        };
        a.get() == b.get()
    }
}

/// ResolveLocale for PluralRules. CLDR (and therefore ICU's available-locale
/// list, which V8 resolves against) defines plural rules per language, with a
/// few regional exceptions (`pt-PT`). Walk up the locale's parent chain while
/// the parent's rules are identical, so `en-DE` resolves to `en` and `pt-BR`
/// to `pt` but `pt-PT` stays `pt-PT`. Unicode extensions are not relevant to
/// PluralRules and are dropped.
pub(crate) fn resolved_locale(locale: &str) -> String {
    let base: String = locale
        .split('-')
        .take_while(|part| part.len() != 1)
        .collect::<Vec<_>>()
        .join("-");
    let mut current = base;
    while let Some((parent, _)) = current.rsplit_once('-') {
        if !same_rules(&current, parent, false) || !same_rules(&current, parent, true) {
            break;
        }
        current = parent.to_string();
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    // Expected values: Electron 44.5.1 (V8, ICU 78.2, CLDR 48),
    // out/js-semantics-intl-electron-20261028-2 (tools/semantics-libs/repro-intl-locale.js).
    const SAMPLES: &[&str] = &[
        "0", "1", "2", "3", "5", "11", "21", "22", "101", "1.5", "0.1", "1000000", "1", "1234567",
    ];

    fn cardinal(locale: &str) -> Vec<&'static str> {
        SAMPLES
            .iter()
            .map(|digits| select(locale, false, digits, 0).unwrap())
            .collect()
    }

    #[test]
    fn categories_match_v8() {
        let expected: &[(&str, &[&str], &[&str])] = &[
            ("en", &["one", "other"], &["one", "two", "few", "other"]),
            ("de", &["one", "other"], &["other"]),
            ("fr", &["one", "many", "other"], &["one", "other"]),
            ("ru", &["one", "few", "many", "other"], &["other"]),
            (
                "ar",
                &["zero", "one", "two", "few", "many", "other"],
                &["other"],
            ),
            ("it", &["one", "many", "other"], &["many", "other"]),
            ("uk", &["one", "few", "many", "other"], &["few", "other"]),
            ("he", &["one", "two", "other"], &["other"]),
            ("ja", &["other"], &["other"]),
            (
                "cy",
                &["zero", "one", "two", "few", "many", "other"],
                &["zero", "one", "two", "few", "many", "other"],
            ),
        ];
        for (locale, cardinal, ordinal) in expected {
            assert_eq!(
                categories(locale, false).unwrap(),
                *cardinal,
                "{locale} cardinal"
            );
            assert_eq!(
                categories(locale, true).unwrap(),
                *ordinal,
                "{locale} ordinal"
            );
        }
    }

    #[test]
    fn cardinal_selection_matches_v8() {
        // plural.select.<locale>: [0,1,2,3,5,11,21,22,101,1.5,0.1,1e6,-1,1234567]
        // (-1 selects on its absolute value).
        let expected: &[(&str, &[&str])] = &[
            (
                "en",
                &[
                    "other", "one", "other", "other", "other", "other", "other", "other", "other",
                    "other", "other", "other", "one", "other",
                ],
            ),
            (
                "fr",
                &[
                    "one", "one", "other", "other", "other", "other", "other", "other", "other",
                    "one", "one", "many", "one", "other",
                ],
            ),
            (
                "ru",
                &[
                    "many", "one", "few", "few", "many", "many", "one", "few", "one", "other",
                    "other", "many", "one", "many",
                ],
            ),
            (
                "pl",
                &[
                    "many", "one", "few", "few", "many", "many", "many", "few", "many", "other",
                    "other", "many", "one", "many",
                ],
            ),
            (
                "ar",
                &[
                    "zero", "one", "two", "few", "few", "many", "many", "many", "other", "other",
                    "other", "other", "one", "many",
                ],
            ),
            (
                "cs",
                &[
                    "other", "one", "few", "few", "other", "other", "other", "other", "other",
                    "many", "many", "other", "one", "other",
                ],
            ),
            (
                "es",
                &[
                    "other", "one", "other", "other", "other", "other", "other", "other", "other",
                    "other", "other", "many", "one", "other",
                ],
            ),
            (
                "he",
                &[
                    "other", "one", "two", "other", "other", "other", "other", "other", "other",
                    "other", "one", "other", "one", "other",
                ],
            ),
            (
                "cy",
                &[
                    "zero", "one", "two", "few", "other", "other", "other", "other", "other",
                    "other", "other", "other", "one", "other",
                ],
            ),
        ];
        for (locale, want) in expected {
            assert_eq!(cardinal(locale), *want, "{locale}");
        }
    }

    #[test]
    fn ordinal_ranges_and_digits_match_v8() {
        let ordinal: Vec<_> = [
            "1", "2", "3", "4", "11", "12", "13", "21", "22", "23", "101", "111",
        ]
        .iter()
        .map(|d| select("en", true, d, 0).unwrap())
        .collect();
        assert_eq!(
            ordinal,
            [
                "one", "two", "few", "other", "other", "other", "other", "one", "two", "few",
                "one", "other"
            ]
        );
        assert_eq!(select("it", true, "4", 0), Some("other"));
        assert_eq!(select("it", true, "11", 0), Some("many"));
        assert_eq!(select("uk", true, "3", 0), Some("few"));
        // plural.range.<locale>: [0,1] [1,2] [2,5] [1,1.5] [0.5,1]
        let ranges = |locale: &str| -> Vec<&'static str> {
            [
                ("0", "1"),
                ("1", "2"),
                ("2", "5"),
                ("1", "1.5"),
                ("0.5", "1"),
            ]
            .iter()
            .map(|(s, e)| select_range(locale, false, s, e).unwrap())
            .collect()
        };
        assert_eq!(ranges("de"), ["one", "other", "other", "other", "one"]);
        assert_eq!(ranges("fr"), ["one", "other", "other", "one", "one"]);
        assert_eq!(ranges("ru"), ["one", "few", "many", "other", "one"]);
        assert_eq!(ranges("ar"), ["zero", "other", "few", "other", "other"]);
        assert_eq!(ranges("en"), ["other", "other", "other", "other", "other"]);
        // Formatted digit strings carry v/f: "1.00" is not "one" in English.
        assert_eq!(select("en", false, "1.00", 0), Some("other"));
        assert_eq!(select("fr", false, "1.0", 0), Some("one"));
        assert_eq!(select("ru", false, "2.0", 0), Some("other"));
        // Compact exponent: French/Spanish 1 M (c=6) is "many", 1 k (c=3) "other".
        assert_eq!(select("fr", false, "1", 6), Some("many"));
        assert_eq!(select("fr", false, "1.5", 6), Some("many"));
        assert_eq!(select("fr", false, "1", 3), Some("other"));
        assert_eq!(select("es", false, "2", 6), Some("many"));
        assert_eq!(select("en", false, "1", 6), Some("other"));
    }

    #[test]
    fn resolved_locale_matches_v8() {
        let got: Vec<String> = [
            "en-DE",
            "de-AT",
            "fr-CA",
            "ja-JP",
            "pt-BR",
            "en-US-u-nu-arab",
        ]
        .iter()
        .map(|l| resolved_locale(l))
        .collect();
        assert_eq!(got, ["en", "de", "fr", "ja", "pt", "en"]);
        assert_eq!(resolved_locale("pt-PT"), "pt-PT");
    }
}
