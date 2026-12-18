//! Locale-driven `Intl.DateTimeFormat` composition on ICU4X: the locale's
//! default hour cycle, hour12/hourCycle resolution, localized time-zone names,
//! and formatting of style- and component-based requests (including a
//! `timeZoneName` field and long/full time styles) as typed parts.
//!
//! The rules mirror V8 on ICU4C, which T3's Electron runs:
//! - The default hour cycle is the hour symbol of the locale's own time
//!   pattern (`en-US` h, `en-DE`/`de`/`ja` H, `ko` h …), not a fixed table.
//! - `hour12: true` keeps a 12-hour default and otherwise picks `h11` for
//!   Japanese and `h12` elsewhere; `hour12: false` keeps a 24-hour default and
//!   otherwise picks `h23` (V8's DefaultHourCycle12/24).
//! - Component requests: ICU's pattern generator keeps the matched pattern's
//!   hour width only for an exact skeleton match; any `2-digit` time field
//!   makes the match inexact and the hour takes the requested width
//!   (`{hour: "numeric", minute: "2-digit"}` is `0:07` in German, while
//!   `{hour: "numeric", minute: "numeric"}` stays `00:07`).
//! - A zone with no time field joins the date with the locale's date-time glue
//!   (`10/25/2026, EDT`), as ICU's skeleton split does.

use super::*;
use icu_datetime::fieldsets::builder::ZoneStyle;
use icu_datetime::input::ZonedDateTime;
use icu_datetime::NoCalendarFormatter;
use icu_time::zone::{UtcOffset, ZoneNameTimestamp};
use icu_time::{TimeZone, TimeZoneInfo};

fn is_utc_zone(id: &str) -> bool {
    matches!(
        id,
        "UTC" | "Etc/UTC" | "Etc/GMT" | "GMT" | "Etc/UCT" | "UCT" | "Etc/Universal" | "Etc/Zulu"
    )
}

/// The zone at instant `utc_secs`, with its offset there, as ICU4X input.
/// Offset identifiers (`+05:30`) have no name and format as a GMT offset.
fn zone_info(id: &str, utc_secs: i64) -> TimeZoneInfo<icu_time::zone::models::AtTime> {
    let offset_secs = crate::date::zone_offset_seconds(id, utc_secs);
    let zone = if matches!(id.as_bytes().first(), Some(b'+') | Some(b'-')) {
        TimeZone::UNKNOWN
    } else {
        TimeZone::from_iana_id(id)
    };
    zone.with_offset(UtcOffset::try_from_seconds(offset_secs as i32).ok())
        .with_zone_name_timestamp(ZoneNameTimestamp::from_epoch_seconds(utc_secs))
}

fn format_zone(
    prefs: DateTimeFormatterPreferences,
    style: ZoneStyle,
    info: TimeZoneInfo<icu_time::zone::models::AtTime>,
) -> Option<String> {
    let mut builder = FieldSetBuilder::default();
    builder.zone_style = Some(style);
    let formatter = NoCalendarFormatter::try_new(prefs, builder.build_zone().ok()?).ok()?;
    Some(formatter.format(&info).to_string())
}

