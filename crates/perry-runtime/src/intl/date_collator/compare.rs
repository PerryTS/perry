use super::*;
use crate::feature_hooks::Hook;
use std::cmp::Ordering;

#[derive(Clone)]
pub(crate) struct CollatorCompareOptions {
    pub(crate) locale: String,
    pub(crate) usage: String,
    pub(crate) collation: String,
    pub(crate) sensitivity: String,
    pub(crate) numeric: bool,
    pub(crate) case_first: String,
    pub(crate) ignore_punctuation: bool,
}

fn compare_digit_runs(left: &str, right: &str) -> Ordering {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    let (mut li, mut ri) = (0usize, 0usize);
    while li < left.len() && ri < right.len() {
        if left[li].is_ascii_digit() && right[ri].is_ascii_digit() {
            let left_end = (li..left.len())
                .find(|&i| !left[i].is_ascii_digit())
                .unwrap_or(left.len());
            let right_end = (ri..right.len())
                .find(|&i| !right[i].is_ascii_digit())
                .unwrap_or(right.len());
            let left_significant = (li..left_end)
                .find(|&i| left[i] != b'0')
                .unwrap_or(left_end);
            let right_significant = (ri..right_end)
                .find(|&i| right[i] != b'0')
                .unwrap_or(right_end);
            let length_order = (left_end - left_significant).cmp(&(right_end - right_significant));
            if length_order != Ordering::Equal {
                return length_order;
            }
            let value_order =
                left[left_significant..left_end].cmp(&right[right_significant..right_end]);
            if value_order != Ordering::Equal {
                return value_order;
            }
            li = left_end;
            ri = right_end;
            continue;
        }

        let left_char = std::str::from_utf8(&left[li..])
            .expect("collation key is UTF-8")
            .chars()
            .next()
            .expect("left key is not exhausted");
        let right_char = std::str::from_utf8(&right[ri..])
            .expect("collation key is UTF-8")
            .chars()
            .next()
            .expect("right key is not exhausted");
        let order = left_char.cmp(&right_char);
        if order != Ordering::Equal {
            return order;
        }
        li += left_char.len_utf8();
        ri += right_char.len_utf8();
    }
    (left.len() - li).cmp(&(right.len() - ri))
}

fn compare_collation_keys(left: &str, right: &str, numeric: bool) -> Ordering {
    if numeric {
        compare_digit_runs(left, right)
    } else {
        left.cmp(right)
    }
}

