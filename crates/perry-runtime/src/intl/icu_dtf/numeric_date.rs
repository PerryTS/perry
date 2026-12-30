//! A date of digits (`{year, month}`, `{month, day}`, one field, or fields of
//! mixed widths) on the pattern ICU's generator picks from the locale's CLDR
//! `availableFormats` and date styles.

use super::kept::{self, Kept, Key};
use super::*;
use crate::intl::cldr::{self, INTERVALS};

const FIELDS: [char; 3] = ['y', 'M', 'd'];

const SKELETONS: [&str; 11] = [
    "yMMdd", "MMdd", "yMM", "yMd", "MMd", "Mdd", "yM", "Md", "y", "M", "d",
];

/// The options' widths in the order of [`FIELDS`], 0 for an absent field.
/// `None` for a spelled month, no field, or a year with a day alone.
fn widths(options: [Option<&str>; 3]) -> Option<[usize; 3]> {
    let mut widths = [0; 3];
    for (width, option) in widths.iter_mut().zip(options) {
        *width = match option {
            None => 0,
            Some("numeric") => 1,
            Some("2-digit") => 2,
            Some(_) => return None,
        };
    }
    let known = widths != [0; 3] && !(widths[1] == 0 && widths[0] > 0 && widths[2] > 0);
    known.then_some(widths)
}

/// Calls `run` for every field (`Some(letter)`, with its width) and literal
/// character (`None`, with 1) of `pattern`. Quotes stay as they are written.
pub(super) fn walk(pattern: &str, mut run: impl FnMut(Option<char>, char, usize)) {
    let mut chars = pattern.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        quoted ^= ch == '\'';
        if quoted || !ch.is_ascii_alphabetic() {
            run(None, ch, 1);
            continue;
        }
        let mut width = 1;
        while chars.next_if_eq(&ch).is_some() {
            width += 1;
        }
        run(Some(if ch == 'L' { 'M' } else { ch }), ch, width);
    }
}

/// The widths of a pattern that has digits only. `None` for any other field.
fn pattern_widths(pattern: &str) -> Option<[usize; 3]> {
    let mut widths = Some([0; 3]);
    walk(pattern, |field, _, width| {
        if let Some(field) = field {
            let at = FIELDS.iter().position(|f| *f == field);
            match (&mut widths, at) {
                (Some(widths), Some(at)) if at != 1 || width < 3 => widths[at] = width,
                _ => widths = None,
            }
        }
    });
    widths
}

/// The value of `key` in the first locale of `chain` that has one, and the
/// place of that locale.
pub(super) fn nearest(chain: &[String], key: &str) -> Option<(usize, &'static str)> {
    let mut places = chain.iter().enumerate();
    places.find_map(|(at, locale)| Some((at, INTERVALS.get_exact(locale, key)?)))
}

/// The locales to read a pattern from. CLDR has rows for the regions of zh-Hans
/// under the script that [`cldr::data_tag`] leaves out as the likely one.
pub(super) fn date_chain(locale: &Locale) -> Vec<String> {
    let mut chain = cldr::chain(&locale.id.to_string());
    if let Some(region) = chain[0].strip_prefix("zh-")
        && region.len() == 2
    {
        chain.insert(0, format!("zh-Hans-{region}"));
    }
    chain
}

/// How far a skeleton is from the wanted one; the smallest wins.
type Distance = (usize, usize, usize);

/// The locale's pattern for a date with fields of these widths. A field whose
/// width is the skeleton's keeps the pattern's (`MM-dd` for en-CA `Md`).
fn date_pattern(chain: &[String], wanted: [usize; 3]) -> Option<String> {
    let available = SKELETONS.iter().filter_map(|skeleton| {
        let (depth, pattern) = nearest(chain, &format!("available/{skeleton}"))?;
        Some((pattern_widths(skeleton)?, depth, pattern))
    });
    let styles = ["short", "medium"].iter().filter_map(|length| {
        let pattern = INTERVALS.get(chain, &format!("dateFormat/{length}"))?;
        Some((pattern_widths(pattern)?, 0, pattern))
    });
    // Of two equally close skeletons ICU takes the one it read first: that of
    // the nearer locale (en-ZA `Md` before en-001 `MMdd`), then the longer one.
    let mut best: Option<(Distance, [usize; 3], &str)> = None;
    for (widths, depth, pattern) in available.chain(styles) {
        if widths
            .iter()
            .zip(wanted)
            .any(|(w, want)| (*w == 0) != (want == 0))
        {
            continue;
        }
        let distance = widths
            .iter()
            .zip(wanted)
            .map(|(w, want)| w.abs_diff(want))
            .sum();
        let shorter = usize::MAX - widths.iter().sum::<usize>();
        let rank = (distance, depth, shorter);
        if best.is_none_or(|(least, ..)| rank < least) {
            best = Some((rank, widths, pattern));
        }
    }
    let (_, widths, pattern) = best?;
    let mut out = String::new();
    walk(pattern, |field, ch, width| {
        let at = field.and_then(|field| FIELDS.iter().position(|f| *f == field));
        let width = match at {
            // A month that the pattern spells stays a name (mn `LLLLL`).
            Some(at) if widths[at] != wanted[at] && width < 3 => wanted[at],
            _ => width,
        };
        out.extend(std::iter::repeat_n(ch, width));
    });
    Some(out)
}

