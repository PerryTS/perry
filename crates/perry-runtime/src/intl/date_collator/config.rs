//! The two localeCompare ABI calls pass one i32. Encode the resolved ICU
//! language/tailoring and options directly so nested calls need no shared state.
use super::{compare, CollatorCompareOptions};
use crate::intl::collator_locale::REGIONAL;

const COLLATIONS: &[&str] = &[
    "default", "emoji", "eor", "compat", "trad", "phonebk", "unihan", "searchjl", "pinyin",
    "stroke", "zhuyin",
];
const SENSITIVITIES: &[&str] = &["variant", "base", "accent", "case"];
const CASE_FIRST: &[&str] = &["false", "upper", "lower"];
const REGION_BASE: u32 = 27 * 27 * 27;

fn language_code(base: &str) -> u32 {
    if let Some(i) = REGIONAL.iter().position(|&s| s == base) {
        return REGION_BASE + i as u32;
    }
    // ICU collation data has only two- and three-letter language tailorings.
    if !(2..=3).contains(&base.len()) || !base.bytes().all(|b| b.is_ascii_lowercase()) {
        return 0;
    }
    base.bytes()
        .fold(0, |code, b| code * 27 + u32::from(b - b'a' + 1))
}

fn language(mut code: u32) -> String {
    if code >= REGION_BASE {
        return REGIONAL[(code - REGION_BASE) as usize].to_owned();
    }
    let mut bytes = [0; 3];
    let mut pos = bytes.len();
    while code != 0 {
        pos -= 1;
        bytes[pos] = b'a' + (code % 27) as u8 - 1;
        code /= 27;
    }
    if pos == 3 {
        "und".into()
    } else {
        std::str::from_utf8(&bytes[pos..]).unwrap().into()
    }
}

pub(crate) fn pack_locale_compare_config(o: &CollatorCompareOptions) -> i32 {
    let index = |options: &[&str], value: &str| {
        options
            .iter()
            .position(|&v| v == value)
            .expect("resolved Intl option") as u32
    };
    let base = o.locale.split("-u-").next().unwrap();
    let language = if base == "en-US" {
        0
    } else {
        language_code(base)
    };
    (language << 10
        | index(COLLATIONS, &o.collation) << 6
        | index(SENSITIVITIES, &o.sensitivity) << 4
        | index(CASE_FIRST, &o.case_first) << 2
        | u32::from(o.ignore_punctuation) << 1
        | u32::from(o.numeric)
        | u32::from(o.usage == "search") << 26) as i32
}

pub(crate) fn locale_compare_with_config(id: i32, left: &[u8], right: &[u8]) -> f64 {
    let bits = id as u32;
    let config = CollatorCompareOptions {
        locale: if (bits >> 10) & 0x7fff == 0 {
            "en-US".into()
        } else {
            language((bits >> 10) & 0x7fff)
        },
        numeric: bits & 1 != 0,
        ignore_punctuation: bits & 2 != 0,
        case_first: CASE_FIRST[((bits >> 2) & 3) as usize].into(),
        sensitivity: SENSITIVITIES[((bits >> 4) & 3) as usize].into(),
        collation: COLLATIONS[((bits >> 6) & 15) as usize].into(),
        usage: if bits & (1 << 26) == 0 {
            "sort"
        } else {
            "search"
        }
        .into(),
    };
    match compare::locale_compare_order(&config, left, right) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    }
}
