//! Component formats with time fields, and the numeric date with an era, on
//! the locale's CLDR data in every `intl-datetime` build: the locale's field
//! order, separators, date-time glue and hour cycle (`5.1.2026, 14:07`,
//! `2026/1/5 14:07`), with the era inside the date (`1/5/2026 AD, 2:07 PM`).
//! The date run is either absent or of digits; other date fields keep the
//! caller's formatter.

use super::kept::{self, Kept, Key};
use super::numeric_date::{date_chain, nearest, walk};
use super::*;
use std::rc::Rc;

/// What a time is written for: its pattern is picked from other ones.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct TimeUse {
    /// The caller appends a time-zone name of this [`zone_symbol`].
    pub zone: Option<usize>,
    /// An endpoint of a range that no interval pattern covers.
    pub range: Option<RangeUse>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RangeUse {
    /// The date is written with each endpoint, or there is none.
    Endpoint,
    /// The date is written once, before both times.
    OneDay,
}

/// ICU's numbers of `z`, `zzzz`, `O`, `OOOO` and `v`: how far two of them are
/// apart is how unlike the patterns written for them are.
const SHORT: usize = 3;
const LONG: usize = 4;
const OFFSETS: [usize; 2] = [19, 20];
const GENERIC: usize = 35;

/// The number of a `timeZoneName` option.
pub(crate) fn zone_symbol(style: &str) -> usize {
    match style {
        "short" => SHORT,
        "shortOffset" => OFFSETS[0],
        "longOffset" => OFFSETS[1],
        "shortGeneric" => GENERIC,
        "longGeneric" => GENERIC + 1,
        _ => LONG,
    }
}

/// A component request with a time field, or a numeric Y/M/D date with an
/// era. Field values are wall-clock in the format's zone.
#[derive(Clone, Copy)]
pub(crate) struct NumericTimeReq<'a> {
    pub locale: &'a str,
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// The month and day style (`numeric` or `2-digit`) of a date whose year
    /// is `numeric`, with no other date field; `None` without a date.
    pub numeric_date: Option<&'a str>,
    /// `era` option; the caller sends it only with a numeric Gregorian date.
    pub era_style: Option<&'a str>,
    pub hour_style: Option<&'a str>,
    pub minute_style: Option<&'a str>,
    pub second_style: Option<&'a str>,
    /// Resolved hour cycle (see [`resolve_hour_cycle`]).
    pub hour_cycle: &'a str,
    pub time_use: TimeUse,
}

/// Format `req` as typed parts, or `None` when ICU4X cannot express it.
pub(crate) fn format_numeric_time_parts(
    req: &NumericTimeReq,
) -> Option<Vec<(&'static str, String)>> {
    let (h, mi, s) = (req.hour_style, req.minute_style, req.second_style);
    let has_time = h.is_some() || mi.is_some() || s.is_some();
    let with_era = req.numeric_date == Some("numeric") && req.era_style.is_some();
    if h.is_some() && s.is_some() && mi.is_none() || h.is_none() && has_time == with_era {
        return None;
    }
    if let (Some(style), None, true) = (req.numeric_date, req.era_style, has_time) {
        // ICU4C's generator joins the `yMd`/`yMMdd` date and the time skeleton
        // with the short dateTimeFormat (`{1}, {0}`, zh-Hant `{1}\u{2009}{0}`).
        let time = format_numeric_time_parts(&NumericTimeReq {
            numeric_date: None,
            ..*req
        })?;
        let date = format_default_numeric_parts(&CompReq {
            locale: req.locale,
            year: req.year,
            month: req.month,
            day: req.day,
            hour: 0,
            minute: 0,
            second: 0,
            has_year: true,
            has_month: true,
            has_day: true,
            year_style: Some("numeric"),
            month_style: Some(style),
            day_style: Some(style),
            weekday_style: None,
            has_hour: false,
            has_minute: false,
            has_second: false,
            hour_cycle: None,
            hour12: None,
        })?;
        return glue_short(req.locale, date, time);
    }
    let twelve = |hc: &str| matches!(hc, "h11" | "h12");
    let own_family =
        h.is_some() && default_hour_cycle(req.locale).map(twelve) == Some(twelve(req.hour_cycle));
    let time = Time::try_new(req.hour, req.minute, req.second, 0).ok()?;
    if req.numeric_date.is_none()
        && let Some(kept) = kept_time_pattern(req)
    {
        let parts = kept.parts((req.year, req.month, req.day), time)?;
        return Some(finish_time(req, parts, kept.hour_width));
    }
    let loc: Locale = req.locale.parse().ok()?;
    let mut prefs: DateTimeFormatterPreferences = (&loc).into();
    let mut builder = FieldSetBuilder::default();
    let mut hour_width = None;
    let clock = h.map(|_| icu_hour_cycle(req.hour_cycle));
    if h.is_some() {
        prefs.hour_cycle = clock;
        builder.time_precision = Some(if s.is_some() {
            TimePrecision::Second
        } else if mi.is_some() {
            TimePrecision::Minute
        } else {
            TimePrecision::Hour
        });
        hour_width = asked_hour_width(req, own_family);
    }
    if req.numeric_date.is_some() {
        builder.date_fields = Some(DateFields::YMD);
        builder.length = Some(Length::Short);
        if req.era_style.is_some() {
            builder.year_style = Some(YearStyle::WithEra);
        }
    }

    let date = Date::try_new_iso(req.year, req.month, req.day).ok()?;
    let formatter = kept::formatter(req.locale, clock, builder)?;
    let formatted = formatter.format(&DateTime { date, time });
    let mut sink = DatePartsSink::default();
    // ICU4X's semantic era is the abbreviated name (`GGG`); the long and
    // narrow names take the same pattern with a wider or narrower field.
    let mut pattern = formatted.pattern().to_string();
    let mut rewritten = true;
    match req.era_style {
        Some("long") => pattern = pattern.replace("GGG", "GGGG"),
        Some("narrow") => pattern = pattern.replace("GGG", "GGGGG"),
        _ => rewritten = false,
    }
    // A component format's hour takes the region's preferred hour symbol,
    // which CLDR timeData gives as `h` or `H`, so its day period is `a`
    // (zh-Hant `上午12:30`); ICU4X's time patterns can carry the flexible `B`
    // (`凌晨12:30`) that only `timeStyle` uses.
    if let Some(with_am_pm) = flexible_day_period_as_am_pm(&pattern) {
        pattern = with_am_pm;
        rewritten = true;
    }
    let parts = if rewritten {
        Kept::new(prefs, &pattern, None)?.parts((req.year, req.month, req.day), time)?
    } else {
        formatted.write_to_parts(&mut sink).ok()?;
        sink.parts
    };
    Some(finish_time(req, parts, hour_width))
}