/// A Gregorian date with the `year`, `month` and `day` options given, all
/// `numeric` or `2-digit`. `None` when they are not, or in another calendar.
pub(crate) fn format_numeric_date_parts(
    locale: &str,
    (year, month, day): (i32, u8, u8),
    options: [Option<&str>; 3],
) -> Option<Vec<(&'static str, String)>> {
    date_parts(locale, (year, month, day), options, false)
}

/// [`format_numeric_date_parts`] beside the times of a range: ICU looks the
/// date up again by the fields of the pattern it found (es-CL `03-2026`, but
/// `3/2026` in a range, as `yMM` is `M/y`).
pub(crate) fn format_ranged_date_parts(
    locale: &str,
    date: (i32, u8, u8),
    options: [Option<&str>; 3],
) -> Option<Vec<(&'static str, String)>> {
    date_parts(locale, date, options, true)
}

fn date_parts(
    locale: &str,
    (year, month, day): (i32, u8, u8),
    options: [Option<&str>; 3],
    again: bool,
) -> Option<Vec<(&'static str, String)>> {
    let key = Key {
        locale: locale.to_string(),
        widths: widths(options)?,
        time: None,
        again,
    };
    let kept = kept::pattern(key, |key| {
        if default_calendar(locale)? != "gregory" {
            return None;
        }
        let id: Locale = locale.parse().ok()?;
        let chain = date_chain(&id);
        let mut pattern = date_pattern(&chain, key.widths)?;
        if again && let Some(widths) = pattern_widths(&pattern) {
            pattern = date_pattern(&chain, widths)?;
        }
        Kept::new(prefs(locale, None, None)?, &pattern, None)
    })?;
    let mut parts = kept.parts((year, month, day), Time::start_of_day())?;
    for (_, value) in parts.iter_mut() {
        *value = normalize(value);
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: Option<&str> = Some("numeric");
    const T: Option<&str> = Some("2-digit");

    fn format(locale: &str, options: [Option<&str>; 3]) -> String {
        format_numeric_date_parts(locale, (2026, 3, 5), options)
            .map(|parts| parts.into_iter().map(|(_, value)| value).collect())
            .unwrap_or_else(|| "none".into())
    }

    #[test]
    fn partial_dates_take_the_order_and_width_of_the_locale() {
        // Node 26.12.1.
        for (locale, options, want) in [
            ("en-US", [N, T, None], "03/2026"),
            ("en-CA", [N, T, None], "2026-03"),
            ("en-CA", [None, N, N], "03-05"),
            ("en-GB", [None, N, N], "05/03"),
            ("en-ZA", [None, N, T], "03/05"),
            ("sv-SE", [None, N, N], "5/3"),
            ("sv-SE", [N, N, None], "2026-03"),
            ("zh-TW", [N, T, None], "2026/03"),
            ("zh-TW", [N, None, None], "2026年"),
            ("zh-TW", [None, None, T], "05日"),
            ("de", [None, T, T], "05.03."),
            ("af", [N, N, T], "2026-3-05"),
            ("en-GB", [T, T, T], "05/03/26"),
            ("ar-EG", [N, N, None], "٣\u{200f}/٢٠٢٦"),
            ("zh-Hans-HK", [T, N, None], "3/26"),
            ("zh-Hans-HK", [T, T, None], "03/26"),
        ] {
            assert_eq!(format(locale, options), want, "{locale} {options:?}");
        }
    }

    #[test]
    fn a_range_looks_the_date_up_again() {
        // Node 26.12.1: `formatRange` with an hour and a minute.
        for (locale, options, want) in [
            ("es-CL", [N, N, None], "3/2026"),
            ("es-CL", [N, T, None], "03-2026"),
            ("es-PR", [N, N, None], "3/2026"),
            ("en-ZA", [None, T, T], "05/03"),
            ("de", [None, T, T], "05.03."),
        ] {
            let parts = format_ranged_date_parts(locale, (2026, 3, 5), options).unwrap();
            let text: String = parts.into_iter().map(|(_, value)| value).collect();
            assert_eq!(text, want, "{locale} {options:?}");
        }
    }

    #[test]
    fn other_dates_are_left_to_the_other_formatters() {
        assert_eq!(format("en-US", [N, None, N]), "none");
        assert_eq!(format("en-US", [N, Some("short"), None]), "none");
        assert_eq!(format("en-US", [None; 3]), "none");
        assert_eq!(format("th-TH", [N, N, None]), "none");
    }
}
