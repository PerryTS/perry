//! CLDR currency display names, symbols and currency patterns from ICU4X
//! `icu_experimental` compiled data (`intl-display-names`), and with
//! `intl-full-data` plural names, fraction digits and the generated CLDR
//! table's symbols.

use icu_experimental::dimension::currency::CurrencyType;
use icu_experimental::dimension::provider::currency::displayname::CurrencyDisplaynameV1;
#[cfg(feature = "intl-full-data")]
use icu_experimental::dimension::provider::currency::extended::CurrencyExtendedDataV1;
#[cfg(feature = "intl-full-data")]
use icu_experimental::dimension::provider::currency::fractions::CurrencyFractionsV1;
use icu_experimental::dimension::provider::currency::{
    essentials::CurrencyEssentialsV1, symbols::CurrencySymbolsV1,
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

/// The plural long name (`US dollars`) for the formatted `digits`. XXX
/// ("unknown currency") has none, so `currencyDisplay: "name"` renders the ISO
/// code, as V8 does.
#[cfg(feature = "intl-full-data")]
pub(crate) fn plural_name(locale: &str, code: &str, digits: &str, exponent: u8) -> Option<String> {
    if code == "XXX" {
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
    let currency = CurrencyType::try_from_str(&code.to_ascii_lowercase()).ok()?;
    Some(response.payload.get().resolve(currency).digits as u32)
}

/// The `(group, decimal)` pair a currency amount takes where CLDR's
/// `currencyGroup`/`currencyDecimal` or a per-currency override differ from the
/// locale's decimal separators; ICU4X's decimal data carries neither, so this
/// mirrors ICU 78 as V8 renders it (`de-AT` `€ 1.234,50`, `en-DE` `€1,234.50`).
pub(crate) fn monetary_separators(locale: &str, code: &str) -> Option<(char, char)> {
    let locale: icu_locale_core::Locale = locale.parse().ok()?;
    let id = &locale.id;
    let region = id.region.as_ref().map(|r| r.as_str()).unwrap_or("");
    match (id.language.as_str(), region) {
        ("de", "AT") => Some(('.', ',')),
        ("fr", "CH") => Some(('\'', '.')),
        (
            "en",
            "BE" | "DE" | "EE" | "ES" | "FI" | "FR" | "IT" | "LT" | "LV" | "NL" | "PT" | "SI"
            | "SK",
        ) => Some((',', '.')),
        ("en", "CH" | "CZ" | "DK" | "HU" | "NO" | "PL" | "RO" | "SE" | "UA") if code == "EUR" => {
            Some((',', '.'))
        }
        _ => None,
    }
}

/// Where the number stands in the texts of a [`CurrencyPattern`].
const NUMBER: char = '\u{e000}';
/// Where its symbol stands.
const CURRENCY: char = '\u{e001}';

/// How a locale writes amounts of one currency.
#[derive(Clone)]
pub(crate) struct CurrencyPattern {
    symbol: String,
    /// Around `NaN` and `∞` no space keeps a symbol of letters apart.
    tight: String,
    positive: String,
    /// The explicit pattern of a negative amount, which has a `-` where the
    /// sign goes, or none (`(¤#,##0.00)`).
    negative: Option<String>,
    /// See [`monetary_separators`].
    pub(crate) separators: Option<(char, char)>,
}

/// The locale's CLDR currency pattern, standard or `accounting`, with the
/// symbol of `code`: `display` is `currencyDisplay` (`symbol`, `narrowSymbol`
/// or `code`).
pub(crate) fn currency_pattern(
    locale: &str,
    code: &str,
    display: &str,
    accounting: bool,
) -> Option<CurrencyPattern> {
    let loc = data_locale(locale)?;
    let currency = CurrencyType::try_from_str(&code.to_ascii_lowercase()).ok()?;
    // ICU4X has no symbol where it is the code, and gives a parent's (`de-CH` `EUR`).
    let row = if display == "narrowSymbol" {
        "narrowCodes"
    } else {
        "codes"
    };
    let is_code = super::cldr::PERCENT
        .get(&super::cldr::chain(locale), row)
        .is_some_and(|codes| codes.split(' ').any(|own| own.eq_ignore_ascii_case(code)));
    let mut buffer = tinystr::TinyAsciiStr::EMPTY;
    let mut load_symbol = |width| {
        let attributes = CurrencySymbolsV1::make_attributes(currency, width, &mut buffer);
        DataProvider::<CurrencySymbolsV1>::load(&Baked, request(attributes, &loc))
            .ok()
            .map(|response| {
                let symbol = response.payload.get();
                (
                    symbol.as_str().to_string(),
                    symbol.starts_with_letter(),
                    symbol.ends_with_letter(),
                )
            })
    };
    let (symbol, starts_alpha, ends_alpha) = match display {
        "code" => None,
        _ if is_code => None,
        "narrowSymbol" => {
            load_symbol(CurrencySymbolsV1::NARROW).or_else(|| load_symbol(CurrencySymbolsV1::SHORT))
        }
        _ => load_symbol(CurrencySymbolsV1::SHORT),
    }
    .unwrap_or_else(|| (code.to_ascii_uppercase(), true, true));
    // Where English money keeps `,`/`.` in a region that does not, ICU also
    // keeps the `en` standard pattern, for accounting too (`en-DE` `-€1,234.50`).
    let separators = monetary_separators(locale, code);
    let (pattern_loc, accounting) = match separators {
        Some((',', '.')) => (data_locale("en")?, false),
        _ => (loc, accounting),
    };
    let essentials = DataProvider::<CurrencyEssentialsV1>::load(
        &Baked,
        request(DataMarkerAttributes::empty(), &pattern_loc),
    )
    .ok()?;
    let essentials = essentials.payload.get();
    let tight = if accounting {
        essentials.get_positive_accounting(false, false)
    } else {
        essentials.get_positive(false, false)
    };
    let (positive, negative) = if accounting {
        (
            essentials.get_positive_accounting(starts_alpha, ends_alpha),
            essentials.get_negative_accounting(starts_alpha, ends_alpha),
        )
    } else {
        (
            essentials.get_positive(starts_alpha, ends_alpha),
            essentials.get_negative(starts_alpha, ends_alpha),
        )
    };
    let places = (NUMBER.to_string(), CURRENCY.to_string());
    Some(CurrencyPattern {
        symbol,
        tight: tight.interpolate_to_string(&places),
        positive: positive.interpolate_to_string(&places),
        negative: negative.map(|pattern| pattern.interpolate_to_string(&places)),
        separators,
    })
}

impl CurrencyPattern {
    /// `number` (the formatted magnitude, without its sign) placed with the
    /// symbol. A negative pattern takes `sign` at its `-`; otherwise `sign`
    /// precedes the positive pattern, as UTS #35 forms the implicit negative.
    pub(crate) fn parts(
        &self,
        sign: Vec<(&'static str, String)>,
        number: Vec<(&'static str, String)>,
    ) -> Option<Vec<(&'static str, String)>> {
        let negative = sign.iter().any(|(kind, _)| *kind == "minusSign");
        let explicit = self.negative.as_deref().filter(|_| negative);
        let digits = number.iter().any(|(kind, _)| *kind == "integer");
        let positive = if digits { &self.positive } else { &self.tight };
        let text = explicit.unwrap_or(positive);
        let (mut number, mut symbol) = (Some(number), Some(self.symbol.clone()));
        let mut parts = Vec::new();
        let mut sign = Some(sign);
        if explicit.is_none() {
            parts.extend(sign.take()?);
        }
        let mut literal = String::new();
        for ch in text.chars() {
            let placeholder = ch == NUMBER || ch == CURRENCY || (ch == '-' && sign.is_some());
            if !placeholder {
                literal.push(ch);
                continue;
            }
            if !literal.is_empty() {
                parts.push(("literal", std::mem::take(&mut literal)));
            }
            match ch {
                NUMBER => parts.extend(number.take()?),
                CURRENCY => parts.push(("currency", symbol.take()?)),
                _ => parts.extend(sign.take()?),
            }
        }
        if !literal.is_empty() {
            parts.push(("literal", literal));
        }
        (number.is_none() && symbol.is_none()).then_some(parts)
    }
}
