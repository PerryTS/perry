//! Component formats with time fields, and the numeric date with an era, on
//! the locale's CLDR data in every `intl-datetime` build: the locale's field
//! order, separators, date-time glue and hour cycle (`5.1.2026, 14:07`,
//! `2026/1/5 14:07`), with the era inside the date (`1/5/2026 AD, 2:07 PM`).
//! The date run is either absent or the ECMA-402 default numeric Y/M/D; other
//! date fields keep the caller's formatter.

use super::*;
use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
use writeable::TryWriteable;

/// A component request with an hour field, or a numeric Y/M/D date with an
/// era. Field values are wall-clock in the format's zone.
pub(crate) struct NumericTimeReq<'a> {
    pub locale: &'a str,
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// `year`, `month` and `day` are all `numeric` (no other date field).
    pub numeric_date: bool,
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
    if h.is_none() && !(req.numeric_date && req.era_style.is_some()) {
        return None;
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
        // As in `compose::format_parts`: a `2-digit` field makes ICU4C's
        // skeleton match inexact, so the hour takes the requested width, but
        // only within the locale's own clock family.
        let twelve = |hc: &str| matches!(hc, "h11" | "h12");
        let own_family = default_hour_cycle(req.locale).map(twelve) == Some(twelve(req.hour_cycle));
        if own_family && [Some(h), mi, s].contains(&Some("2-digit")) {
            hour_width = Some(if h == "2-digit" { 2 } else { 1 });
        }
    }
    if req.numeric_date {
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
    match req.era_style {
        // ICU4X's semantic era is the abbreviated name (`GGG`); the long and
        // narrow names take the same pattern with a wider or narrower field.
        Some(style @ ("long" | "narrow")) => {
            use icu_calendar::Gregorian;
            let width = if style == "long" { "GGGG" } else { "GGGGG" };
            let pattern: DateTimePattern = formatted
                .pattern()
                .to_string()
                .replace("GGG", width)
                .parse()
                .ok()?;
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
        }
        _ => formatted.write_to_parts(&mut sink).ok()?,
    }
    let mut parts = sink.parts;

    if req.numeric_date && req.era_style.is_none() {
        // CLDR's classical `yMd` for the date run, as `compose::format_parts`.
        let first = parts.iter().position(|(k, _)| is_date_part(k))?;
        let last = parts.iter().rposition(|(k, _)| is_date_part(k))?;
        let numeric = format_default_numeric_parts(&CompReq {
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
            month_style: Some("numeric"),
            day_style: Some("numeric"),
            weekday_style: None,
            has_hour: false,
            has_minute: false,
            has_second: false,
            hour_cycle: None,
            hour12: None,
        })?;
        parts.splice(first..=last, numeric);
    }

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
