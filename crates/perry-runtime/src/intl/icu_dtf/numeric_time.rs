//! Component formats with time fields, and the numeric date with an era, on
//! the locale's CLDR data in every `intl-datetime` build: the locale's field
//! order, separators, date-time glue and hour cycle (`5.1.2026, 14:07`,
//! `2026/1/5 14:07`), with the era inside the date (`1/5/2026 AD, 2:07 PM`).
//! The date run is either absent or a numeric Y/M/D (`numeric` or `2-digit`
//! month and day); other date fields keep the caller's formatter.

use super::*;
use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
use writeable::TryWriteable;

/// A component request with an hour field, or a numeric Y/M/D date with an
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
}

/// Format `req` as typed parts, or `None` when ICU4X cannot express it.
pub(crate) fn format_numeric_time_parts(
    req: &NumericTimeReq,
) -> Option<Vec<(&'static str, String)>> {
    let (h, mi, s) = (req.hour_style, req.minute_style, req.second_style);
    if (h.is_none() && (mi.is_some() || s.is_some())) || (s.is_some() && mi.is_none()) {
        return None;
    }
    if h.is_none() && !(req.numeric_date == Some("numeric") && req.era_style.is_some()) {
        return None;
    }
    if let (Some(style), None, Some(_)) = (req.numeric_date, req.era_style, h) {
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
    let loc: Locale = req.locale.parse().ok()?;
    let mut prefs: DateTimeFormatterPreferences = (&loc).into();
    let mut builder = FieldSetBuilder::default();
    let mut hour_width = None;
    if let Some(h) = h {
        prefs.hour_cycle = Some(icu_hour_cycle(req.hour_cycle));
        builder.time_precision = Some(if s.is_some() {
            TimePrecision::Second
        } else if mi.is_some() {
            TimePrecision::Minute
        } else {
            TimePrecision::Hour
        });
        // A `2-digit` hour is two digits in every locale and clock. A
        // `numeric` hour beside a `2-digit` field makes ICU4C's skeleton match
        // inexact, so it takes one digit, but only within the locale's own
        // clock family.
        let twelve = |hc: &str| matches!(hc, "h11" | "h12");
        let own_family = default_hour_cycle(req.locale).map(twelve) == Some(twelve(req.hour_cycle));
        if h == "2-digit" {
            hour_width = Some(2);
        } else if own_family && [mi, s].contains(&Some("2-digit")) {
            hour_width = Some(1);
        }
    }
    if req.numeric_date.is_some() {
        builder.date_fields = Some(DateFields::YMD);
        builder.length = Some(Length::Short);
        if req.era_style.is_some() {
            builder.year_style = Some(YearStyle::WithEra);
        }
    }

    let date = Date::try_new_iso(req.year, req.month, req.day).ok()?;
    let time = Time::try_new(req.hour, req.minute, req.second, 0).ok()?;
    let formatter =
        DateTimeFormatter::try_new(prefs, builder.build_composite_datetime().ok()?).ok()?;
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
    if rewritten {
        use icu_calendar::Gregorian;
        let pattern: DateTimePattern = pattern.parse().ok()?;
        let mut names: FixedCalendarDateTimeNames<Gregorian> =
            FixedCalendarDateTimeNames::try_new(prefs).ok()?;
        let input = DateTime {
            date: Date::try_new_gregorian(req.year, req.month, req.day).ok()?,
            time,
        };
        names
            .include_for_pattern(&pattern)
            .ok()?
            .format(&input)
            .try_write_to_parts(&mut sink)
            .ok()?
            .ok()?;
    } else {
        formatted.write_to_parts(&mut sink).ok()?;
    }
    let mut parts = sink.parts;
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
    Some(parts)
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

/// `date` and `time` joined by the locale's short CLDR dateTimeFormat.
fn glue_short(
    locale: &str,
    date: Vec<(&'static str, String)>,
    time: Vec<(&'static str, String)>,
) -> Option<Vec<(&'static str, String)>> {
    let id: Locale = locale.parse().ok()?;
    let chain = crate::intl::cldr::chain(&id.id.to_string());
    let mut rest = crate::intl::cldr::INTERVALS.get(&chain, "glue/short")?;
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
