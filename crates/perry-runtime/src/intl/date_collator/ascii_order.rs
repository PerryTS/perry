//! The root collation order of two ASCII strings without the collation tables,
//! as V8 does it: names and keys are mostly ASCII.
use super::CollatorCompareOptions;
use std::cmp::Ordering;

/// ASCII in the primary order of the root collation, letters in pairs.
const ORDER: &[u8] = b"\t\n\x0b\x0c\r _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789\
aAbBcCdDeEfFgGhHiIjJkKlLmMnNoOpPqQrRsStTuUvVwWxXyYzZ";

/// The primary weight of each byte; 0 needs the tables: the other control
/// characters are ignorable, and beyond ASCII a byte is no character.
static WEIGHTS: [u8; 256] = {
    let mut weights = [0; 256];
    let (mut i, mut weight) = (0, 0);
    while i < ORDER.len() {
        if !ORDER[i].is_ascii_uppercase() {
            weight += 1;
        }
        weights[ORDER[i] as usize] = weight;
        i += 1;
    }
    weights
};

/// Languages whose tailoring leaves ASCII alone. The test compares each with
/// the tables.
const LANGUAGES: &[&str] = &[
    "ca", "de", "en", "es", "fi", "fr", "id", "it", "ms", "nl", "pl", "pt", "ro", "sl", "sv", "sw",
    "vi",
];

pub(super) fn applies(o: &CollatorCompareOptions) -> bool {
    !o.numeric
        && !o.ignore_punctuation
        && o.usage == "sort"
        && o.collation == "default"
        && o.sensitivity == "variant"
        && o.case_first == "false"
        && LANGUAGES.contains(&o.locale.split('-').next().unwrap_or(""))
}

/// `None` when a character that decides needs the tables.
#[inline]
pub(super) fn compare(left: &[u8], right: &[u8]) -> Option<Ordering> {
    let mut case = Ordering::Equal;
    for (i, (&l, &r)) in left.iter().zip(right).enumerate() {
        let (lw, rw) = (WEIGHTS[l as usize], WEIGHTS[r as usize]);
        if lw == 0 || rw == 0 {
            return None;
        }
        if lw != rw {
            // A mark that follows can make another letter of this one.
            let plain = |s: &[u8]| s.get(i + 1).is_none_or(|&b| WEIGHTS[b as usize] != 0);
            return (plain(left) && plain(right)).then(|| lw.cmp(&rw));
        }
        if case == Ordering::Equal {
            // Lower case first, against the order of the bytes.
            case = r.cmp(&l);
        }
    }
    let common = left.len().min(right.len());
    if left[common..]
        .iter()
        .chain(&right[common..])
        .any(|&b| WEIGHTS[b as usize] == 0)
    {
        return None;
    }
    Some(left.len().cmp(&right.len()).then(case))
}

#[cfg(all(test, feature = "intl-collation"))]
mod tests {
    use super::super::{compare as tables, config};
    use super::*;

    /// All pairs follow from the neighbours of a sorted list: both orders are
    /// transitive.
    #[test]
    fn ascii_order_is_the_order_of_the_tables() {
        let mut texts: Vec<Vec<u8>> = vec![vec![]];
        for &a in ORDER {
            texts.push(vec![a]);
            for &b in ORDER {
                texts.push(vec![a, b]);
            }
        }
        texts.sort_by(|a, b| compare(a, b).unwrap());
        for language in LANGUAGES {
            let mut options = config::unpack(0);
            options.locale = language.to_string();
            assert!(applies(&options));
            for pair in texts.windows(2) {
                assert_eq!(
                    tables::with_tables(&options, &pair[0], &pair[1]),
                    Ordering::Less,
                    "{language}: {:?}",
                    pair.iter()
                        .map(|t| String::from_utf8_lossy(t))
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn a_mark_or_an_ignorable_needs_the_tables() {
        for (a, b) in [
            ("a\u{30a}", "b"),
            ("b", "a\u{30a}"),
            ("a\0", "a"),
            ("ab\u{1}", "a"),
            ("é", "f"),
        ] {
            assert_eq!(compare(a.as_bytes(), b.as_bytes()), None, "{a:?} {b:?}");
        }
        assert_eq!(compare(b"ab\0", b"b"), Some(Ordering::Less));
    }
}
