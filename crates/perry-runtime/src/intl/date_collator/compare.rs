use super::*;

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

fn compare_digit_runs(left: &str, right: &str) -> std::cmp::Ordering {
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
            if length_order != std::cmp::Ordering::Equal {
                return length_order;
            }
            let value_order =
                left[left_significant..left_end].cmp(&right[right_significant..right_end]);
            if value_order != std::cmp::Ordering::Equal {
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
        if order != std::cmp::Ordering::Equal {
            return order;
        }
        li += left_char.len_utf8();
        ri += right_char.len_utf8();
    }
    (left.len() - li).cmp(&(right.len() - ri))
}

fn compare_collation_keys(left: &str, right: &str, numeric: bool) -> std::cmp::Ordering {
    if numeric {
        compare_digit_runs(left, right)
    } else {
        left.cmp(right)
    }
}

fn case_first_order(left: &str, right: &str, case_first: &str) -> std::cmp::Ordering {
    if !matches!(case_first, "upper" | "lower") {
        return std::cmp::Ordering::Equal;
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
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
        }
    }
    std::cmp::Ordering::Equal
}

/// With `intl-collation`, Intl.Collator / localeCompare order strings with the
/// real CLDR collation algorithm (ICU4X: UCA root plus the locale tailorings),
/// configured exactly as V8 configures ICU for ECMA-402.
#[cfg(feature = "intl-collation")]
pub(super) fn collator_compare_order(
    options: &CollatorCompareOptions,
    left: &str,
    right: &str,
) -> std::cmp::Ordering {
    icu::with_collator(options, |collator| collator.compare(left, right))
}

#[cfg(feature = "intl-collation")]
pub(crate) fn locale_compare_order(
    options: &CollatorCompareOptions,
    left: &[u8],
    right: &[u8],
) -> std::cmp::Ordering {
    icu::with_collator(options, |collator| icu::compare_wtf8(collator, left, right))
}

/// `(caseFirst, ignorePunctuation)` defaults of `base`'s search collation.
#[cfg(feature = "intl-collation")]
pub(super) fn search_tailoring_defaults(base: &str) -> (&'static str, bool) {
    icu::search_tailoring_defaults(base)
}

#[cfg(feature = "intl-collation")]
mod icu {
    use super::super::search_collation::{SearchCollationProvider, SEARCH};
    use super::CollatorCompareOptions;
    use icu_collator::options::{AlternateHandling, CaseLevel, CollatorOptions, Strength};
    use icu_collator::{Collator, CollatorBorrowed, CollatorPreferences};

    /// A collator over compiled data, or one that owns payloads from the
    /// search-collation provider (`usage: "search"`).
    enum PreparedCollator {
        Compiled(CollatorBorrowed<'static>),
        Search(Collator),
    }

    impl PreparedCollator {
        fn with<R>(&self, f: impl FnOnce(&CollatorBorrowed<'_>) -> R) -> R {
            match self {
                PreparedCollator::Compiled(c) => f(c),
                PreparedCollator::Search(c) => f(&c.as_borrowed()),
            }
        }
    }

    /// The ICU locale for a resolved ECMA-402 collator: the resolved base
    /// locale with its `co`/`kn`/`kf` keywords spelled from the resolved
    /// options (usage "search" selects the `search` collation, as in V8).
    fn icu_locale_tag(o: &CollatorCompareOptions) -> String {
        let base = o.locale.split("-u-").next().unwrap_or("en-US");
        let mut tag = format!("{base}-u");
        let collation = if o.usage == "search" {
            SEARCH
        } else {
            o.collation.as_str()
        };
        if collation != "default" && !collation.is_empty() {
            tag.push_str("-co-");
            tag.push_str(collation);
        }
        tag.push_str(if o.numeric { "-kn-true" } else { "-kn-false" });
        match o.case_first.as_str() {
            "upper" => tag.push_str("-kf-upper"),
            "lower" => tag.push_str("-kf-lower"),
            // "false": the locale's own default (off except e.g. Danish).
            _ => {}
        }
        tag
    }

    fn build(o: &CollatorCompareOptions) -> PreparedCollator {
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
        if o.ignore_punctuation {
            options.alternate_handling = Some(AlternateHandling::Shifted);
        }
        if o.usage == "search" {
            // ICU's search collation of the nearest locale that has one, else
            // the root search collation (never the standard tailoring).
            if let Ok(collator) =
                Collator::try_new_unstable(&SearchCollationProvider, prefs, options)
            {
                return PreparedCollator::Search(collator);
            }
        }
        PreparedCollator::Compiled(
            Collator::try_new(prefs, options)
                .or_else(|_| Collator::try_new(CollatorPreferences::default(), options))
                .expect("root collation data is compiled in"),
        )
    }

