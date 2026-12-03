//! CLDR decimal symbols (ICU4X `icu_decimal` compiled data): the grouping and
//! decimal separators and the minus/plus sign glyphs of a locale in a
//! numbering system, as `Intl.NumberFormat` renders them.

use icu_decimal::provider::{Baked, DecimalSymbolsV1};
use icu_locale_core::Locale;
use icu_provider::{
    DataIdentifierBorrowed, DataLocale, DataMarkerAttributes, DataProvider, DataRequest,
    DataRequestMetadata,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NumberSymbols {
    pub(crate) group: String,
    pub(crate) decimal: String,
    pub(crate) minus: String,
    pub(crate) plus: String,
}

/// Symbols for `locale` in `numbering_system` (the resolved `nu`, e.g. `latn`).
/// Loads the numbering-system-specific record first (`ar-EG` in `latn` uses
/// `,` `.` and U+200E-prefixed minus, not the Arabic-script defaults) and falls
/// back to the locale's default record, as ICU's DecimalFormatter does (a
/// locale whose default system is `latn` has no separate `latn` record).
pub(crate) fn symbols(locale: &str, numbering_system: &str) -> Option<NumberSymbols> {
    let locale: Locale = locale.parse().ok()?;
    let data_locale = DataLocale::from(&locale);
    let attributes = DataMarkerAttributes::try_from_str(numbering_system).ok();
    let silent = {
        let mut metadata = DataRequestMetadata::default();
        metadata.silent = true;
        metadata
    };
    let with_nu = attributes.and_then(|attributes| {
        DataProvider::<DecimalSymbolsV1>::load(
            &Baked,
            DataRequest {
                id: DataIdentifierBorrowed::for_marker_attributes_and_locale(
                    attributes,
                    &data_locale,
                ),
                metadata: silent,
            },
        )
        .ok()
    });
    let response = match with_nu {
        Some(response) => response,
        None => DataProvider::<DecimalSymbolsV1>::load(
            &Baked,
            DataRequest {
                id: DataIdentifierBorrowed::for_locale(&data_locale),
                ..Default::default()
            },
        )
        .ok()?,
    };
    let data = response.payload.get();
    Some(NumberSymbols {
        group: data.grouping_separator().to_string(),
        decimal: data.decimal_separator().to_string(),
        minus: format!("{}{}", data.minus_sign_prefix(), data.minus_sign_suffix()),
        plus: format!("{}{}", data.plus_sign_prefix(), data.plus_sign_suffix()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gd(locale: &str) -> (String, String, String) {
        let s = symbols(locale, "latn").unwrap();
        (s.group, s.decimal, s.minus)
    }

    #[test]
    fn separators_match_v8() {
        // Expected: Electron 44.5.1 (ICU 78.2 / CLDR 48), repro-intl-locale.js num.fmt.*.
        let cases: &[(&str, &str, &str, &str)] = &[
            ("en-US", ",", ".", "-"),
            ("en-DE", ".", ",", "-"),
            ("en-GB", ",", ".", "-"),
            ("de-DE", ".", ",", "-"),
            ("de-CH", "'", ".", "-"),
            ("de-AT", "\u{a0}", ",", "-"),
            ("fr-FR", "\u{202f}", ",", "-"),
            ("sv-SE", "\u{a0}", ",", "\u{2212}"),
            ("nb-NO", "\u{a0}", ",", "\u{2212}"),
            ("pt-PT", "\u{a0}", ",", "-"),
            ("en-ZA", "\u{a0}", ",", "-"),
            ("ru-RU", "\u{a0}", ",", "-"),
            ("ja-JP", ",", ".", "-"),
            ("en-IN", ",", ".", "-"),
        ];
        for (locale, group, decimal, minus) in cases {
            assert_eq!(
                gd(locale),
                (group.to_string(), decimal.to_string(), minus.to_string()),
                "{locale}"
            );
        }
        // ar-EG's default system is `arab`; Perry resolves `latn` for it.
        assert_eq!(gd("ar-EG"), (",".into(), ".".into(), "\u{200e}-".into()));
        let arab = symbols("ar-EG", "arab").unwrap();
        assert_eq!(
            (arab.group.as_str(), arab.decimal.as_str()),
            ("\u{66c}", "\u{66b}")
        );
    }
}
