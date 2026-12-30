//! The two localeCompare ABI calls pass one i32, and a Collator keeps it in a
//! slot: the resolved ICU locale and options, packed. 0 is the default collator.
use super::CollatorCompareOptions;
use crate::intl::resolve_locale::{DEFAULT_LOCALE, RECORDS, record_index, record_tag};

const COLLATIONS: &[&str] = &[
    "default", "emoji", "eor", "compat", "trad", "phonebk", "unihan", "searchjl", "pinyin",
    "stroke", "zhuyin",
];
const SENSITIVITIES: &[&str] = &["variant", "base", "accent", "case"];
const CASE_FIRST: &[&str] = &["false", "upper", "lower"];
/// The locale's bits: its record in the table of available locales, counted
/// from the default locale's.
const LOCALE_SHIFT: u32 = 10;
const LOCALE_MASK: u32 = 0xFFFF;
const SEARCH: u32 = 1 << 26;
const _: () = assert!(RECORDS <= LOCALE_MASK as usize + 1);

fn default_index() -> usize {
    record_index(DEFAULT_LOCALE).expect("the default locale is available")
}

pub(crate) fn pack(o: &CollatorCompareOptions) -> i32 {
    let index = |options: &[&str], value: &str| {
        options
            .iter()
            .position(|&v| v == value)
            .expect("resolved Intl option") as u32
    };
    let base = o.locale.split("-u-").next().unwrap_or(DEFAULT_LOCALE);
    let locale = record_index(base).map_or(0, |i| (i + RECORDS - default_index()) % RECORDS);
    ((locale as u32) << LOCALE_SHIFT
        | index(COLLATIONS, &o.collation) << 6
        | index(SENSITIVITIES, &o.sensitivity) << 4
        | index(CASE_FIRST, &o.case_first) << 2
        | u32::from(o.ignore_punctuation) << 1
        | u32::from(o.numeric)
        | if o.usage == "search" { SEARCH } else { 0 }) as i32
}

/// The options behind `id`; `locale` is the base name alone.
pub(crate) fn unpack(id: i32) -> CollatorCompareOptions {
    let bits = id as u32;
    let locale = (bits >> LOCALE_SHIFT & LOCALE_MASK) as usize;
    CollatorCompareOptions {
        locale: record_tag((locale + default_index()) % RECORDS).into(),
        numeric: bits & 1 != 0,
        ignore_punctuation: bits & 2 != 0,
        case_first: CASE_FIRST[(bits >> 2 & 3) as usize].into(),
        sensitivity: SENSITIVITIES[(bits >> 4 & 3) as usize].into(),
        collation: COLLATIONS[(bits >> 6 & 15) as usize].into(),
        usage: if bits & SEARCH == 0 { "sort" } else { "search" }.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_configuration_survives_the_packing() {
        for locale in ["en-US", "af", "zu", "sr-Latn", "zh-Hant-TW"] {
            for (collation, sensitivity, case_first, usage) in [
                ("default", "variant", "false", "sort"),
                ("zhuyin", "case", "lower", "search"),
            ] {
                for flag in [false, true] {
                    let made = CollatorCompareOptions {
                        locale: locale.into(),
                        usage: usage.into(),
                        collation: collation.into(),
                        sensitivity: sensitivity.into(),
                        numeric: flag,
                        case_first: case_first.into(),
                        ignore_punctuation: !flag,
                    };
                    let id = pack(&made);
                    let back = unpack(id);
                    assert_eq!(pack(&back), id);
                    assert_eq!(
                        (back.locale, back.usage, back.collation, back.sensitivity),
                        (made.locale, made.usage, made.collation, made.sensitivity)
                    );
                    assert_eq!(
                        (back.numeric, back.case_first, back.ignore_punctuation),
                        (made.numeric, made.case_first, made.ignore_punctuation)
                    );
                }
            }
        }
        let mut default = unpack(0);
        assert_eq!(default.locale, DEFAULT_LOCALE);
        default.locale.push_str("-u-kn-false");
        assert_eq!(pack(&default), 0);
    }
}
