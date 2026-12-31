//! `formatRange` layout from the CLDR `intervalFormats` of the locale chain,
//! following ICU's `DateIntervalFormat`: the skeleton of the formatted fields
//! picks the closest interval skeleton, the greatest differing field picks its
//! pattern, and the pattern's fields are filled from each endpoint's parts, so
//! calendar, numbering system and names stay those of the single format.

use super::*;
use crate::intl::cldr::{self, INTERVALS};
use crate::intl::date_collator::icu::{CivilTime, StyleOptions, icu_range_endpoint_parts};

const RS: char = '\u{1e}';
const US: char = '\u{1f}';

/// The zone-local wall-clock fields of an endpoint.
type Local = (i32, u32, u32, u32, u32, u32);

/// What every field of a range is rendered with: the locale chain, the key
/// prefixes of the calendar's interval patterns (`<calendar>/`, `generic/`,
/// Gregorian), and the hour cycle.
struct Ctx<'a> {
    locale: &'a str,
    calendar: &'a str,
    chain: &'a [String],
    forms: &'static [&'static str],
    hour_cycle: Option<&'a str>,
    era_width: usize,
}

impl Ctx<'_> {
    fn get(&self, key: &str) -> Option<&'static str> {
        self.forms
            .iter()
            .find_map(|form| INTERVALS.get(self.chain, &format!("{form}{key}")))
    }
}

/// Key prefixes of a calendar's interval patterns, most specific first; the
/// islamic variants and ethioaa read their base calendar's.
fn calendar_forms(calendar: &str) -> &'static [&'static str] {
    match calendar {
        "gregory" | "iso8601" => &[""],
        "buddhist" => &["buddhist/", "generic/", ""],
        "coptic" => &["coptic/", "generic/", ""],
        "ethiopic" | "ethioaa" => &["ethiopic/", "generic/", ""],
        "hebrew" => &["hebrew/", "generic/", ""],
        "indian" => &["indian/", "generic/", ""],
        "japanese" => &["japanese/", "generic/", ""],
        "persian" => &["persian/", "generic/", ""],
        "roc" => &["roc/", "generic/", ""],
        c if c.starts_with("islamic") => &["islamic/", "generic/", ""],
        _ => &["generic/", ""],
    }
}

struct Endpoint<'a> {
    parts: &'a [Part],
    local: Local,
}

impl Endpoint<'_> {
    fn value(&self, ty: &str) -> Option<&str> {
        self.parts
            .iter()
            .find(|part| part.0 == ty)
            .map(|part| part.1.as_str())
    }
}