/// The hour in its width and clock, and every value normalized.
fn finish_time(
    req: &NumericTimeReq,
    mut parts: Vec<(&'static str, String)>,
    hour_width: Option<usize>,
) -> Vec<(&'static str, String)> {
    for (kind, value) in parts.iter_mut() {
        if *kind == "hour" {
            if let Some(width) = hour_width {
                *value = set_hour_width(value, width);
            }
            if req.hour_cycle == "h24" && req.hour == 0 {
                *value = midnight_24(value);
            }
        }
        *value = normalize(value);
    }
    parts
}

/// The hour's digits when the options decide them. A `2-digit` hour is two
/// digits in every locale and clock. A `numeric` hour beside a `2-digit` field
/// makes ICU4C's skeleton match inexact, so it takes one digit, but only within
/// the locale's own clock family, and not beside a zone without seconds, where
/// the match is of another kind (de `09:30 MEZ`, but `9:30:00 MEZ`).
fn asked_hour_width(req: &NumericTimeReq, own_family: bool) -> Option<usize> {
    let beside = [req.minute_style, req.second_style].contains(&Some("2-digit"));
    match req.hour_style? {
        "2-digit" => Some(2),
        _ if own_family
            && beside
            && (req.time_use.zone.is_none() || req.second_style.is_some()) =>
        {
            Some(1)
        }
        _ => None,
    }
}

/// The compiled pattern of a time without a date.
fn kept_time_pattern(req: &NumericTimeReq) -> Option<Rc<Kept>> {
    let width = |style: Option<&str>| match style {
        None => 0,
        Some("2-digit") => 2,
        Some(_) => 1,
    };
    let widths = [req.hour_style, req.minute_style, req.second_style].map(width);
    let key = Key {
        locale: req.locale.to_string(),
        widths,
        time: Some((
            icu_hour_cycle(req.hour_cycle),
            req.hour_cycle == "h24",
            req.time_use,
        )),
        again: false,
    };
    kept::pattern(key, |_| {
        let loc: Locale = req.locale.parse().ok()?;
        let chain = date_chain(&loc);
        let zone = req.time_use.zone;
        let mut found = cldr_time_pattern(&chain, req.hour_cycle, widths, zone)?;
        // ICU keeps the hour of a listed skeleton that has the width asked for,
        // and writes any other hour in that width (de `09:07`, but `9:07` for
        // a one-digit hour that the `HH:mm` style is closest to).
        let mut hour_width = (!found.listed || found.widths[0] != widths[0]).then_some(widths[0]);
        if let Some(range) = req.time_use.range {
            // ICU looks a range's pattern up by the fields of the single
            // format's pattern and keeps the hour it finds (vi `H:mm`, but
            // `HH:mm` in a range).
            let mut fields = time_widths(&found.pattern).map_or(widths, |(own, _)| own);
            fields[0] = hour_width.take().unwrap_or(fields[0]);
            let mut zone = zone;
            if range == RangeUse::OneDay {
                // Within one day it takes one digit of the hour and the minute,
                // and leaves out an offset zone.
                fields[0] = fields[0].min(1);
                fields[1] = fields[1].min(1);
                zone = zone.filter(|zone| !OFFSETS.contains(zone));
            }
            found = cldr_time_pattern(&chain, req.hour_cycle, fields, zone)?;
        }
        let pattern = flexible_day_period_as_am_pm(&found.pattern).unwrap_or(found.pattern);
        Kept::new((&loc).into(), &pattern, hour_width)
    })
}

/// The widths of hour, minute and second in a pattern that has no other field
/// than these and `a`, and whether its clock has 12 hours.
fn time_widths(pattern: &str) -> Option<([usize; 3], bool)> {
    let mut widths = Some([0; 3]);
    let mut twelve = false;
    walk(pattern, |field, _, width| {
        let at = match field {
            None | Some('a') => return,
            Some(hour @ ('h' | 'H' | 'K' | 'k')) => {
                twelve = matches!(hour, 'h' | 'K');
                0
            }
            Some('m') => 1,
            Some('s') => 2,
            Some(_) => {
                widths = None;
                return;
            }
        };
        if let Some(widths) = &mut widths {
            widths[at] = width;
        }
    });
    Some((widths?, twelve))
}

/// A pattern of [`cldr_time_pattern`].
struct Found {
    /// The widths of its skeleton.
    widths: [usize; 3],
    /// From `availableFormats`, not from a time style.
    listed: bool,
    pattern: String,
}

/// The locale's pattern of a time (fr `HH 'h'`, tr `a h:mm`) in the hour symbol
/// of the request's clock. `widths` are those of hour, minute and second, 0 for
/// an absent one. As in ICU's generator the closest skeleton wins, of its time
/// styles and `availableFormats`: es-AR has `hh:mm:ss` for `hms` and `h:mm:ss a`
/// for the medium style, ko `H시 m분 s초` for `Hms` and `HH:mm:ss` for `HHmmss`.
/// With `zone` it is the pattern of a time with a zone, without the zone.
fn cldr_time_pattern(
    chain: &[String],
    cycle: &str,
    widths: [usize; 3],
    zone: Option<usize>,
) -> Option<Found> {
    if widths[0] == 0 {
        // Without an hour ICU writes the digits of its one skeleton: a minute
        // or a second alone has no zero before it in any locale.
        let pattern = match widths {
            [_, _, 0] => "m",
            [_, 0, _] => "s",
            _ => nearest(chain, "available/ms")?.1,
        };
        return Some(Found {
            widths,
            listed: true,
            pattern: pattern.to_string(),
        });
    }
    let twelve = matches!(cycle, "h11" | "h12");
    let skeletons: &[(&str, [usize; 3])] = match (twelve, widths, zone.is_some()) {
        (true, [_, 0, _], false) => &[("h", [1, 0, 0])],
        (true, [_, _, 0], false) => &[("hm", [1, 1, 0])],
        (true, _, false) => &[("hms", [1, 1, 1])],
        (false, [_, 0, _], false) => &[("H", [1, 0, 0])],
        (false, [_, _, 0], false) => &[("HHmm", [2, 2, 0]), ("Hmm", [1, 2, 0]), ("Hm", [1, 1, 0])],
        (false, _, false) => &[("HHmmss", [2, 2, 2]), ("Hms", [1, 1, 1])],
        (true, [_, 0, _], true) => &[("hv", [1, 0, 0])],
        (true, [_, _, 0], true) => &[("hmv", [1, 1, 0])],
        (true, _, true) => &[("hmsv", [1, 1, 1])],
        (false, [_, 0, _], true) => &[("Hv", [1, 0, 0])],
        (false, [_, _, 0], true) => &[("Hmv", [1, 1, 0])],
        (false, _, true) => &[("Hmsv", [1, 1, 1])],
    };
    // ICU numbers the hour symbols 16 apart: one digit of `k` is closer to two
    // digits of `H` than to one.
    let symbol = if matches!(cycle, "h11" | "h24") {
        16
    } else {
        0
    };
    // `own_zone` is the zone that the pattern is written for.
    let distance = |own: &[usize; 3], own_zone: usize| {
        (symbol + widths[0]).abs_diff(own[0])
            + widths[1].abs_diff(own[1])
            + widths[2].abs_diff(own[2])
            + zone.map_or(0, |zone| zone.abs_diff(own_zone))
    };
    let available: Vec<_> = skeletons
        .iter()
        .filter_map(|(skeleton, own)| {
            let (depth, pattern) = nearest(chain, &format!("available/{skeleton}"))?;
            let pattern = match zone {
                Some(_) => pattern.strip_suffix('v')?.trim_end(),
                None => pattern,
            };
            Some((distance(own, GENERIC), depth + 1, *own, true, pattern))
        })
        .collect();
    let rows: [(&[&str], usize); 2] = match zone {
        Some(_) => [
            (
                &[
                    "timeFormat/zonedFull",
                    "timeFormat/zoned",
                    "timeFormat/medium",
                ],
                LONG,
            ),
            (&["timeFormat/zoned", "timeFormat/medium"], SHORT),
        ],
        None => [(&["timeFormat/short"], 0), (&["timeFormat/medium"], 0)],
    };
    let styles = rows.iter().filter_map(|(keys, own_zone)| {
        // The full style ends in `zzzz`, the long one in `z`: both have seconds.
        let (_, pattern) = keys.iter().find_map(|key| nearest(chain, key))?;
        let (own, own_clock) = time_widths(pattern)?;
        let same_fields = own.iter().zip(widths).all(|(a, b)| (*a == 0) == (b == 0));
        // A listed skeleton replaces a style's equal one (yo `HH:mm`, not `H:m`).
        let replaced = zone.is_none() && available.iter().any(|(_, _, listed, ..)| *listed == own);
        let zoned = zone.is_none() || widths[2] > 0;
        (same_fields && own_clock == twelve && !replaced && zoned).then_some((
            distance(&own, *own_zone),
            0,
            own,
            false,
            pattern,
        ))
    });
    // Of two equally close ones ICU takes the one it read first: a style, then
    // the nearer locale.
    let (_, _, widths, listed, pattern) = styles
        .chain(available.iter().copied())
        .min_by_key(|(distance, depth, ..)| (*distance, *depth))?;
    // Every other piece is outside quotes.
    let pieces = pattern
        .split('\'')
        .enumerate()
        .map(|(at, piece)| match cycle {
            "h11" if at % 2 == 0 => piece.replace('h', "K"),
            "h12" if at % 2 == 0 => piece.replace('K', "h"),
            _ => piece.to_string(),
        });
    Some(Found {
        widths,
        listed,
        pattern: pieces.collect::<Vec<_>>().join("'"),
    })
}

/// `pattern` with each unquoted `B` written as `a`, or `None` when it has none.
fn flexible_day_period_as_am_pm(pattern: &str) -> Option<String> {
    let mut quoted = false;
    let mut found = false;
    let out = pattern
        .chars()
        .map(|ch| match ch {
            '\'' => {
                quoted = !quoted;
                ch
            }
            'B' if !quoted => {
                found = true;
                'a'
            }
            _ => ch,
        })
        .collect();
    found.then_some(out)
}

/// A date of digits other than a plain Y/M/D (`{month, day}`), joined with the
/// time of `req`.
pub(crate) fn format_partial_date_time_parts(
    req: &NumericTimeReq,
    options: [Option<&str>; 3],
) -> Option<Vec<(&'static str, String)>> {
    let time = format_numeric_time_parts(req)?;
    let date = (req.year, req.month, req.day);
    let date = match req.time_use.range {
        Some(_) => format_ranged_date_parts(req.locale, date, options)?,
        None => format_numeric_date_parts(req.locale, date, options)?,
    };
    glue_short(req.locale, date, time)
}

/// The locale's short CLDR dateTimeFormat of the `atTime` type (da `{1}, {0}`).
pub(crate) fn date_time_joint(locale: &str) -> Option<Rc<str>> {
    let find = || {
        let id: Locale = locale.parse().ok()?;
        let chain = crate::intl::cldr::chain(&id.id.to_string());
        let pattern = crate::intl::cldr::INTERVALS.get(&chain, "glue/atTime")?;
        // Only words are quoted (fi `{1} 'klo' {0}`).
        Some(pattern.replace('\'', "").into())
    };
    kept::JOINTS.with(|joints| kept::of_locale(joints, locale, find))
}

/// `date` and `time` joined by the locale's short CLDR dateTimeFormat of the
/// `atTime` type.
fn glue_short(
    locale: &str,
    date: Vec<(&'static str, String)>,
    time: Vec<(&'static str, String)>,
) -> Option<Vec<(&'static str, String)>> {
    let pattern = date_time_joint(locale)?;
    let mut rest = &*pattern;
    let (mut date, mut time) = (Some(date), Some(time));
    let mut parts = Vec::with_capacity(12);
    while let Some(at) = rest.find('{') {
        push_part(&mut parts, "literal", normalize(&rest[..at]));
        let field = match rest.get(at..at + 3)? {
            "{1}" => date.take()?,
            "{0}" => time.take()?,
            _ => return None,
        };
        for (kind, value) in field {
            push_part(&mut parts, kind, value);
        }
        rest = &rest[at + 3..];
    }
    push_part(&mut parts, "literal", normalize(rest));
    Some(parts)
}
