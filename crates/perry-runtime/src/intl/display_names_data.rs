//! `Intl.DisplayNames` names (`intl-display-names`): language, region, script and
//! variant names from ICU4X `icu_experimental` compiled data, composed like ICU4C's
//! LocaleDisplayNamesImpl (dialect names, `{0} ({1})` qualifiers with the
//! locale's separator); currency names from the currency data; calendar and
//! date-field names from the generated CLDR tables.

use super::cldr::{self, DATE_FIELDS, DISPLAY_NAMES};
use icu_experimental::displaynames::provider::{
    LanguageDisplayNamesV1, LocaleDisplayNamesV1, ScriptDisplayNamesV1, VariantDisplayNamesV1,
};
use icu_experimental::provider::Baked;
use icu_provider::{DataIdentifierBorrowed, DataLocale, DataPayload, DataProvider, DataRequest};
use potential_utf::PotentialUtf8;
use tinystr::TinyAsciiStr;

fn load<M>(locale: &str) -> Option<DataPayload<M>>
where
    M: icu_provider::DataMarker,
    Baked: DataProvider<M>,
{
    let locale: icu_locale_core::Locale = locale.parse().ok()?;
    let data_locale = DataLocale::from(&locale);
    Baked
        .load(DataRequest {
            id: DataIdentifierBorrowed::for_locale(&data_locale),
            ..Default::default()
        })
        .ok()
        .map(|r| r.payload)
}

fn short(style: &str) -> bool {
    style != "long"
}

/// Region name; the code must already be in canonical case (ICU lookups are
/// case-sensitive: `"us"` has no name).
pub(crate) fn region(locale: &str, code: &str, style: &str) -> Option<String> {
    let chain = cldr::chain(locale);
    let short_name = if short(style) {
        DISPLAY_NAMES.get(&chain, &format!("region/short/{code}"))
    } else {
        None
    };
    short_name
        .or_else(|| DISPLAY_NAMES.get(&chain, &format!("region/long/{code}")))
        .map(str::to_string)
}

pub(crate) fn script(locale: &str, code: &str, style: &str) -> Option<String> {
    let key = TinyAsciiStr::<4>::try_from_str(code).ok()?.to_unvalidated();
    let payload = load::<ScriptDisplayNamesV1>(locale)?;
    let data = payload.get();
    let found = if short(style) {
        data.short_names.get(&key).or_else(|| data.names.get(&key))
    } else {
        data.names.get(&key)
    };
    found.map(str::to_string)
}

fn language_only(locale: &str, code: &str, style: &str) -> Option<String> {
    let key = TinyAsciiStr::<3>::try_from_str(code).ok()?.to_unvalidated();
    let payload = load::<LanguageDisplayNamesV1>(locale)?;
    let data = payload.get();
    let found = if short(style) {
        data.short_names.get(&key).or_else(|| data.names.get(&key))
    } else {
        data.names.get(&key)
    };
    found.map(str::to_string)
}

/// A variant's name (`oxendict`: "Oxford English Dictionary spelling").
fn variant(locale: &str, code: &str) -> Option<String> {
    let key = TinyAsciiStr::<8>::try_from_str(&code.to_ascii_lowercase())
        .ok()?
        .to_unvalidated();
    let payload = load::<VariantDisplayNamesV1>(locale)?;
    payload.get().names.get(&key).map(str::to_string)
}

fn dialect(locale: &str, tag: &str, style: &str) -> Option<String> {
    let payload = load::<LocaleDisplayNamesV1>(locale)?;
    let data = payload.get();
    let key = PotentialUtf8::from_str(tag);
    let found = if short(style) {
        data.short_names.get(key).or_else(|| data.names.get(key))
    } else {
        data.names.get(key)
    };
    found.map(str::to_string)
}