pub(super) fn range_parts(
    obj: &DtfSlots,
    (x, y): (f64, f64),
    temporal_kind: Option<crate::temporal::TemporalKind>,
    px: &[Part],
    py: &[Part],
) -> Vec<RangePart> {
    let locale = obj.format_locale.as_str();
    // The calendar the endpoint parts are written in.
    let calendar = crate::intl::icu_dtf::default_calendar(locale).unwrap_or("gregory");
    let chain = cldr::chain(locale);
    let hour_cycle = obj.text(KEY_HOUR_CYCLE);
    let local = |ms: f64| {
        let secs = dtf_zone_local_secs(obj, (ms as i64).div_euclid(1000), temporal_kind);
        crate::date::timestamp_to_components(secs)
    };
    let (lx, ly) = (local(x), local(y));
    let start = Endpoint {
        parts: px,
        local: lx,
    };
    let end = Endpoint {
        parts: py,
        local: ly,
    };
    let date_differs = (lx.0, lx.1, lx.2) != (ly.0, ly.1, ly.2);
    let mut ctx = Ctx {
        locale,
        calendar,
        chain: &chain,
        forms: calendar_forms(calendar),
        hour_cycle,
        era_width: 1,
    };
    // ICU joins a date to a time interval with the Gregorian standard glue
    // whatever the calendar (`DateIntervalFormat::initializePattern`).
    let glue = INTERVALS.get(&chain, "glue/medium").unwrap_or("{1} {0}");
    let fallback_pattern = ctx
        .get("fallback")
        .unwrap_or("{0}\u{2009}\u{2013}\u{2009}{1}");
    let fallback = |a: &[Part], b: &[Part]| merge_literals(fill_fallback(fallback_pattern, a, b));
    let single = || tagged(px.iter().cloned(), "shared");

    let separator = time_zone_name_suffix(obj, x, temporal_kind).map(|(literal, _)| literal);
    let (px, py) = (
        &split_zone_literal(px, separator),
        &split_zone_literal(py, separator),
    );
    let (zx, zy) = (zone_start(px), zone_start(py));
    // An endpoint of a range without an interval pattern, with its zone.
    let endpoint = |ms, parts: &[Part], one_day: bool| {
        let mut time = icu_range_endpoint_parts(obj, ms, temporal_kind, one_day)?;
        time.extend_from_slice(&parts[zone_start(parts)..]);
        Some(time)
    };
    if px[zx..] != py[zy..] {
        // The times take the pattern of a range here too (ro `09:14:32 GMT-03:30`).
        return match (endpoint(x, px, false), endpoint(y, py, false)) {
            (Some(a), Some(b)) => fallback(&a, &b),
            _ => fallback(px, py),
        };
    }
    let zone = &px[zx..];
    let Some(skeleton) = skeleton_of(obj, locale, (lx.3, lx.4), &px[..zx]) else {
        return if px == py { single() } else { fallback(px, py) };
    };
    ctx.era_width = skeleton
        .iter()
        .find(|(c, _)| *c == 'G')
        .map_or(1, |(_, w)| *w);
    let has = |letters: &str| skeleton.iter().any(|(c, _)| letters.contains(*c));
    let (has_date, has_time) = (has("GyMdE"), has("aBhHms"));
    if px == py && !date_differs {
        return single();
    }
    // Without an interval pattern the time takes the pattern of a range.
    let ranged = |px: &[Part], py: &[Part], one_day: bool| {
        let both = has_time.then(|| Some((endpoint(x, px, one_day)?, endpoint(y, py, one_day)?)));
        both.flatten().unwrap_or_else(|| {
            let again =
                |ms| plan::parts_with(obj, ms, temporal_kind, "").filter(|_| has_date && !one_day);
            again(x)
                .zip(again(y))
                .unwrap_or_else(|| (px.to_vec(), py.to_vec()))
        })
    };
    if has_time && date_differs {
        // ICU writes the largest field that differs, down to the day, when the
        // format has no such field.
        let (largest, added) = if lx.0 != ly.0 {
            ('y', "yMd")
        } else if lx.1 != ly.1 {
            ('M', "Md")
        } else {
            ('d', "d")
        };
        let added = if has_date { added } else { "yMd" };
        // ICU does not take a month that stands alone for one.
        let month_alone = plan::of(obj, temporal_kind).is_some_and(|plan| plan.month_alone);
        let lacks = !has(&largest.to_string()) || (largest == 'M' && month_alone);
        let whole = |ms| plan::parts_with(obj, ms, temporal_kind, added);
        if lacks && let (Some(a), Some(b)) = (whole(x), whole(y)) {
            return fallback(&a, &b);
        }
    }
    if has_date && has_time {
        if date_differs {
            let (px, py) = ranged(px, py, false);
            return fallback(&px, &py);
        }
        // Component options join the two in their own way (pt `{1}, {0}`).
        let own_glue = obj
            .text(KEY_DATE_STYLE)
            .is_none()
            .then(|| crate::intl::icu_dtf::date_time_joint(locale))
            .flatten();
        let glues = [own_glue.as_deref().unwrap_or(glue), glue];
        let Some((date, time_at)) = split_date_time(&px[..zx], &py[..zy], glues) else {
            return fallback(px, py);
        };
        let time_skeleton: Vec<_> = skeleton
            .iter()
            .copied()
            .filter(|(c, _)| "aBhHms".contains(*c))
            .collect();
        let time = interval(
            &ctx,
            &time_skeleton,
            &Endpoint {
                parts: &px[time_at..zx],
                local: lx,
            },
            &Endpoint {
                parts: &py[time_at..zy],
                local: ly,
            },
        );
        let date = date_portion(obj, &ctx, &skeleton, &date, lx, time.is_some()).unwrap_or(date);
        let time = time
            .map(|mut time| {
                append_tagged(&mut time, zone, "shared");
                time
            })
            .unwrap_or_else(|| {
                let (px, py) = ranged(px, py, true);
                let time = |parts: &[Part]| parts.iter().position(is_time).unwrap_or(0);
                fill_fallback(fallback_pattern, &px[time(&px)..], &py[time(&py)..])
            });
        return merge_literals(fill_glue(glue, &date, time));
    }
    if has_time && date_differs {
        let with_date = |end: &Endpoint, all: &[Part]| {
            let (y, m, d, ..) = end.local;
            let date = icu_component_parts(
                locale,
                (y, m, d),
                (0, 0, 0),
                [Some("numeric"), Some("numeric"), Some("numeric"), None],
                [None; 3],
                None,
                None,
            )?;
            let glued = fill_glue(glue, &date, tagged(all.iter().cloned(), "shared"));
            Some(
                glued
                    .into_iter()
                    .map(|(ty, v, _)| (ty, v))
                    .collect::<Vec<_>>(),
            )
        };
        let (px, py) = ranged(px, py, false);
        return match (with_date(&start, &px), with_date(&end, &py)) {
            (Some(a), Some(b)) => fallback(&a, &b),
            _ => fallback(&px, &py),
        };
    }
    let core = (
        Endpoint {
            parts: &px[..zx],
            local: lx,
        },
        Endpoint {
            parts: &py[..zy],
            local: ly,
        },
    );
    // CLDR has no interval pattern for the names that stand alone.
    let alone = plan::of(obj, temporal_kind).is_some_and(|plan| plan.alone);
    let found = (!alone).then(|| interval(&ctx, &skeleton, &core.0, &core.1));
    match found.flatten() {
        Some(mut out) => {
            append_tagged(&mut out, zone, "shared");
            merge_literals(out)
        }
        None if px == py => single(),
        None => {
            let (px, py) = ranged(px, py, false);
            fallback(&px, &py)
        }
    }
}

