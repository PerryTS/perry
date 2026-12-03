//! CLDR currency plural names, display names and fraction digits from ICU4X
//! `icu_experimental` compiled data, symbols from the generated CLDR table
//! (`intl-display-names`; symbols, plural names and digits with `intl-full-data`).

use icu_experimental::dimension::provider::currency::displayname::CurrencyDisplaynameV1;
#[cfg(feature = "intl-full-data")]
use icu_experimental::dimension::provider::currency::{
    extended::CurrencyExtendedDataV1, fractions::CurrencyFractionsV1,
};
use icu_experimental::provider::Baked;
use icu_provider::{
    DataIdentifierBorrowed, DataLocale, DataMarkerAttributes, DataProvider, DataRequest,
    DataRequestMetadata,
};

fn data_locale(locale: &str) -> Option<DataLocale> {
    let locale: icu_locale_core::Locale = locale.parse().ok()?;
    Some(DataLocale::from(&locale))
}

fn request<'a>(attributes: &'a DataMarkerAttributes, locale: &'a DataLocale) -> DataRequest<'a> {
    let mut metadata = DataRequestMetadata::default();
    metadata.silent = true;
    DataRequest {
        id: DataIdentifierBorrowed::for_marker_attributes_and_locale(attributes, locale),
        metadata,
    }
}

/// The currency symbol (`narrow`: the narrow symbol, else the symbol) from the
/// generated CLDR table, or, without data, the ISO code.
#[cfg(feature = "intl-full-data")]
pub(crate) fn symbol(locale: &str, code: &str, narrow: bool) -> String {
    let chain = super::cldr::chain(locale);
    let table = &super::cldr::NUMBERS;
    let found = if narrow {
        table.get(&chain, &format!("cur/n/{code}"))
    } else {
        None
    }
    .or_else(|| table.get(&chain, &format!("cur/s/{code}")));
    found.unwrap_or(code).to_string()
}

/// Chromium's ICU data carries no names for XXX ("unknown currency"); V8
/// renders the ISO code (Electron 44).
fn has_names(code: &str) -> bool {
    code != "XXX"
}

/// The plural long name (`US dollars`) for the formatted `digits`.
#[cfg(feature = "intl-full-data")]
pub(crate) fn plural_name(locale: &str, code: &str, digits: &str, exponent: u8) -> Option<String> {
    if !has_names(code) {
        return None;
    }
    let loc = data_locale(locale)?;
    let attributes = DataMarkerAttributes::try_from_str(code).ok()?;
    let response =
        DataProvider::<CurrencyExtendedDataV1>::load(&Baked, request(attributes, &loc)).ok()?;
    let (rules, operands) = super::plural_data::rules_and_operands(locale, digits, exponent)?;
    Some(response.payload.get().get(operands, &rules).to_string())
}

/// `Intl.DisplayNames` type "currency": the display name (`US Dollar`).
pub(crate) fn display_name(locale: &str, code: &str) -> Option<String> {
    if !has_names(code) {
        return None;
    }
    let loc = data_locale(locale)?;
    let attributes = DataMarkerAttributes::try_from_str(code).ok()?;
    let response =
        DataProvider::<CurrencyDisplaynameV1>::load(&Baked, request(attributes, &loc)).ok()?;
    Some(response.payload.get().to_string())
}

/// ISO 4217 minor-unit digits from CLDR currencyData (`JPY` 0, `BHD` 3, else 2).
#[cfg(feature = "intl-full-data")]
pub(crate) fn fraction_digits(code: &str) -> Option<u32> {
    let response = DataProvider::<CurrencyFractionsV1>::load(&Baked, Default::default()).ok()?;
    let lower = code.to_ascii_lowercase();
    let currency =
        icu_experimental::dimension::currency::CurrencyType::try_from_str(&lower).ok()?;
    Some(response.payload.get().resolve(currency).digits as u32)
}
