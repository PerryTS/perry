//! `Intl.RelativeTimeFormat` on CLDR 48 dateFields (`intl-full-data`), as
//! ICU's RelativeDateTimeFormatter renders it for V8: `numeric: "auto"` picks
//! the locale's word for offsets -2..2 (`gestern`, `vorgestern`), otherwise the
//! future/past pattern for the plural form of the formatted |value|.

use super::cldr::{self, DATE_FIELDS};
use super::number_format::nf_resolved_default;

fn field(chain: &[String], kind: &str, style: &str, unit: &str) -> Option<&'static str> {
    // CLDR width fallback: narrow → short → long.
    let styles: &[&str] = match style {
        "narrow" => &["narrow", "short", "long"],
        "short" => &["short", "long"],
        _ => &["long"],
    };
    styles
        .iter()
        .find_map(|s| DATE_FIELDS.get(chain, &format!("{kind}/{s}/{unit}")))
}

/// The parts of `value unit` in `locale`, or `None` without data.
pub(crate) fn relative_parts(
    value: f64,
    unit: &str,
    numeric: &str,
    style: &str,
    locale: &str,
    numbering_system: &str,
) -> Option<Vec<(&'static str, String)>> {
    let chain = cldr::chain(locale);
    if numeric == "auto" {
        // ICU: offsets within ±2.1 that round (×100) to an integer -2..2.
        if value > -2.1 && value < 2.1 {
            let x100 = value * 100.0;
            let int = if x100 < 0.0 {
                (x100 - 0.5) as i32
            } else {
                (x100 + 0.5) as i32
            };
            if int % 100 == 0 {
                let key = (int / 100).to_string();
                if let Some(word) =
                    field(&chain, "rel", style, unit).and_then(|v| cldr::pair(v, &key))
                {
                    return Some(vec![("literal", word.to_string())]);
                }
            }
        }
    }
    let past = value < 0.0 || (value == 0.0 && value.is_sign_negative());
    let mut resolved = nf_resolved_default(locale);
    resolved.numbering_system = numbering_system.to_string();
    let layers = super::number_pattern::layers(&resolved, &value.abs().into(), false);
    let plural = super::plural_data::select(locale, false, &layers.digits, 0).unwrap_or("other");
    let number = layers.parts();
    let patterns = field(&chain, if past { "past" } else { "future" }, style, unit)?;
    let pattern = cldr::pair(patterns, plural).or_else(|| cldr::pair(patterns, "other"))?;
    let Some((before, after)) = pattern.split_once("{0}") else {
        // A count-specific phrase without the number (ar `قبل سنتين`).
        return Some(vec![("literal", pattern.to_string())]);
    };
    let mut parts = Vec::new();
    if !before.is_empty() {
        parts.push(("literal", before.to_string()));
    }
    parts.extend(number);
    if !after.is_empty() {
        parts.push(("literal", after.to_string()));
    }
    Some(parts)
}