fn is_time(part: &Part) -> bool {
    matches!(part.0, "hour" | "minute" | "second" | "dayPeriod")
}

/// `parts` with a zone literal that also carries the pattern's trailing text
/// (`literal= Uhr ;timeZoneName=UTC`) split back into that text and the zone's
/// own `separator`, so the interval pattern's `Uhr` is not written twice.
fn split_zone_literal(parts: &[Part], separator: Option<&str>) -> Vec<Part> {
    let mut out = parts.to_vec();
    if let (Some(sep), [.., (lit, text), (zone, _)]) = (separator, parts)
        && *lit == "literal"
        && *zone == "timeZoneName"
        && text.len() > sep.len()
        && let Some(head) = text.strip_suffix(sep)
    {
        let at = out.len() - 2;
        out.splice(
            at..=at,
            [("literal", head.to_string()), ("literal", sep.to_string())],
        );
    }
    out
}

/// The date of a same-day date-time range: ICU formats it alone with the best
/// pattern of its skeleton (zh `y年M月d日` becomes `y/M/d`), else the date
/// style's own date. `None` keeps the date the single format wrote. Beside an
/// interval pattern (`joined`) a date of digits keeps its widths (de `05.03.`),
/// beside two whole times it loses them (`5.3.`).
fn date_portion(
    obj: &DtfSlots,
    ctx: &Ctx,
    skeleton: &[(char, usize)],
    parts: &[Part],
    (year, month, day, ..): Local,
    joined: bool,
) -> Option<Vec<Part>> {
    let asked = [KEY_YEAR, KEY_MONTH, KEY_DAY].map(|key| obj.text(key));
    let of_digits = skeleton
        .iter()
        .all(|(c, w)| !"GE".contains(*c) && (*c != 'M' || *w < 3))
        && asked.iter().any(|option| option.is_some());
    if of_digits {
        let [y, m, d] = [0, 1, 2].map(|at: usize| asked[at]);
        // ICU leaves a month alone as it is.
        let month_alone = y.is_none() && d.is_none();
        if !joined && !month_alone {
            let one = |option: Option<&str>| option.map(|_| "numeric");
            let options = [y, one(m), one(d), None];
            let date = (year, month, day);
            return icu_component_parts(
                ctx.locale,
                date,
                (0, 0, 0),
                options,
                [None; 3],
                None,
                None,
            );
        }
        if [y, m, d].contains(&None) || y == Some("2-digit") || m != d {
            let date = (year, month as u8, day as u8);
            return crate::intl::icu_dtf::format_ranged_date_parts(ctx.locale, date, [y, m, d]);
        }
    }
    let width = |c: char| skeleton.iter().find(|(d, _)| *d == c).map(|(_, w)| *w);
    let text = |w: usize| match w {
        4 => "long",
        5 => "narrow",
        _ => "short",
    };
    let options = [
        width('y').map(|w| if w == 2 { "2-digit" } else { "numeric" }),
        width('M').map(|w| if w >= 3 { text(w) } else { "numeric" }),
        width('d').map(|_| "numeric"),
        width('E').map(|w| text(w.max(3))),
    ];
    // A zero-padded field (de `01.01.1970`) is beyond the component formats.
    let padded = parts.iter().any(|(ty, value)| {
        matches!(*ty, "month" | "day")
            && digit_values(value).is_some_and(|d| d.len() == 2 && d[0] == 0)
    });
    if width('G').is_none()
        && !padded
        && let Some(parts) = icu_component_parts(
            ctx.locale,
            (year, month, day),
            (0, 0, 0),
            options,
            [None; 3],
            None,
            None,
        )
    {
        return Some(parts);
    }
    let date_style = obj.text(KEY_DATE_STYLE)?;
    icu_style_parts(
        true,
        ctx.locale,
        CivilTime {
            year,
            month,
            day,
            hour: 0,
            minute: 0,
            second: 0,
        },
        StyleOptions {
            date_style: Some(date_style),
            time_style: None,
            hour_cycle: None,
            hour12: None,
        },
    )
}