/// The ICU4X zone style that renders a `timeZoneName` option the way ICU4C
/// (V8) does for zone `id` at `utc_secs`.
fn zone_style(
    style: &str,
    id: &str,
    utc_secs: i64,
    prefs: DateTimeFormatterPreferences,
) -> Option<ZoneStyle> {
    // ICU4C has no generic (metazone) name for UTC: its generic forms fall
    // back to the localized GMT format, which V8 reports (`GMT+0`).
    let utc = is_utc_zone(id);
    let generic = match style {
        "short" => return Some(ZoneStyle::SpecificShort),
        "long" => return Some(ZoneStyle::SpecificLong),
        "shortOffset" => return Some(ZoneStyle::LocalizedOffsetShort),
        "longOffset" => return Some(ZoneStyle::LocalizedOffsetLong),
        "shortGeneric" if utc => return Some(ZoneStyle::LocalizedOffsetShort),
        "longGeneric" if utc => return Some(ZoneStyle::LocalizedOffsetLong),
        "shortGeneric" => (
            ZoneStyle::GenericShort,
            ZoneStyle::SpecificShort,
            ZoneStyle::LocalizedOffsetShort,
        ),
        "longGeneric" => (
            ZoneStyle::GenericLong,
            ZoneStyle::SpecificLong,
            ZoneStyle::LocalizedOffsetLong,
        ),
        _ => return None,
    };
    // ICU4C's generic non-location format uses the specific *standard* name
    // for a zone that observes no daylight time within 184 days of the date
    // (TR35: "Japan Standard Time", not "Japan Time"), when such a name
    // exists. Without a raw/DST offset split, a constant offset across the
    // window (sampled quarterly, which no DST rule escapes) stands for it.
    const DAY: i64 = 86_400;
    let offset = |at: i64| crate::date::zone_offset_seconds(id, at);
    let current = offset(utc_secs);
    let no_dst = !matches!(id.as_bytes().first(), Some(b'+') | Some(b'-'))
        && [-184, -138, -92, -46, 46, 92, 138, 184]
            .iter()
            .all(|days| offset(utc_secs + days * DAY) == current);
    if no_dst {
        let info = zone_info(id, utc_secs);
        let specific = format_zone(prefs, generic.1, info);
        if specific.is_some() && specific != format_zone(prefs, generic.2, info) {
            return Some(generic.1);
        }
    }
    Some(generic.0)
}

/// A localized time-zone name (`timeZoneName` style) for zone `id` at
/// `utc_secs`, e.g. `("en-US", "Europe/Berlin", …, "long")` →
/// `Central European Standard Time`.
pub(crate) fn zone_name(locale: &str, id: &str, utc_secs: i64, style: &str) -> Option<String> {
    let loc: Locale = locale.parse().ok()?;
    let prefs: DateTimeFormatterPreferences = (&loc).into();
    format_zone(
        prefs,
        zone_style(style, id, utc_secs, prefs)?,
        zone_info(id, utc_secs),
    )
}

/// A full DateTimeFormat request. Field values are wall-clock in the format's
/// zone; `utc_secs` is the instant (for the zone name and its offset).
pub(crate) struct FullReq<'a> {
    pub locale: &'a str,
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub utc_secs: i64,
    pub time_zone: &'a str,
    pub date_style: Option<Len>,
    pub time_style: Option<Len>,
    pub year_style: Option<&'a str>,
    pub month_style: Option<&'a str>,
    pub day_style: Option<&'a str>,
    pub weekday_style: Option<&'a str>,
    pub hour_style: Option<&'a str>,
    pub minute_style: Option<&'a str>,
    pub second_style: Option<&'a str>,
    pub time_zone_name: Option<&'a str>,
    /// Resolved hour cycle (see [`resolve_hour_cycle`]); used when the format
    /// has an hour field.
    pub hour_cycle: &'a str,
}

fn is_time_part(kind: &str) -> bool {
    matches!(kind, "hour" | "minute" | "second" | "dayPeriod")
}