fn case_first_order(left: &str, right: &str, case_first: &str) -> Ordering {
    if !matches!(case_first, "upper" | "lower") {
        return Ordering::Equal;
    }
    for (left, right) in left.chars().zip(right.chars()) {
        if left == right || left.to_lowercase().to_string() != right.to_lowercase().to_string() {
            continue;
        }
        let left_upper = left.is_uppercase();
        let right_upper = right.is_uppercase();
        if left_upper != right_upper {
            let upper_first = case_first == "upper";
            return if left_upper == upper_first {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
    }
    Ordering::Equal
}

type Collate = fn(i32, &[u8], &[u8]) -> Ordering;

/// The CLDR collation algorithm (ICU4X: UCA root plus the locale tailorings),
/// configured as V8 configures ICU for ECMA-402. Filled by the
/// `intl-collation` install, which the compiler selects for a program that
/// names `localeCompare` or `Collator`; the data is about 1 MB.
static COLLATE: Hook<Collate> = Hook::empty();

/// Order two WTF-8 payloads by the packed configuration `id`
/// ([`super::config::pack`]), 0 being the default collator. `None` without
/// the `intl-collation` install.
#[inline]
pub(crate) fn collate(id: i32, left: &[u8], right: &[u8]) -> Option<Ordering> {
    COLLATE.get().map(|f| f(id, left, right))
}

/// The tables' answer, whatever is installed.
#[cfg(all(test, feature = "intl-collation"))]
pub(super) fn with_tables(options: &CollatorCompareOptions, left: &[u8], right: &[u8]) -> Ordering {
    icu::with_tables(options, left, right)
}

/// The `intl-collation` install.
#[cfg(feature = "intl-collation")]
pub(crate) fn install_collation() {
    COLLATE.set(icu::collate);
}

#[cfg(feature = "intl-collation")]
mod icu {
    use super::super::search_collation::{SEARCH, SearchCollationProvider};
    use super::super::{ascii_order, config};
    use super::CollatorCompareOptions;
    use icu_collator::options::{AlternateHandling, CaseLevel, CollatorOptions, Strength};
    use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};
    use std::cell::RefCell;
    use std::cmp::Ordering;
    use std::rc::Rc;

    /// A collator over compiled data, or one that owns payloads from the
    /// search-collation provider (`usage: "search"`).
    enum IcuCollator {
        Compiled(CollatorBorrowed<'static>),
        Search(Box<Collator>),
    }

    struct Prepared {
        id: i32,
        /// Two ASCII strings compare with [`ascii_order::compare`].
        ascii: bool,
        collator: IcuCollator,
    }

    /// A program with more configurations than this builds their collators again.
    const MOST: usize = 16;

    crate::perry_thread_local! {
        static PREPARED: RefCell<Vec<Rc<Prepared>>> = const { RefCell::new(Vec::new()) };
    }

    fn prepared(id: i32) -> Rc<Prepared> {
        if let Some(found) = PREPARED.with(|all| all.borrow().iter().find(|p| p.id == id).cloned())
        {
            return found;
        }
        let options = config::unpack(id);
        let made = Rc::new(Prepared {
            id,
            ascii: ascii_order::applies(&options),
            collator: build(&options),
        });
        PREPARED.with(|all| {
            let mut all = all.borrow_mut();
            if all.len() >= MOST {
                all.remove(0);
            }
            all.push(made.clone());
        });
        made
    }

    pub(super) fn collate(id: i32, left: &[u8], right: &[u8]) -> Ordering {
        if left == right {
            return Ordering::Equal;
        }
        if id == 0
            && let Some(order) = ascii_order::compare(left, right)
        {
            return order;
        }
        let prepared = prepared(id);
        if prepared.ascii
            && let Some(order) = ascii_order::compare(left, right)
        {
            return order;
        }
        by_tables(&prepared.collator, left, right)
    }

    fn by_tables(collator: &IcuCollator, left: &[u8], right: &[u8]) -> Ordering {
        match collator {
            IcuCollator::Compiled(c) => compare_wtf8(c, left, right),
            IcuCollator::Search(c) => compare_wtf8(&c.as_borrowed(), left, right),
        }
    }

    #[cfg(test)]
    pub(super) fn with_tables(o: &CollatorCompareOptions, left: &[u8], right: &[u8]) -> Ordering {
        by_tables(&prepared(config::pack(o)).collator, left, right)
    }

    /// The ICU locale for a resolved ECMA-402 collator: the resolved base
    /// locale with its `co`/`kn`/`kf` keywords spelled from the resolved
    /// options (usage "search" selects the `search` collation, as in V8).
    fn icu_locale_tag(o: &CollatorCompareOptions) -> String {
        let mut tag = format!("{}-u", o.locale);
        let collation = if o.usage == "search" {
            SEARCH
        } else {
            o.collation.as_str()
        };
        if collation != "default" {
            tag.push_str("-co-");
            tag.push_str(collation);
        }
        tag.push_str(if o.numeric { "-kn-true" } else { "-kn-false" });
        tag.push_str("-kf-");
        tag.push_str(&o.case_first);
        tag
    }

    fn build(o: &CollatorCompareOptions) -> IcuCollator {
        let tag = icu_locale_tag(o);
        let locale = icu_locale_core::Locale::try_from_str(&tag)
            .or_else(|_| icu_locale_core::Locale::try_from_str("und"))
            .expect("und is a valid locale");
        let prefs = CollatorPreferences::from(&locale);
        let mut options = CollatorOptions::default();
        // ECMA-402 sensitivity -> strength / caseLevel (V8 Intl::CreateCollator).
        match o.sensitivity.as_str() {
            "base" => options.strength = Some(Strength::Primary),
            "accent" => options.strength = Some(Strength::Secondary),
            "case" => {
                options.strength = Some(Strength::Primary);
                options.case_level = Some(CaseLevel::On);
            }
            _ => options.strength = Some(Strength::Tertiary),
        }
        options.alternate_handling = Some(if o.ignore_punctuation {
            AlternateHandling::Shifted
        } else {
            AlternateHandling::NonIgnorable
        });
        if o.usage == "search" {
            // ICU's search collation of the nearest locale that has one, else
            // the root search collation (never the standard tailoring).
            if let Ok(collator) =
                Collator::try_new_unstable(&SearchCollationProvider, prefs, options)
            {
                return IcuCollator::Search(Box::new(collator));
            }
        }
        IcuCollator::Compiled(
            Collator::try_new(prefs, options)
                .or_else(|_| Collator::try_new(CollatorPreferences::default(), options))
                .expect("root collation data is compiled in"),
        )
    }

    /// Compare two WTF-8 payloads the way V8's ICU4C collator compares the
    /// UTF-16 strings they encode.
    ///
    /// ICU4X replaces every unpaired surrogate with U+FFFD, but ICU4C gives an
    /// unpaired surrogate the *unassigned-implicit* CE computed from its own
    /// code point (`CollationIterator`, `LEAD_SURROGATE_TAG` / trie default),
    /// so in V8 `"\uD800" < "\uDC00" < "\uE000" < "\uFFFD"`. Unassigned
    /// implicit primaries all share lead byte FE and grow with the code point;
    /// no other CE has that lead byte, and such a CE never takes part in a
    /// contraction or in canonical reordering. So a monotone renaming of the
    /// implicit code points (surrogates included) onto other implicit code
    /// points preserves every comparison. The ones at or above U+E000 that
    /// occur in either string are renamed, in order, onto the private-use
    /// planes 15 and 16, which Unicode's stability policy keeps implicit. Ones
    /// below U+D800 already sort below every target and stay as they are.
    fn compare_wtf8(collator: &CollatorBorrowed<'_>, left: &[u8], right: &[u8]) -> Ordering {
        if !has_lone_surrogate(left) && !has_lone_surrogate(right) {
            return collator.compare_utf8(left, right);
        }
        let points = |bytes| crate::string::wtf8::Wtf8Str::from_wtf8_bytes(bytes).code_points();
        // The implicit code points to rename: every surrogate, plus whatever
        // the collator itself orders inside the private-use range
        // [U+E000, U+10FFFD] (all unassigned and private-use code points from
        // U+E000 up, but not U+FFFD or U+FFFF, whose primaries are higher).
        let mut renamed: Vec<u32> = points(left)
            .chain(points(right))
            .filter(|&cp| cp >= 0xD800)
            .collect();
        renamed.sort_unstable();
        renamed.dedup();
        let low = "\u{E000}";
        let high = "\u{10FFFD}";
        renamed.retain(|&cp| match char::from_u32(cp) {
            None => true,
            Some(c) => {
                let mut buf = [0u8; 4];
                let s: &str = c.encode_utf8(&mut buf);
                collator.compare(s, low) != Ordering::Less
                    && collator.compare(s, high) != Ordering::Greater
            }
        });
        const PLANE: usize = 0xFFFE; // U+xFFFE and U+xFFFF are not private use.
        if renamed.len() > 2 * PLANE {
            return collator.compare_utf8(left, right);
        }
        // U+FDD1 before the first letter of a script is one unit of the root
        // collation, below every implicit code point: it keeps its name there.
        let starts_unit = |next: Option<char>| {
            next.is_some_and(|next| {
                collator.compare(&format!("\u{FDD1}{next}"), low) == Ordering::Less
            })
        };
        let rename = |cp: u32, next: Option<u32>| -> char {
            if cp == 0xFDD1 && starts_unit(next.and_then(char::from_u32)) {
                return '\u{FDD1}';
            }
            match renamed.binary_search(&cp) {
                Ok(rank) => {
                    let target = if rank < PLANE {
                        0xF_0000 + rank as u32
                    } else {
                        0x10_0000 + (rank - PLANE) as u32
                    };
                    char::from_u32(target).expect("private-use code point")
                }
                Err(_) => char::from_u32(cp).expect("only surrogates are not chars"),
            }
        };
        let renamed = |bytes| -> String {
            let mut points = points(bytes).peekable();
            std::iter::from_fn(|| points.next().map(|cp| rename(cp, points.peek().copied())))
                .collect()
        };
        collator.compare(&renamed(left), &renamed(right))
    }

    /// A WTF-8 lone surrogate is ED A0..BF xx; well-formed UTF-8 has ED 80..9F.
    fn has_lone_surrogate(bytes: &[u8]) -> bool {
        bytes.contains(&0xED)
            && bytes
                .windows(2)
                .any(|w| w[0] == 0xED && (0xA0..=0xBF).contains(&w[1]))
    }
}

/// The order without the `intl-collation` install: letters by their base
/// letter, then accents, then case. No rules of any language.
pub(super) fn approximate_order(
    options: &CollatorCompareOptions,
    left: &str,
    right: &str,
) -> Ordering {
    let primary = compare_collation_keys(
        &base_collation_key(left, false),
        &base_collation_key(right, false),
        options.numeric,
    );
    if primary != Ordering::Equal || options.sensitivity == "base" {
        return primary;
    }
    let normalized_left = collation_normalize(left);
    let normalized_right = collation_normalize(right);
    if options.sensitivity == "accent" {
        return compare_collation_keys(
            &normalized_left.to_lowercase(),
            &normalized_right.to_lowercase(),
            options.numeric,
        );
    }
    let case_order = case_first_order(&normalized_left, &normalized_right, &options.case_first);
    if case_order != Ordering::Equal {
        return case_order;
    }
    if options.sensitivity == "case" {
        return compare_collation_keys(
            &base_collation_key(&normalized_left, true),
            &base_collation_key(&normalized_right, true),
            options.numeric,
        );
    }
    compare_collation_keys(&normalized_left, &normalized_right, options.numeric)
}

/// Orders observed in Electron 44 (V8 + ICU) for the same inputs.
#[cfg(all(test, feature = "intl-collation"))]
mod icu_order_tests {
    use super::*;

    fn collator_compare_order(o: &CollatorCompareOptions, a: &str, b: &str) -> Ordering {
        with_tables(o, a.as_bytes(), b.as_bytes())
    }

    fn options(locale: &str, sensitivity: &str, numeric: bool) -> CollatorCompareOptions {
        CollatorCompareOptions {
            locale: locale.to_string(),
            usage: "sort".to_string(),
            collation: "default".to_string(),
            sensitivity: sensitivity.to_string(),
            numeric,
            case_first: "false".to_string(),
            ignore_punctuation: false,
        }
    }
    fn sorted(o: &CollatorCompareOptions, items: &[&str]) -> Vec<String> {
        let mut out: Vec<String> = items.iter().map(|s| s.to_string()).collect();
        out.sort_by(|a, b| collator_compare_order(o, a, b));
        out
    }

    #[test]
    fn root_order_matches_icu() {
        let items = [
            "file10.ts",
            "file2.ts",
            "File1.ts",
            "file1.ts",
            "äbc",
            "abc",
            "Äbc",
            "a-b",
            "a_b",
            "ab",
            "é",
            "e",
            "ß",
            "ss",
            "_x",
            "-x",
            "1x",
        ];
        assert_eq!(
            sorted(&options("en-US", "variant", false), &items),
            [
                "_x",
                "-x",
                "1x",
                "a_b",
                "a-b",
                "ab",
                "abc",
                "äbc",
                "Äbc",
                "e",
                "é",
                "file1.ts",
                "File1.ts",
                "file10.ts",
                "file2.ts",
                "ss",
                "ß"
            ]
        );
        assert_eq!(
            // (V8 also orders "x9" before "x09"; icu_collator 2.2 agrees, 2.3
            // compares them equal, so the pair is left to the fixture, which
            // links the renderer's pinned 2.2.)
            sorted(
                &options("en-US", "variant", true),
                &["file10.ts", "file2.ts", "file1.ts", "x9", "x10"]
            ),
            ["file1.ts", "file2.ts", "file10.ts", "x9", "x10"]
        );
    }

    #[test]
    fn tailorings_and_strengths_match_icu() {
        assert_eq!(
            sorted(
                &options("sv", "variant", false),
                &["ä", "a", "z", "ö", "o", "å", "aa"]
            ),
            ["a", "aa", "o", "z", "å", "ä", "ö"]
        );
        assert_eq!(
            sorted(&options("es", "variant", false), &["ñ", "n", "o"]),
            ["n", "ñ", "o"]
        );
        let base = options("en", "base", false);
        assert_eq!(collator_compare_order(&base, "a", "A"), Ordering::Equal);
        assert_eq!(collator_compare_order(&base, "a", "á"), Ordering::Equal);
        let accent = options("en", "accent", false);
        assert_eq!(collator_compare_order(&accent, "a", "á"), Ordering::Less);
        let mut phonebook = options("de", "variant", false);
        phonebook.collation = "phonebk".to_string();
        assert_eq!(
            sorted(&phonebook, &["Äpfel", "Affe", "Aepfel"]),
            ["Aepfel", "Äpfel", "Affe"]
        );
    }

    fn search(locale: &str, sensitivity: &str) -> CollatorCompareOptions {
        let mut o = options(locale, sensitivity, false);
        o.usage = "search".to_string();
        o
    }

    /// `usage: "search"` uses the locale's CLDR search tailoring (de, da) and
    /// otherwise the root search collation, never the standard tailoring
    /// (#26; orders from Electron 44 / ICU 78).
    #[test]
    fn search_collations_match_icu() {
        use std::cmp::Ordering::*;
        // de search: ä/ö/ü are secondary variants of ae/oe/ue.
        let de = search("de", "variant");
        assert_eq!(collator_compare_order(&de, "ä", "ae"), Greater);
        assert_eq!(
            collator_compare_order(&search("de", "base"), "ä", "ae"),
            Equal
        );
        assert_eq!(
            sorted(&de, &["äbc", "æ", "ä", "abc", "ab", "aa"]),
            ["aa", "ab", "abc", "ä", "æ", "äbc"]
        );
        assert_eq!(sorted(&de, &["ö", "ø", "o"]), ["o", "ø", "ö"]);
        // usage search replaces a requested collation (V8 sets co=search).
        let mut phonebook = search("de", "variant");
        phonebook.collation = "phonebk".to_string();
        assert_eq!(collator_compare_order(&phonebook, "ä", "ae"), Greater);
        // The standard German collation is unchanged.
        assert_eq!(
            collator_compare_order(&options("de", "variant", false), "ä", "ae"),
            Less
        );

        // da search: Danish letters after z, but no caseFirst=upper.
        let da = search("da", "variant");
        assert_eq!(collator_compare_order(&da, "a", "A"), Less);
        assert_eq!(
            sorted(&da, &["File1.ts", "file1.ts", "ZETA", "zeta"]),
            ["file1.ts", "File1.ts", "zeta", "ZETA"]
        );
        assert_eq!(
            sorted(&da, &["aa", "å", "ø", "æ", "z"]),
            ["z", "æ", "ø", "å", "aa"]
        );

        // No search tailoring: the root search collation.
        assert_eq!(
            sorted(&search("cs", "variant"), &["i", "h", "cz", "ch"]),
            ["ch", "cz", "h", "i"]
        );
        assert_eq!(
            sorted(&search("lt", "base"), &["y", "j", "i"]),
            ["i", "j", "y"]
        );
        assert_eq!(
            sorted(&search("hu", "variant"), &["œuf", "ö", "o"]),
            ["o", "ö", "œuf"]
        );
        let et = search("et", "variant");
        assert_eq!(sorted(&et, &["z", "v", "ä", "b"]), ["ä", "b", "v", "z"]);
        assert_eq!(collator_compare_order(&et, "ä", "ae"), Less);
        let th = search("th", "variant");
        assert_eq!(collator_compare_order(&th, "a-b", "ab"), Less);
        assert_eq!(sorted(&th, &["x9", "_x"]), ["_x", "x9"]);
        let ja = search("ja", "variant");
        assert_eq!(collator_compare_order(&ja, "ｱ", "ア"), Greater);
        assert_eq!(collator_compare_order(&ja, "あ", "ア"), Less);
        for zh in [search("zh-CN", "variant"), search("zh-TW", "variant"), {
            let mut stroke = search("zh", "variant");
            stroke.collation = "stroke".to_string();
            stroke
        }] {
            assert_eq!(collator_compare_order(&zh, "a", "á"), Less);
            assert_eq!(collator_compare_order(&zh, "e", "é"), Less);
        }
    }
}