/// Index of a trailing `literal` + `timeZoneName` pair, else `parts.len()`.
fn zone_start(parts: &[Part]) -> usize {
    match parts {
        [.., (lit, _), (zone, _)] if *lit == "literal" && *zone == "timeZoneName" => {
            parts.len() - 2
        }
        _ => parts.len(),
    }
}

/// The ICU-normalized skeleton of the formatted fields: numeric month, day and
/// time fields have width 1, a short weekday is `E`, and the year keeps a
/// two-digit width. `None` for a field CLDR intervals do not cover.
fn skeleton_of(
    obj: &DtfSlots,
    locale: &str,
    (hour, minute): (u32, u32),
    parts: &[Part],
) -> Option<Vec<(char, usize)>> {
    let date_style = obj.text(KEY_DATE_STYLE);
    let long_style = matches!(date_style, Some("long" | "full"));
    let text_width = |key: &str, fallback: usize| match obj.text(key) {
        Some("long") => 4,
        Some("narrow") => 5,
        Some("short") => 3,
        _ => fallback,
    };
    let has_period = parts.iter().any(|part| part.0 == "dayPeriod");
    let mut out = Vec::new();
    for (ty, value) in parts {
        let field = match *ty {
            "literal" => continue,
            "era" => ('G', text_width(KEY_ERA, 1)),
            "year" => (
                'y',
                if digit_values(value).is_some_and(|d| d.len() == 2) {
                    2
                } else {
                    1
                },
            ),
            "month" if digit_values(value).is_some() => ('M', 1),
            "month" => ('M', text_width(KEY_MONTH, if long_style { 4 } else { 3 })),
            "day" => ('d', 1),
            "weekday" => {
                let width = text_width(KEY_WEEKDAY, if date_style == Some("full") { 4 } else { 1 });
                ('E', if width == 3 { 1 } else { width })
            }
            // A timeStyle's own `B` (zh-TW `Bh:mm`) keys the flexible-period
            // intervals; component options keep the `h` intervals.
            "dayPeriod"
                if obj.text(KEY_DAY_PERIOD).is_some()
                    || obj.text(KEY_TIME_STYLE).is_some()
                        && crate::intl::icu_dtf::am_pm_name(locale, hour as u8, minute as u8)
                            .is_some_and(|am_pm| am_pm != *value) =>
            {
                ('B', 1)
            }
            // CLDR interval skeletons leave `a` implied by `h`.
            "dayPeriod" => continue,
            "hour" => (if has_period { 'h' } else { 'H' }, 1),
            "minute" => ('m', 1),
            "second" => ('s', 1),
            _ => return None,
        };
        if !out.iter().any(|(c, _)| *c == field.0) {
            out.push(field);
        }
    }
    Some(out)
}

/// Split matching date-and-time endpoints into the shared date parts (with the
/// part of the joining literal that belongs to the date, as in Korean
/// `1970. 1. 1. 오전`) and the index where the time parts start. The time must
/// follow the date, as the `{1}…{0}` glue writes it.
fn split_date_time(px: &[Part], py: &[Part], glues: [&str; 2]) -> Option<(Vec<Part>, usize)> {
    let types = |parts: &[Part]| parts.iter().map(|part| part.0).collect::<Vec<_>>();
    if types(px) != types(py) {
        return None;
    }
    let time_at = px.iter().position(is_time)?;
    let last_date = px[..time_at].iter().rposition(|part| part.0 != "literal")?;
    if px[time_at..]
        .iter()
        .any(|part| part.0 != "literal" && !is_time(part))
    {
        return None;
    }
    let joiner: String = px[last_date + 1..time_at]
        .iter()
        .map(|part| part.1.as_str())
        .collect();
    // Both must write the time last (eu `{1} ({0})` does not).
    let mut middles = [""; 2];
    for (middle, glue) in middles.iter_mut().zip(glues) {
        *middle = glue.strip_prefix("{1}")?.strip_suffix("{0}")?;
    }
    let own = middles
        .iter()
        .filter_map(|middle| joiner.strip_suffix(middle))
        .min_by_key(|own| own.len());
    let mut date = px[..=last_date].to_vec();
    if let Some(own) = own.filter(|own| !own.is_empty()) {
        date.push(("literal", own.to_string()));
    }
    Some((date, time_at))
}