/// Format `req` as ECMA-402 typed parts, or `None` when the combination is not
/// expressible here (era, fractional seconds, dayPeriod, narrow names, a
/// minute/second without an hour, …) and the caller's own formatter applies.
pub(crate) fn format_parts(req: &FullReq) -> Option<Vec<(&'static str, String)>> {
    let loc: Locale = req.locale.parse().ok()?;
    let mut prefs: DateTimeFormatterPreferences = (&loc).into();
    prefs.hour_cycle = Some(icu_hour_cycle(req.hour_cycle));
    // An hour cycle from the other clock family (hour12/hourCycle switching
    // 12↔24) takes ICU's pattern for that family as is; only the locale's own
    // family gets the requested hour width (`en-US` hour12:false → `00:07:03`,
    // `de` → `0:07:03`).
    let twelve = |hc: &str| matches!(hc, "h11" | "h12");
    let default_family = default_hour_cycle(req.locale).map(twelve) == Some(twelve(req.hour_cycle));
    let mut abbreviate_months = false;

    let mut builder = FieldSetBuilder::default();
    let mut numeric_ymd = false;
    let has_style = req.date_style.is_some() || req.time_style.is_some();
    let mut zone = None;
    let mut hour_width_adjust: Option<usize> = None;
    let mut weekday_time = false;
    if has_style {
        if let Some(ds) = req.date_style {
            builder.date_fields = Some(if ds == Len::Full {
                DateFields::YMDE
            } else {
                DateFields::YMD
            });
            builder.length = Some(match ds {
                Len::Short => Length::Short,
                Len::Medium => Length::Medium,
                Len::Long | Len::Full => Length::Long,
            });
        }
        if let Some(ts) = req.time_style {
            builder.time_precision = Some(if ts == Len::Short {
                TimePrecision::Minute
            } else {
                TimePrecision::Second
            });
            if builder.length.is_none() {
                builder.length = Some(match ts {
                    Len::Full => Length::Long,
                    _ => Length::Medium,
                });
            }
            match ts {
                Len::Long => zone = Some(ZoneStyle::SpecificShort),
                Len::Full => zone = Some(ZoneStyle::SpecificLong),
                _ => {}
            }
        }
    } else {
        if matches!(req.month_style, Some("narrow")) || matches!(req.weekday_style, Some("narrow"))
        {
            return None;
        }
        let has_weekday = req.weekday_style.is_some();
        let (y, m, d) = (
            req.year_style.is_some(),
            req.month_style.is_some(),
            req.day_style.is_some(),
        );
        numeric_ymd = req.year_style == Some("numeric")
            && req.month_style == Some("numeric")
            && req.day_style == Some("numeric")
            && !has_weekday;
        let month_len = match req.month_style {
            Some("long") => Some(Length::Long),
            Some("short") => Some(Length::Medium),
            _ => None,
        };
        let weekday_len = match req.weekday_style {
            Some("long") => Some(Length::Long),
            Some("short") => Some(Length::Medium),
            _ => None,
        };
        let has_date = y || m || d || has_weekday;
        if has_date && !numeric_ymd && month_len.is_none() && weekday_len.is_none() {
            // Numeric partial dates (`{month: "numeric", day: "numeric"}`)
            // have no semantic field set with V8's patterns.
            return None;
        }
        if has_date {
            builder.date_fields = Some(match (y, m, d, has_weekday) {
                (true, true, true, true) => DateFields::YMDE,
                (true, true, true, false) => DateFields::YMD,
                (false, true, true, true) => DateFields::MDE,
                (false, true, true, false) => DateFields::MD,
                (false, false, true, true) => DateFields::DE,
                (false, false, true, false) => DateFields::D,
                (false, false, false, true) => DateFields::E,
                (true, true, false, false) => DateFields::YM,
                (false, true, false, false) => DateFields::M,
                (true, false, false, false) => DateFields::Y,
                _ => return None,
            });
        }
        builder.length = Some(if numeric_ymd {
            Length::Short
        } else {
            month_len.or(weekday_len).unwrap_or(Length::Medium)
        });
        let (h, mi, s) = (req.hour_style, req.minute_style, req.second_style);
        if h.is_none() && (mi.is_some() || s.is_some()) {
            return None;
        }
        if s.is_some() && mi.is_none() {
            return None;
        }
        if h.is_some() {
            builder.time_precision = Some(if s.is_some() {
                TimePrecision::Second
            } else if mi.is_some() {
                TimePrecision::Minute
            } else {
                TimePrecision::Hour
            });
            let any_two_digit = [h, mi, s].iter().any(|v| *v == Some("2-digit"));
            if any_two_digit && default_family {
                hour_width_adjust = Some(if h == Some("2-digit") { 2 } else { 1 });
            }
        }
        if !has_date && h.is_none() {
            return None;
        }
        if let Some(style) = req.time_zone_name {
            zone = Some(zone_style(style, req.time_zone, req.utc_secs, prefs)?);
        }
        weekday_time = has_weekday && !(y || m || d) && mi.is_some() && zone.is_none();
        // An abbreviated month (`{month: "short", day, year}`) is CLDR's
        // `yMMMd`; ICU4X's semantic medium length is numeric in many locales
        // (`25.10.2026` in German). Take the locale's long pattern and
        // abbreviate its month field (`d. MMMM y` → `d. MMM y`), Gregorian only.
        abbreviate_months = req.month_style == Some("short")
            && !has_weekday
            && builder.time_precision.is_none()
            && zone.is_none()
            && (!req.locale.contains("-ca-") || req.locale.contains("-ca-gregory"));
        if abbreviate_months {
            builder.length = Some(Length::Long);
        }
    }

    let date = Date::try_new_iso(req.year, req.month, req.day).ok()?;
    let time = Time::try_new(req.hour, req.minute, req.second, 0).ok()?;
    let has_date = builder.date_fields.is_some();
    let has_time = builder.time_precision.is_some();
    // A date with a zone but no time is composed like a date-time and the
    // time fields dropped, which keeps the locale's date-time glue.
    let zone_without_time = zone.is_some() && has_date && !has_time;
    if zone_without_time {
        builder.time_precision = Some(TimePrecision::Minute);
    }
    let mut sink = DatePartsSink::default();
    if abbreviate_months {
        use icu_calendar::Gregorian;
        use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
        use writeable::TryWriteable;
        let formatter = DateTimeFormatter::try_new(prefs, builder.build_date().ok()?).ok()?;
        let long = formatter.format(&date).pattern().to_string();
        let pattern: DateTimePattern = long
            .replace("MMMM", "MMM")
            .replace("LLLL", "LLL")
            .parse()
            .ok()?;
        let mut names: FixedCalendarDateTimeNames<Gregorian> =
            FixedCalendarDateTimeNames::try_new(prefs).ok()?;
        let formatter = names.include_for_pattern(&pattern).ok()?;
        let input = DateTime {
            date: Date::try_new_gregorian(req.year, req.month, req.day).ok()?,
            time,
        };
        formatter
            .format(&input)
            .try_write_to_parts(&mut sink)
            .ok()?
            .ok()?;
        let mut parts = sink.parts;
        for (_, value) in parts.iter_mut() {
            *value = normalize(value);
        }
        return Some(parts);
    }
    if let Some(parts) = weekday_time
        .then(|| weekday_time_parts(req, prefs, time))
        .flatten()
    {
        sink.parts = parts;
        hour_width_adjust = None;
    } else {
        match zone {
            Some(style) => {
                builder.zone_style = Some(style);
                let formatter =
                    DateTimeFormatter::try_new(prefs, builder.build_composite().ok()?).ok()?;
                let input = ZonedDateTime {
                    date,
                    time,
                    zone: zone_info(req.time_zone, req.utc_secs),
                };
                formatter.format(&input).write_to_parts(&mut sink).ok()?;
            }
            None => {
                let formatter =
                    DateTimeFormatter::try_new(prefs, builder.build_composite_datetime().ok()?)
                        .ok()?;
                formatter
                    .format(&DateTime { date, time })
                    .write_to_parts(&mut sink)
                    .ok()?;
            }
        }
    }
    let mut parts = sink.parts;

    if zone_without_time {
        let first_time = parts.iter().position(|(k, _)| is_time_part(k))?;
        let zone_at = parts.iter().position(|(k, _)| *k == "timeZoneName")?;
        let zone_part = parts[zone_at].clone();
        parts.truncate(first_time);
        parts.push(zone_part);
    }

    if numeric_ymd {
        // CLDR's classical `yMd` pattern for the date run (see
        // `format_default_numeric_parts`); ICU's semantic short date pads or
        // shortens the year differently.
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
            if let Some(width) = hour_width_adjust {
                *value = set_hour_width(value, width);
            }
            if req.hour_cycle == "h24" && req.hour == 0 {
                *value = midnight_24(value);
            }
        }
        *value = normalize(value);
    }
    if req.time_style == Some(Len::Full) && req.date_style.is_none() {
        if let Some(full) = super::full_time::recompose(
            req.locale,
            default_hour_cycle(req.locale),
            req.hour_cycle,
            &parts,
        ) {
            return Some(full);
        }
    }
    Some(parts)
}

