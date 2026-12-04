//! CLDR decimal symbols (ICU4X `icu_decimal` compiled data): the grouping and
//! decimal separators and the minus/plus sign glyphs of a locale in a
//! numbering system, as `Intl.NumberFormat` renders them.

use icu_decimal::provider::{Baked, DecimalSymbolsV1};
use icu_locale_core::Locale;
use icu_provider::{
    DataIdentifierBorrowed, DataLocale, DataMarkerAttributes, DataProvider, DataRequest,
    DataRequestMetadata, DataResponse,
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
    let response = DataMarkerAttributes::try_from_str(numbering_system)
        .ok()
        .and_then(|attributes| load(&data_locale, Some(attributes)))
        .or_else(|| load(&data_locale, None))?;
    let data = &response.payload.get().strings;
    Some(NumberSymbols {
        group: data.grouping_separator().to_string(),
        decimal: data.decimal_separator().to_string(),
        minus: format!("{}{}", data.minus_sign_prefix(), data.minus_sign_suffix()),
        plus: format!("{}{}", data.plus_sign_prefix(), data.plus_sign_suffix()),
    })
}

/// The locale's default numbering system (`ar-EG` → `arab`, `bn` → `beng`).
pub(crate) fn default_numbering_system(locale: &str) -> Option<String> {
    let locale: Locale = locale.parse().ok()?;
    let response = load(&DataLocale::from(&locale), None)?;
    Some(response.payload.get().strings.numsys().to_string())
}

/// The record without `attributes` is the locale's default numbering system;
/// a missing attributed record is expected, so that request stays silent.
fn load(
    locale: &DataLocale,
    attributes: Option<&DataMarkerAttributes>,
) -> Option<DataResponse<DecimalSymbolsV1>> {
    let request = match attributes {
        Some(attributes) => DataRequest {
            id: DataIdentifierBorrowed::for_marker_attributes_and_locale(attributes, locale),
            metadata: {
                let mut metadata = DataRequestMetadata::default();
                metadata.silent = true;
                metadata
            },
        },
        None => DataRequest {
            id: DataIdentifierBorrowed::for_locale(locale),
            ..Default::default()
        },
    };
    DataProvider::<DecimalSymbolsV1>::load(&Baked, request).ok()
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
        // ar-EG has a `latn` record besides its default `arab` one.
        assert_eq!(gd("ar-EG"), (",".into(), ".".into(), "\u{200e}-".into()));
        assert_eq!(default_numbering_system("ar-EG").as_deref(), Some("arab"));
        assert_eq!(default_numbering_system("bn-BD").as_deref(), Some("beng"));
        assert_eq!(default_numbering_system("de-CH").as_deref(), Some("latn"));
        let arab = symbols("ar-EG", "arab").unwrap();
        assert_eq!(
            (arab.group.as_str(), arab.decimal.as_str()),
            ("\u{66c}", "\u{66b}")
        );
    }
}