/// The CLDR interval of `start`..`end` over `skeleton`, or `None` when no
/// interval pattern covers the skeleton and its greatest difference. A date
/// skeleton without the differing year or month borrows the pattern of the
/// skeleton with it (ICU's extended skeleton: `Md` across years reads `yMd`).
fn interval(
    ctx: &Ctx,
    skeleton: &[(char, usize)],
    start: &Endpoint,
    end: &Endpoint,
) -> Option<Vec<RangePart>> {
    let key = greatest_difference(skeleton, start, end)?;
    let lookup = |skeleton: &[(char, usize)]| {
        let (candidate, items) = best_candidate(ctx, skeleton)?;
        let mut previous = None;
        let pattern = items.split(RS).find_map(|item| {
            let (field, pattern) = match item.split_once(US) {
                Some((field, pattern)) => (field, pattern),
                None => (item, previous?),
            };
            previous = Some(pattern);
            (field.chars().eq([key])).then_some(pattern)
        })?;
        // Where the locale's hour intervals write the flexible period (zh-Hant
        // `Bh:mm至h:mm`), ICU writes each `a` as `B` too (ICU-20383).
        let pattern = if items.split(RS).any(|item| has_unquoted(item, 'B')) {
            std::borrow::Cow::Owned(replace_unquoted(pattern, 'a', 'B'))
        } else {
            std::borrow::Cow::Borrowed(pattern)
        };
        Some((candidate, pattern))
    };
    let mut extended = skeleton.to_vec();
    let (candidate, pattern) = if skeleton.iter().any(|(c, _)| *c == key) || key == 'a' {
        lookup(skeleton)?
    } else {
        extended.insert(0, (key, 1));
        if key == 'y' && !extended.iter().any(|(c, _)| *c == 'M') {
            return None;
        }
        lookup(&extended)?
    };
    let skeleton = &extended[..];
    let mut tokens = tokenize(&pattern);
    adjust_widths(&mut tokens, &candidate, skeleton);
    apply_hour_cycle(&mut tokens, ctx.hour_cycle);
    let split = first_repeat(&tokens)?;
    let (first, second) = tokens.split_at(split);
    let common: Vec<char> = first
        .iter()
        .filter_map(Token::letter)
        .filter(|c| {
            second
                .iter()
                .filter_map(Token::letter)
                .any(|d| same_field(*c, d))
        })
        .collect();
    let mut out = Vec::new();
    render_half(ctx, &mut out, first, &common, start, "startRange")?;
    render_half(ctx, &mut out, second, &common, end, "endRange")?;
    Some(out)
}

/// Whether `pattern` has `letter` outside quotes.
fn has_unquoted(pattern: &str, letter: char) -> bool {
    let mut quoted = false;
    pattern.chars().any(|ch| {
        if ch == '\'' {
            quoted = !quoted;
        }
        !quoted && ch == letter
    })
}

/// `pattern` with each unquoted `from` written as `to`.
fn replace_unquoted(pattern: &str, from: char, to: char) -> String {
    let mut quoted = false;
    pattern
        .chars()
        .map(|ch| {
            if ch == '\'' {
                quoted = !quoted;
            }
            if !quoted && ch == from { to } else { ch }
        })
        .collect()
}

/// The skeleton letter whose interval pattern applies: the largest field that
/// differs between the endpoints, `None` when it is not formatted.
fn greatest_difference(
    skeleton: &[(char, usize)],
    start: &Endpoint,
    end: &Endpoint,
) -> Option<char> {
    let has = |c: char| skeleton.iter().any(|(d, _)| *d == c);
    let shown = |ty: &str| start.value(ty) != end.value(ty);
    let (a, b) = (start.local, end.local);
    let hour_letter = if has('h') { 'h' } else { 'H' };
    let checks = [
        ('G', has('G') && shown("era")),
        ('y', if has('y') { shown("year") } else { a.0 != b.0 }),
        ('M', if has('M') { shown("month") } else { a.1 != b.1 }),
        ('d', if has('d') { shown("day") } else { a.2 != b.2 }),
        ('B', has('B') && shown("dayPeriod")),
        (if has('h') { 'a' } else { 'H' }, (a.3 < 12) != (b.3 < 12)),
        (hour_letter, a.3 != b.3),
        ('m', a.4 != b.4),
    ];
    let (letter, _) = checks.into_iter().find(|(_, differs)| *differs)?;
    // An absent year or month is borrowed from a wider skeleton; an absent
    // smaller field means the difference is not formatted.
    let below_shown = |letter| match letter {
        'y' => has('M') || has('d'),
        'M' => has('d'),
        _ => false,
    };
    (has(letter) || letter == 'a' || below_shown(letter)).then_some(letter)
}