/// A weekday with an hour and minute on the locale's CLDR `availableFormats`
/// pattern (de `E, HH:mm`, ja `H:mm (E)`), as ICU's pattern generator matches
/// it: the pattern's own hour width unless the hour is `2-digit`, its hour
/// symbol set by the hour cycle. ICU4X joins the two with the date-time glue
/// (`Dienstag um 14:07`). `None` for a pattern ICU4X cannot write (`B`).
fn weekday_time_parts(
    req: &FullReq,
    prefs: DateTimeFormatterPreferences,
    time: Time,
) -> Option<Vec<(&'static str, String)>> {
    use icu_calendar::Gregorian;
    use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
    use writeable::TryWriteable;
    let twelve = matches!(req.hour_cycle, "h11" | "h12");
    let skeleton = match (twelve, req.second_style.is_some()) {
        (true, false) => "Ehm",
        (false, false) => "EHm",
        (true, true) => "Ehms",
        (false, true) => "EHms",
    };
    let id: Locale = req.locale.parse().ok()?;
    let chain = crate::intl::cldr::chain(&id.id.to_string());
    let cldr = crate::intl::cldr::INTERVALS.get(&chain, &format!("available/{skeleton}"))?;
    let weekday = if req.weekday_style == Some("long") {
        "EEEE"
    } else {
        "E"
    };
    let hour = match req.hour_cycle {
        "h11" => 'K',
        "h12" => 'h',
        // ICU4X has no `k`; `H` writes 0, which the `h24` pass below turns into 24.
        _ => 'H',
    };
    let mut pattern = String::new();
    let mut chars = cldr.chars().peekable();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            quoted = !quoted;
        }
        if quoted || !ch.is_ascii_alphabetic() {
            pattern.push(ch);
            continue;
        }
        let mut width = 1;
        while chars.peek() == Some(&ch) {
            chars.next();
            width += 1;
        }
        match ch {
            'E' | 'c' => pattern.push_str(weekday),
            'h' | 'H' | 'K' | 'k' => {
                let width = if req.hour_style == Some("2-digit") {
                    2
                } else {
                    width
                };
                pattern.extend(std::iter::repeat_n(hour, width));
            }
            _ => pattern.extend(std::iter::repeat_n(ch, width)),
        }
    }
    let pattern: DateTimePattern = pattern.parse().ok()?;
    let mut names: FixedCalendarDateTimeNames<Gregorian> =
        FixedCalendarDateTimeNames::try_new(prefs).ok()?;
    let input = DateTime {
        date: Date::try_new_gregorian(req.year, req.month, req.day).ok()?,
        time,
    };
    let mut sink = DatePartsSink::default();
    names
        .include_for_pattern(&pattern)
        .ok()?
        .format(&input)
        .try_write_to_parts(&mut sink)
        .ok()?
        .ok()?;
    Some(sink.parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comp(
        locale: &str,
        hour: u8,
        hc: Option<&str>,
        h12: Option<bool>,
        h: &str,
        m: Option<&str>,
        s: Option<&str>,
    ) -> String {
        let cycle = resolve_hour_cycle(locale, h12, hc);
        let parts = format_parts(&FullReq {
            locale,
            year: 2026,
            month: 10,
            day: 25,
            hour,
            minute: if hour == 14 { 5 } else { 7 },
            second: if hour == 14 { 9 } else { 3 },
            utc_secs: 1_792_937_109,
            time_zone: "UTC",
            date_style: None,
            time_style: None,
            year_style: None,
            month_style: None,
            day_style: None,
            weekday_style: None,
            hour_style: Some(h),
            minute_style: m,
            second_style: s,
            time_zone_name: None,
            hour_cycle: cycle,
        })
        .unwrap();
        parts.into_iter().map(|(_, v)| v).collect()
    }

    // Expected values: Electron 44.5.1 (V8, ICU 78.2, CLDR 48),
    // out/js-semantics-intl-electron-20261028-2 (tools/semantics-libs/repro-intl-locale.js).
    #[test]
    fn default_hour_cycles_match_v8() {
        let expected = [
            ("en-US", "h12"),
            ("en-DE", "h23"),
            ("en-GB", "h23"),
            ("de-DE", "h23"),
            ("fr-FR", "h23"),
            ("ja-JP", "h23"),
            ("ko-KR", "h12"),
            ("en-IN", "h12"),
            ("zh-CN", "h23"),
            ("zh-TW", "h12"),
            ("ar-EG", "h12"),
            ("es-MX", "h12"),
            ("en-AU", "h12"),
            ("hi-IN", "h12"),
            ("en-CA", "h12"),
            ("fr-CA", "h23"),
            ("pt-BR", "h23"),
            ("es-US", "h12"),
        ];
        for (locale, hc) in expected {
            assert_eq!(default_hour_cycle(locale), Some(hc), "{locale}");
        }
        // hc.resolved: hour12 true/false and explicit cycles.
        assert_eq!(resolve_hour_cycle("ja-JP", Some(true), None), "h11");
        assert_eq!(resolve_hour_cycle("de-DE", Some(true), None), "h12");
        assert_eq!(resolve_hour_cycle("en-US", Some(false), None), "h23");
        assert_eq!(resolve_hour_cycle("en-GB", None, Some("h24")), "h24");
    }

    #[test]
    fn component_times_match_v8() {
        let n = Some("2-digit");
        // hc.fmt.<locale> first four columns at 14:05:09 and 00:07:03.
        assert_eq!(comp("de-DE", 14, None, None, "numeric", n, None), "14:05");
        assert_eq!(comp("de-DE", 0, None, None, "numeric", n, None), "0:07");
        assert_eq!(comp("de-DE", 0, None, None, "numeric", n, n), "0:07:03");
        assert_eq!(
            comp("de-DE", 14, None, Some(true), "numeric", n, n),
            "2:05:09 PM"
        );
        assert_eq!(
            comp("en-DE", 0, None, Some(true), "numeric", n, n),
            "12:07:03 am"
        );
        assert_eq!(comp("en-US", 14, None, None, "numeric", n, None), "2:05 PM");
        assert_eq!(
            comp("en-US", 14, None, None, "2-digit", n, None),
            "02:05 PM"
        );
        assert_eq!(
            comp("ja-JP", 0, None, Some(true), "numeric", n, n),
            "午前0:07:03"
        );
        assert_eq!(
            comp("ja-JP", 0, Some("h11"), None, "numeric", n, None),
            "午前0:07"
        );
        assert_eq!(
            comp("de-DE", 0, None, None, "numeric", None, None),
            "00 Uhr"
        );
        assert_eq!(comp("ja-JP", 14, None, None, "numeric", None, None), "14時");
        // hc.adjust: all-numeric requests keep the pattern's hour width.
        assert_eq!(
            comp("de-DE", 0, None, None, "numeric", Some("numeric"), None),
            "00:07"
        );
        assert_eq!(comp("ja-JP", 0, None, None, "2-digit", None, None), "00時");
        assert_eq!(
            comp(
                "en-US",
                0,
                None,
                None,
                "numeric",
                Some("numeric"),
                Some("numeric")
            ),
            "12:07:03 AM"
        );
    }

    #[test]
    fn zone_names_match_v8() {
        // tz.name.<locale>.<zone>: winter instant 2026-10-25T14:05:09Z.
        let winter = 1_792_937_109;
        let summer = 1_783_155_787;
        let styles = [
            "short",
            "long",
            "shortOffset",
            "longOffset",
            "shortGeneric",
            "longGeneric",
        ];
        let row = |locale: &str, zone: &str, at: i64| -> Vec<String> {
            styles
                .iter()
                .map(|s| zone_name(locale, zone, at, s).unwrap())
                .collect()
        };
        assert_eq!(
            row("en-US", "America/New_York", winter),
            [
                "EDT",
                "Eastern Daylight Time",
                "GMT-4",
                "GMT-04:00",
                "ET",
                "Eastern Time"
            ]
        );
        assert_eq!(
            row("en-US", "Europe/Berlin", winter),
            [
                "GMT+1",
                "Central European Standard Time",
                "GMT+1",
                "GMT+01:00",
                "Germany Time",
                "Central European Time"
            ]
        );
        assert_eq!(
            row("en-US", "Europe/Berlin", summer)[1],
            "Central European Summer Time"
        );
        assert_eq!(
            row("en-US", "UTC", winter),
            [
                "UTC",
                "Coordinated Universal Time",
                "GMT+0",
                "GMT+00:00",
                "GMT+0",
                "GMT+00:00"
            ]
        );
        assert_eq!(
            row("en-US", "Asia/Kolkata", winter),
            [
                "GMT+5:30",
                "India Standard Time",
                "GMT+5:30",
                "GMT+05:30",
                "India Time",
                "India Standard Time"
            ]
        );
        assert_eq!(
            row("en-DE", "Europe/Berlin", summer),
            [
                "CEST",
                "Central European Summer Time",
                "GMT+2",
                "GMT+02:00",
                "CET",
                "Central European Time"
            ]
        );
        assert_eq!(
            row("de-DE", "Europe/Berlin", summer),
            [
                "MESZ",
                "Mitteleuropäische Sommerzeit",
                "GMT+2",
                "GMT+02:00",
                "MEZ",
                "Mitteleuropäische Zeit"
            ]
        );
        assert_eq!(
            row("ja-JP", "Asia/Tokyo", winter)[..2],
            ["JST".to_string(), "日本標準時".to_string()]
        );
        assert_eq!(
            row("en-US", "+05:30", winter),
            [
                "GMT+5:30",
                "GMT+05:30",
                "GMT+5:30",
                "GMT+05:30",
                "GMT+5:30",
                "GMT+05:30"
            ]
        );
    }

    #[test]
    fn hour_family_switch_keeps_the_pattern_width() {
        // hc.fmt.en-US / de-DE column 4 at 00:07:03: hour12:false.
        let n = Some("2-digit");
        assert_eq!(
            comp("en-US", 0, None, Some(false), "numeric", n, n),
            "00:07:03"
        );
        assert_eq!(
            comp("de-DE", 0, None, Some(false), "numeric", n, n),
            "0:07:03"
        );
    }

    #[test]
    fn abbreviated_months_and_no_dst_generic_names_match_v8() {
        let date = |locale: &str, y: bool| -> String {
            format_parts(&FullReq {
                locale,
                year: 2026,
                month: 10,
                day: 25,
                hour: 15,
                minute: 5,
                second: 9,
                utc_secs: 1_792_937_109,
                time_zone: "Europe/Berlin",
                date_style: None,
                time_style: None,
                year_style: y.then_some("numeric"),
                month_style: Some("short"),
                day_style: Some("numeric"),
                weekday_style: None,
                hour_style: None,
                minute_style: None,
                second_style: None,
                time_zone_name: None,
                hour_cycle: "h23",
            })
            .unwrap()
            .into_iter()
            .map(|(_, v)| v)
            .collect()
        };
        // t3.forms: toLocaleDateString(l, {month: "short", day, year}) / {month: "short", day}.
        assert_eq!(date("de-DE", true), "25. Okt. 2026");
        assert_eq!(date("de-DE", false), "25. Okt.");
        assert_eq!(date("ja-JP", true), "2026年10月25日");
        assert_eq!(date("ja-JP", false), "10月25日");
        assert_eq!(date("en-US", true), "Oct 25, 2026");
        assert_eq!(date("fr-FR", true), "25 oct. 2026");
        // tz.name.*.Asia/Tokyo longGeneric: no DST → the standard name.
        let winter = 1_792_937_109;
        assert_eq!(
            zone_name("en-US", "Asia/Tokyo", winter, "longGeneric").unwrap(),
            "Japan Standard Time"
        );
        assert_eq!(
            zone_name("en-US", "Asia/Tokyo", winter, "shortGeneric").unwrap(),
            "Japan Time"
        );
        assert_eq!(
            zone_name("ja-JP", "Asia/Tokyo", winter, "longGeneric").unwrap(),
            "日本標準時"
        );
        assert_eq!(
            zone_name("de-DE", "Asia/Tokyo", winter, "longGeneric").unwrap(),
            "Japanische Normalzeit"
        );
        assert_eq!(
            zone_name("en-US", "Europe/Berlin", winter, "longGeneric").unwrap(),
            "Central European Time"
        );
    }

    #[test]
    fn zoned_formats_match_v8() {
        let full = |locale: &str,
                    ds: Option<Len>,
                    ts: Option<Len>,
                    ymd: bool,
                    hour: Option<&str>,
                    tzn: Option<&str>|
         -> String {
            let n = if ymd { Some("numeric") } else { None };
            format_parts(&FullReq {
                locale,
                year: 2026,
                month: 10,
                day: 25,
                hour: 10,
                minute: 5,
                second: 9,
                utc_secs: 1_792_937_109,
                time_zone: "America/New_York",
                date_style: ds,
                time_style: ts,
                year_style: n,
                month_style: n,
                day_style: n,
                weekday_style: None,
                hour_style: hour,
                minute_style: hour.map(|_| "2-digit"),
                second_style: None,
                time_zone_name: tzn,
                hour_cycle: resolve_hour_cycle(locale, None, None),
            })
            .unwrap()
            .into_iter()
            .map(|(_, v)| v)
            .collect()
        };
        // tz.fmtNY / tz.partsNY / tz.timeStyle.*
        assert_eq!(
            full("en-US", None, None, true, None, Some("short")),
            "10/25/2026, EDT"
        );
        assert_eq!(
            full("en-US", None, None, true, None, Some("longGeneric")),
            "10/25/2026, Eastern Time"
        );
        assert_eq!(
            full("en-US", None, None, false, Some("numeric"), Some("short")),
            "10:05 AM EDT"
        );
        assert_eq!(
            full("en-US", None, Some(Len::Long), false, None, None),
            "10:05:09 AM EDT"
        );
        assert_eq!(
            full("en-US", None, Some(Len::Full), false, None, None),
            "10:05:09 AM Eastern Daylight Time"
        );
        assert_eq!(
            full("de-DE", None, Some(Len::Long), false, None, None),
            "10:05:09 GMT-4"
        );
        assert_eq!(
            full("de-DE", None, Some(Len::Full), false, None, None),
            "10:05:09 Nordamerikanische Ostküsten-Sommerzeit"
        );
        // CLDR's own full time patterns (full_time.rs): V8 spells the
        // Japanese clock out and parenthesizes the Spanish zone.
        assert_eq!(
            full("ja-JP", None, Some(Len::Full), false, None, None),
            "10時05分09秒 米国東部夏時間"
        );
        assert_eq!(
            full("es-ES", None, Some(Len::Full), false, None, None),
            "10:05:09 (hora de verano oriental)"
        );
        assert_eq!(
            full("cs-CZ", None, Some(Len::Full), false, None, None),
            "10:05:09, severoamerický východní letní čas"
        );
        assert_eq!(
            full("en-DE", None, Some(Len::Long), false, None, None),
            "10:05:09 GMT-4"
        );
        // t3.forms: dateStyle medium + timeStyle short, numeric date + time.
        assert_eq!(
            full(
                "en-DE",
                Some(Len::Medium),
                Some(Len::Short),
                false,
                None,
                None
            ),
            "25 Oct 2026, 10:05"
        );
        assert_eq!(
            full("de-DE", None, None, true, Some("numeric"), None),
            "25.10.2026, 10:05"
        );
        assert_eq!(
            full("fr-FR", None, None, true, Some("numeric"), None),
            "25/10/2026 10:05"
        );
        assert_eq!(
            full("ja-JP", None, None, true, Some("numeric"), None),
            "2026/10/25 10:05"
        );
    }
}