    /// The `caseFirst` / alternate-shifted defaults of the search collation
    /// `base` resolves to. V8 reports (and compares with) the ICU collator's
    /// own attributes when no option is given, and that collator is built
    /// from the search tailoring, not the standard one (Danish standard is
    /// upper-first and Thai standard ignores punctuation; their search
    /// collations do neither).
    pub(super) fn search_tailoring_defaults(base: &str) -> (&'static str, bool) {
        use icu_collator::preferences::CollationCaseFirst;
        let base = base.split("-u-").next().unwrap_or("und");
        let locale = icu_locale_core::Locale::try_from_str(&format!("{base}-u-co-{SEARCH}"))
            .or_else(|_| icu_locale_core::Locale::try_from_str("und-u-co-search"))
            .expect("und-u-co-search is a valid locale");
        let Ok(collator) = Collator::try_new_unstable(
            &SearchCollationProvider,
            CollatorPreferences::from(&locale),
            CollatorOptions::default(),
        ) else {
            return ("false", false);
        };
        let resolved = collator.as_borrowed().resolved_options();
        let case_first = match resolved.case_first {
            CollationCaseFirst::Upper => "upper",
            CollationCaseFirst::Lower => "lower",
            _ => "false",
        };
        (
            case_first,
            matches!(resolved.alternate_handling, AlternateHandling::Shifted),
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
    pub(super) fn compare_wtf8(
        collator: &CollatorBorrowed<'_>,
        left: &[u8],
        right: &[u8],
    ) -> std::cmp::Ordering {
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
            // Noncharacters can start CLDR contractions (U+FDD1); keep them.
            Some(_) if is_noncharacter(cp) => false,
            Some(c) => {
                let mut buf = [0u8; 4];
                let s: &str = c.encode_utf8(&mut buf);
                collator.compare(s, low) != std::cmp::Ordering::Less
                    && collator.compare(s, high) != std::cmp::Ordering::Greater
            }
        });
        const PLANE: usize = 0xFFFE; // U+xFFFE and U+xFFFF are not private use.
        if renamed.len() > 2 * PLANE {
            return collator.compare_utf8(left, right);
        }
        let rename = |cp: u32| -> char {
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
        let left: String = points(left).map(rename).collect();
        let right: String = points(right).map(rename).collect();
        collator.compare(&left, &right)
    }

    /// A WTF-8 lone surrogate is ED A0..BF xx; well-formed UTF-8 has ED 80..9F.
    fn has_lone_surrogate(bytes: &[u8]) -> bool {
        bytes
            .windows(2)
            .any(|w| w[0] == 0xED && (0xA0..=0xBF).contains(&w[1]))
    }

    fn is_noncharacter(cp: u32) -> bool {
        (0xFDD0..=0xFDEF).contains(&cp) || cp & 0xFFFE == 0xFFFE
    }

    pub(super) fn with_collator<R>(
        o: &CollatorCompareOptions,
        f: impl FnOnce(&CollatorBorrowed<'_>) -> R,
    ) -> R {
        build(o).with(f)
    }
}

#[cfg(not(feature = "intl-collation"))]
pub(super) fn collator_compare_order(
    options: &CollatorCompareOptions,
    left: &str,
    right: &str,
) -> std::cmp::Ordering {
    let swedish = options.locale == "sv" || options.locale.starts_with("sv-");
    let phonebook = options.collation == "phonebk"
        || (options.usage == "search"
            && (options.locale == "de" || options.locale.starts_with("de-")));
    let primary_left = if swedish {
        swedish_collation_key(left)
            .into_iter()
            .filter_map(char::from_u32)
            .collect()
    } else if phonebook {
        german_phonebook_key(left)
    } else {
        base_collation_key(left, false)
    };
    let primary_right = if swedish {
        swedish_collation_key(right)
            .into_iter()
            .filter_map(char::from_u32)
            .collect()
    } else if phonebook {
        german_phonebook_key(right)
    } else {
        base_collation_key(right, false)
    };
    let primary = compare_collation_keys(&primary_left, &primary_right, options.numeric);
    if primary != std::cmp::Ordering::Equal || options.sensitivity == "base" {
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
    if case_order != std::cmp::Ordering::Equal {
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
        assert_eq!(
            collator_compare_order(&base, "a", "A"),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            collator_compare_order(&base, "a", "á"),
            std::cmp::Ordering::Equal
        );
        let accent = options("en", "accent", false);
        assert_eq!(
            collator_compare_order(&accent, "a", "á"),
            std::cmp::Ordering::Less
        );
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
        let de = search("de-DE", "variant");
        assert_eq!(collator_compare_order(&de, "ä", "ae"), Greater);
        assert_eq!(
            collator_compare_order(&search("de-DE", "base"), "ä", "ae"),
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
            collator_compare_order(&options("de-DE", "variant", false), "ä", "ae"),
            Less
        );

        // da search: Danish letters after z, but no caseFirst=upper.
        let da = search("da-DK", "variant");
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
            sorted(&search("cs-CZ", "variant"), &["i", "h", "cz", "ch"]),
            ["ch", "cz", "h", "i"]
        );
        assert_eq!(
            sorted(&search("lt-LT", "base"), &["y", "j", "i"]),
            ["i", "j", "y"]
        );
        assert_eq!(
            sorted(&search("hu-HU", "variant"), &["œuf", "ö", "o"]),
            ["o", "ö", "œuf"]
        );
        let et = search("et-EE", "variant");
        assert_eq!(sorted(&et, &["z", "v", "ä", "b"]), ["ä", "b", "v", "z"]);
        assert_eq!(collator_compare_order(&et, "ä", "ae"), Less);
        let th = search("th-TH", "variant");
        assert_eq!(collator_compare_order(&th, "a-b", "ab"), Less);
        assert_eq!(sorted(&th, &["x9", "_x"]), ["_x", "x9"]);
        let ja = search("ja-JP", "variant");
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

    /// The search tailorings set neither caseFirst nor alternate=shifted, so a
    /// Danish or Thai search collator resolves `caseFirst: "false"` and
    /// `ignorePunctuation: false` (the standard ones: "upper" / true).
    #[test]
    fn search_collation_defaults_come_from_the_search_tailoring() {
        for base in ["da", "th", "de", "en-US", "zh-TW", "mt"] {
            assert_eq!(search_tailoring_defaults(base), ("false", false), "{base}");
        }
        assert!(super::super::default_ignore_punctuation("th-TH", "sort"));
        assert!(!super::super::default_ignore_punctuation("th-TH", "search"));
        assert_eq!(
            crate::intl::collator_locale::default_case_first("da"),
            "upper"
        );
    }
}