/// The fields of a skeleton with their widths, and its pattern.
type Candidate = (Vec<(char, usize)>, &'static str);

/// The interval skeleton with the same fields as `skeleton` and the smallest
/// width distance, from the most specific locale that defines one.
fn best_candidate(ctx: &Ctx, skeleton: &[(char, usize)]) -> Option<Candidate> {
    let mut best: Option<(usize, Candidate)> = None;
    // Gregorian skeletons the calendar does not define are no candidates.
    let absent = ctx.get("absent").unwrap_or("-");
    let mut seen: Vec<&str> = absent.split(RS).collect();
    for form in ctx.forms {
        for locale in ctx.chain {
            for (key, value) in INTERVALS.entries(locale) {
                let Some(key) = key.strip_prefix(form) else {
                    continue;
                };
                if key.contains('/') || matches!(key, "fallback" | "absent") || seen.contains(&key)
                {
                    continue;
                }
                seen.push(key);
                let candidate = parse_skeleton(key);
                if candidate.len() != skeleton.len() {
                    continue;
                }
                let mut distance = 0;
                for (c, width) in skeleton {
                    let Some((_, cw)) = candidate.iter().find(|(d, _)| d == c) else {
                        distance = usize::MAX;
                        break;
                    };
                    if *c == 'M' && (*width >= 3) != (*cw >= 3) {
                        distance += 0x100;
                    }
                    distance += width.abs_diff(*cw);
                }
                if distance != usize::MAX && best.as_ref().is_none_or(|(d, ..)| distance < *d) {
                    best = Some((distance, (candidate, value)));
                }
            }
        }
    }
    best.map(|(_, found)| found)
}

fn parse_skeleton(key: &str) -> Vec<(char, usize)> {
    let mut out: Vec<(char, usize)> = Vec::new();
    for c in key.chars() {
        let c = if c == 'L' { 'M' } else { c };
        match out.last_mut() {
            Some((d, n)) if *d == c => *n += 1,
            _ => out.push((c, 1)),
        }
    }
    out
}

#[derive(Clone, PartialEq, Debug)]
enum Token {
    Field(char, usize),
    Literal(String),
}

impl Token {
    fn letter(&self) -> Option<char> {
        match self {
            Token::Field(c, _) => Some(*c),
            Token::Literal(_) => None,
        }
    }
}

fn tokenize(pattern: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut literal = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                literal.push('\'');
                continue;
            }
            while let Some(q) = chars.next() {
                if q == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                        literal.push('\'');
                        continue;
                    }
                    break;
                }
                literal.push(q);
            }
        } else if c.is_ascii_alphabetic() {
            if !literal.is_empty() {
                out.push(Token::Literal(std::mem::take(&mut literal)));
            }
            let mut count = 1;
            while chars.peek() == Some(&c) {
                chars.next();
                count += 1;
            }
            out.push(Token::Field(c, count));
        } else {
            // ICU's narrow and no-break spaces print as the space Perry's
            // single-date formats use.
            literal.push(if matches!(c, '\u{202f}' | '\u{a0}') {
                ' '
            } else {
                c
            });
        }
    }
    if !literal.is_empty() {
        out.push(Token::Literal(literal));
    }
    out
}

/// ICU `adjustFieldWidth`: a pattern field written at the candidate
/// skeleton's width takes the requested, longer width of the same kind.
fn adjust_widths(tokens: &mut [Token], candidate: &[(char, usize)], skeleton: &[(char, usize)]) {
    for token in tokens {
        let Token::Field(c, count) = token else {
            continue;
        };
        let key = match *c {
            'L' => 'M',
            'c' => 'E',
            other => other,
        };
        let (Some((_, cw)), Some((_, want))) = (
            candidate.iter().find(|(d, _)| *d == key),
            skeleton.iter().find(|(d, _)| *d == key),
        ) else {
            continue;
        };
        let text = |n: usize| key != 'M' || n >= 3;
        if *count == *cw && *want > *cw && text(*cw) == text(*want) {
            *count = *want;
        }
    }
}