fn pattern(chain: &[String], name: &str, default: &'static str) -> &'static str {
    DISPLAY_NAMES
        .get(chain, &format!("pattern/{name}"))
        .unwrap_or(default)
}

/// ICU wraps a qualifier's own parentheses in brackets (`Myanmar [Burma]`).
fn bracket(s: &str) -> String {
    s.replace('(', "[")
        .replace(')', "]")
        .replace('（', "［")
        .replace('）', "］")
}

/// ICU LocaleDisplayNames::localeDisplayName for a canonical
/// unicode_language_id. `substitute` (fallback "code") uses codes for missing
/// names; otherwise any missing name makes the whole result `None`.
pub(crate) fn language(
    locale: &str,
    code: &str,
    style: &str,
    dialect_names: bool,
    substitute: bool,
) -> Option<String> {
    let mut subtags = code.split('-');
    let lang = subtags.next().unwrap_or("");
    let mut script_tag: Option<&str> = None;
    let mut region_tag: Option<&str> = None;
    let mut variants: Vec<&str> = Vec::new();
    for s in subtags {
        if script_tag.is_none()
            && region_tag.is_none()
            && variants.is_empty()
            && s.len() == 4
            && s.chars().all(|c| c.is_ascii_alphabetic())
        {
            script_tag = Some(s);
        } else if region_tag.is_none()
            && variants.is_empty()
            && (s.len() == 2 || (s.len() == 3 && s.chars().all(|c| c.is_ascii_digit())))
        {
            region_tag = Some(s);
        } else {
            variants.push(s);
        }
    }
    // ICU names no `und`: it substitutes the root locale's id,
    // `root (United States)`.
    let root = lang == "und";
    let mut name: Option<String> = None;
    if dialect_names && !root {
        // ICU (as V8 shows it): with both a script and a region only the full
        // `lang-Script-REGION` dialect name counts (`zh-Hant-TW` is
        // "Chinese (Traditional, Taiwan)", not "Traditional Chinese (Taiwan)").
        match (script_tag, region_tag) {
            (Some(s), Some(r)) => {
                if let Some(n) = dialect(locale, &format!("{lang}-{s}-{r}"), style) {
                    name = Some(n);
                    script_tag = None;
                    region_tag = None;
                }
            }
            (Some(s), None) => {
                if let Some(n) = dialect(locale, &format!("{lang}-{s}"), style) {
                    name = Some(n);
                    script_tag = None;
                }
            }
            (None, Some(r)) => {
                if let Some(n) = dialect(locale, &format!("{lang}-{r}"), style) {
                    name = Some(n);
                    region_tag = None;
                }
            }
            (None, None) => {}
        }
    }
    let name = match name.or_else(|| {
        (!root)
            .then(|| language_only(locale, lang, style))
            .flatten()
    }) {
        Some(n) => n,
        None if substitute => if root { "root" } else { lang }.to_string(),
        None => return None,
    };
    let mut qualifiers: Vec<String> = Vec::new();
    if let Some(s) = script_tag {
        match script(locale, s, style) {
            Some(n) => qualifiers.push(bracket(&n)),
            None if substitute => qualifiers.push(s.to_string()),
            None => return None,
        }
    }
    if let Some(r) = region_tag {
        match region(locale, r, style) {
            Some(n) => qualifiers.push(bracket(&n)),
            None if substitute => qualifiers.push(r.to_string()),
            None => return None,
        }
    }
    // ICU names the locale's whole variant field: one variant has a name;
    // several are sorted and joined (`BISKE_ROZAJ`), which no name matches.
    if !variants.is_empty() {
        let name = match variants.as_slice() {
            [only] => variant(locale, only),
            _ => None,
        };
        match name {
            Some(n) => qualifiers.push(bracket(&n)),
            None if substitute => {
                let mut codes: Vec<String> =
                    variants.iter().map(|v| v.to_ascii_uppercase()).collect();
                codes.sort();
                qualifiers.push(codes.join("_"));
            }
            None => return None,
        }
    }
    if qualifiers.is_empty() {
        return Some(name);
    }
    let chain = cldr::chain(locale);
    let separator = pattern(&chain, "localeSeparator", "{0}, {1}");
    let mut joined = qualifiers[0].clone();
    for q in &qualifiers[1..] {
        joined = separator.replace("{0}", &joined).replace("{1}", q);
    }
    Some(
        pattern(&chain, "localePattern", "{0} ({1})")
            .replace("{0}", &name)
            .replace("{1}", &joined),
    )
}

/// Calendar name for an ECMA-402 calendar id (`gregory` → CLDR `gregorian`).
pub(crate) fn calendar(locale: &str, code: &str) -> Option<String> {
    let key = match code {
        "gregory" => "gregorian",
        "ethioaa" => "ethiopic-amete-alem",
        other => other,
    };
    DISPLAY_NAMES
        .get(&cldr::chain(locale), &format!("calendar/{key}"))
        .map(str::to_string)
}

/// Date-field name (`weekOfYear` → CLDR `week`, `dayPeriod` → `dayperiod`).
pub(crate) fn date_time_field(locale: &str, code: &str, style: &str) -> Option<String> {
    let key = match code {
        "weekOfYear" => "week",
        "dayPeriod" => "dayperiod",
        "timeZoneName" => "zone",
        other => other,
    };
    let style = match style {
        "short" | "narrow" => style,
        _ => "long",
    };
    DATE_FIELDS
        .get(&cldr::chain(locale), &format!("name/{style}/{key}"))
        .map(str::to_string)
}