/// `hourCycle: "h11"` and `"h24"` turn the pattern's `h` into `K` and its `H`
/// into `k`; ICU leaves a locale's `K` under `"h12"` (ja `午前0時`).
fn apply_hour_cycle(tokens: &mut [Token], hour_cycle: Option<&str>) {
    for token in tokens {
        if let Token::Field(c, _) = token {
            *c = match (*c, hour_cycle) {
                ('h', Some("h11")) => 'K',
                ('H', Some("h24")) => 'k',
                (other, _) => other,
            };
        }
    }
}

fn same_field(a: char, b: char) -> bool {
    let class = |c: char| match c {
        'L' => 'M',
        'c' | 'e' => 'E',
        'H' | 'K' | 'k' => 'h',
        other => other,
    };
    class(a) == class(b)
}

/// Index of the first field that repeats a field before it: where the end
/// date's half of the pattern begins.
fn first_repeat(tokens: &[Token]) -> Option<usize> {
    let mut seen = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if let Token::Field(c, _) = token {
            if seen.iter().any(|d| same_field(*c, *d)) {
                return Some(i);
            }
            seen.push(*c);
        }
    }
    None
}

/// Render one half of a pattern: the span from the first to the last field
/// the halves share takes `source`; what lies outside it is shared.
fn render_half(
    ctx: &Ctx,
    out: &mut Vec<RangePart>,
    half: &[Token],
    common: &[char],
    end: &Endpoint,
    source: &'static str,
) -> Option<()> {
    let in_common = |t: &Token| {
        t.letter()
            .is_some_and(|c| common.iter().any(|d| same_field(c, *d)))
    };
    let first = half.iter().position(in_common);
    let last = half.iter().rposition(in_common);
    for (i, token) in half.iter().enumerate() {
        let tag = match (first, last) {
            (Some(f), Some(l)) if (f..=l).contains(&i) => source,
            _ => "shared",
        };
        let part = match token {
            Token::Literal(text) => ("literal", text.clone()),
            Token::Field(c, count) => render_field(ctx, *c, *count, end)?,
        };
        out.push((part.0, part.1, tag));
    }
    Some(())
}

fn render_field(ctx: &Ctx, letter: char, count: usize, end: &Endpoint) -> Option<Part> {
    let (year, month, day, hour, minute, second) = end.local;
    // A field the single format did not write (the year an extended skeleton
    // adds) is a Gregorian number in the digits of the fields it did write.
    let zero = || {
        let gregorian = calendar_forms(ctx.calendar) == [""];
        let shown = end.parts.iter().find_map(|(_, v)| zero_and_digits(v));
        gregorian.then(|| shown.map_or(0x30, |(zero, _)| zero))
    };
    let numeric = |ty: &'static str, value: Option<u32>, own: Option<u32>| -> Option<Part> {
        let Some(shown) = end.value(ty) else {
            return Some((ty, pad(own?, count, zero()?)));
        };
        let (zero, digits) = zero_and_digits(shown)?;
        let n = match value {
            Some(n) => n,
            None => digits.iter().fold(0u32, |acc, d| acc * 10 + d),
        };
        Some((ty, pad(n, count, zero)))
    };
    let text = |ty: &'static str| end.value(ty).map(|v| (ty, v.to_string()));
    let category = |n: usize| n.clamp(3, 5);
    match letter {
        'G' if category(count) != category(ctx.era_width) => {
            let date = (year, month as u8, day as u8);
            crate::intl::icu_dtf::era_name(ctx.locale, ctx.calendar, date, count)
                .map(|name| ("era", name))
        }
        'G' => text("era"),
        'y' if count == 2 => {
            let shown = end.value("year")?;
            let (zero, digits) = zero_and_digits(shown)?;
            Some((
                "year",
                pad(digits.iter().fold(0, |acc, d| acc * 10 + d) % 100, 2, zero),
            ))
        }
        'y' => text("year").or_else(|| Some(("year", pad(year as u32, 1, zero()?)))),
        'M' | 'L' if count >= 3 => end
            .value("month")
            .filter(|v| digit_values(v).is_none())
            .map(|v| ("month", v.to_string())),
        'M' | 'L' => match end.value("month") {
            // The single format wrote its name (cs `17. května`, `17.–19. 5.`).
            Some(shown) if digit_values(shown).is_none() => {
                Some(("month", pad(month, count, zero()?)))
            }
            _ => numeric("month", None, Some(month)),
        },
        'd' => numeric("day", None, Some(day)),
        'E' | 'c' => text("weekday"),
        // The single format of a component time writes `a` (zh-TW `上午`);
        // an interval pattern's `B` is the flexible period (`凌晨`). A long or
        // narrow `B` comes from a `dayPeriod` option the endpoint already wrote.
        'B' if count < 4 => {
            crate::intl::icu_dtf::flexible_day_period_name(ctx.locale, hour as u8, minute as u8)
                .map(|name| ("dayPeriod", name))
                .or_else(|| text("dayPeriod"))
        }
        'a' | 'b' | 'B' => text("dayPeriod"),
        'h' => numeric("hour", Some((hour + 11) % 12 + 1), None),
        'K' => numeric("hour", Some(hour % 12), None),
        'H' => numeric("hour", Some(hour), None),
        'k' => numeric("hour", Some(if hour == 0 { 24 } else { hour }), None),
        'm' => numeric("minute", Some(minute), None),
        's' => numeric("second", Some(second), None),
        _ => None,
    }
}

/// Decimal zero digits of the numbering systems Intl formats with.
const ZEROS: [u32; 20] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xe50, 0xed0, 0xf20, 0x1040, 0x17e0, 0x1810, 0xff10,
];

fn digit_values(value: &str) -> Option<Vec<u32>> {
    zero_and_digits(value).map(|(_, digits)| digits)
}

/// The zero digit and digit values of an all-digit `value`.
fn zero_and_digits(value: &str) -> Option<(u32, Vec<u32>)> {
    let first = value.chars().next()? as u32;
    let zero = *ZEROS.iter().find(|z| (**z..*z + 10).contains(&first))?;
    let digits = value
        .chars()
        .map(|c| (c as u32).checked_sub(zero).filter(|d| *d < 10))
        .collect::<Option<Vec<_>>>()?;
    Some((zero, digits))
}

fn pad(n: u32, width: usize, zero: u32) -> String {
    format!("{n:0width$}")
        .chars()
        .map(|c| char::from_u32(zero + c.to_digit(10).unwrap()).unwrap())
        .collect()
}

/// `{0}`/`{1}` of an `intervalFormatFallback` pattern filled with the whole
/// endpoints, its literal text shared.
fn fill_fallback(pattern: &str, start: &[Part], end: &[Part]) -> Vec<RangePart> {
    let mut out = Vec::new();
    for (i, piece) in pattern.split('{').enumerate() {
        let rest = match (i, piece.as_bytes()) {
            (0, _) => piece,
            (_, [b'0', b'}', ..]) => {
                append_tagged(&mut out, start, "startRange");
                &piece[2..]
            }
            (_, [b'1', b'}', ..]) => {
                append_tagged(&mut out, end, "endRange");
                &piece[2..]
            }
            _ => piece,
        };
        if !rest.is_empty() {
            out.push(("literal", rest.to_string(), "shared"));
        }
    }
    out
}

/// A `dateTimeFormats` glue with `{1}` the shared date and `{0}` the time.
fn fill_glue(glue: &str, date: &[Part], time: Vec<RangePart>) -> Vec<RangePart> {
    let mut out = Vec::new();
    let mut time = Some(time);
    for (i, piece) in glue.split('{').enumerate() {
        let rest = match (i, piece.as_bytes()) {
            (0, _) => piece,
            (_, [b'1', b'}', ..]) => {
                append_tagged(&mut out, date, "shared");
                &piece[2..]
            }
            (_, [b'0', b'}', ..]) => {
                out.extend(time.take().unwrap_or_default());
                &piece[2..]
            }
            _ => piece,
        };
        if !rest.is_empty() {
            out.push(("literal", rest.to_string(), "shared"));
        }
    }
    out
}

/// Join adjacent literals of one source, as ICU writes a pattern's literal run.
fn merge_literals(parts: Vec<RangePart>) -> Vec<RangePart> {
    let mut out: Vec<RangePart> = Vec::with_capacity(parts.len());
    for part in parts {
        match out.last_mut() {
            Some(last) if last.0 == "literal" && part.0 == "literal" && last.2 == part.2 => {
                last.1.push_str(&part.1);
            }
            _ => out.push(part),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_reads_quotes_and_splits_at_the_first_repeat() {
        let tokens = tokenize("HH:mm–HH:mm 'Uhr' ''");
        assert_eq!(tokens.last(), Some(&Token::Literal(" Uhr '".to_string())));
        assert_eq!(first_repeat(&tokens), Some(4));
        assert_eq!(first_repeat(&tokenize("aK時mm分～K時mm分")), Some(5));
    }

    #[test]
    fn numerals_keep_their_digit_set() {
        assert_eq!(zero_and_digits("۱۰"), Some((0x6f0, vec![1, 0])));
        assert_eq!(pad(1, 2, 0x6f0), "۰۱");
        assert_eq!(zero_and_digits("Jan"), None);
    }
}
