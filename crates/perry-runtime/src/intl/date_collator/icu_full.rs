//! `Intl.DateTimeFormat` / `Date.prototype.toLocale*String` on the locale's
//! CLDR data (see `icu_dtf::compose`): hour cycles, time-zone names and the
//! locale's date/time patterns for `Date` values. Temporal values and the
//! options ICU4X cannot compose here (era, dayPeriod, fractionalSecondDigits)
//! return `None` and keep the existing formatters.

#[cfg(feature = "intl-full-data")]
use super::*;

/// The resolved hour cycle for a format with an hour field.
#[cfg(feature = "intl-datetime")]
pub(super) fn resolved_hour_cycle(
    locale: &str,
    hour12: Option<bool>,
    hour_cycle: Option<&str>,
) -> Option<&'static str> {
    Some(super::super::icu_dtf::resolve_hour_cycle(
        locale, hour12, hour_cycle,
    ))
}

#[cfg(not(feature = "intl-datetime"))]
pub(super) fn resolved_hour_cycle(
    _locale: &str,
    _hour12: Option<bool>,
    _hour_cycle: Option<&str>,
) -> Option<&'static str> {
    None
}

/// Field options of one format request, in ECMA-402 terms.
#[cfg(feature = "intl-full-data")]
pub(super) struct DateRequest<'a> {
    pub locale: &'a str,
    pub time_zone: &'a str,
    pub date_style: Option<&'a str>,
    pub time_style: Option<&'a str>,
    pub year: Option<&'a str>,
    pub month: Option<&'a str>,
    pub day: Option<&'a str>,
    pub weekday: Option<&'a str>,
    pub hour: Option<&'a str>,
    pub minute: Option<&'a str>,
    pub second: Option<&'a str>,
    pub time_zone_name: Option<&'a str>,
    pub hour12: Option<bool>,
    pub hour_cycle: Option<&'a str>,
}

/// Format the instant `utc_ms` in `fields.time_zone` as typed parts.
#[cfg(feature = "intl-full-data")]
pub(super) fn icu_parts_at(
    fields: &DateRequest,
    utc_ms: f64,
) -> Option<Vec<(&'static str, String)>> {
    use super::super::icu_dtf::{self, FullReq, Len};
    if !utc_ms.is_finite() {
        return None;
    }
    let utc_secs = (utc_ms as i64).div_euclid(1000);
    let local = utc_secs + crate::date::zone_offset_seconds(fields.time_zone, utc_secs);
    let (year, month, day, hour, minute, second) = crate::date::timestamp_to_components(local);
    let hour_cycle = icu_dtf::resolve_hour_cycle(fields.locale, fields.hour12, fields.hour_cycle);
    icu_dtf::format_parts(&FullReq {
        locale: fields.locale,
        year,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
        utc_secs,
        time_zone: fields.time_zone,
        date_style: fields.date_style.and_then(Len::parse),
        time_style: fields.time_style.and_then(Len::parse),
        year_style: fields.year,
        month_style: fields.month,
        day_style: fields.day,
        weekday_style: fields.weekday,
        hour_style: fields.hour,
        minute_style: fields.minute,
        second_style: fields.second,
        time_zone_name: fields.time_zone_name,
        hour_cycle,
    })
}

/// Typed parts for a `Date` (not Temporal) value formatted by a
/// DateTimeFormat instance, or `None` to use the existing formatter.
#[cfg(feature = "intl-full-data")]
pub(super) fn dtf_icu_parts(
    obj: &DtfSlots,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> Option<Vec<(&'static str, String)>> {
    if temporal_kind.is_some()
        || obj.text(KEY_ERA).is_some()
        || obj.text(KEY_DAY_PERIOD).is_some()
        || obj.fractional.is_some()
    {
        return None;
    }
    // A component time beside no date or a numeric Y/M/D takes the same
    // CLDR patterns as in every `intl-datetime` build: the `yMd`/`yMMdd`
    // date, the short date-time glue, the `a` day period and a `2-digit`
    // hour in every clock. A time-zone name keeps the composer below.
    if obj.text(KEY_TIME_ZONE_NAME).is_none() {
        if let Some(parts) = super::icu_numeric_time_parts(obj, ms, temporal_kind) {
            return Some(parts);
        }
    }
    let locale = obj.format_locale.as_str();
    let time_zone = obj
        .text(KEY_TIME_ZONE)
        .unwrap_or_else(|| crate::date::host_time_zone_name());
    let hour12 = obj.hour12;
    let s = |key: &str| obj.text(key);
    let (ds, ts, y, mo, d, wd, h, mi, se, tzn, hc) = (
        s(KEY_DATE_STYLE),
        s(KEY_TIME_STYLE),
        s(KEY_YEAR),
        s(KEY_MONTH),
        s(KEY_DAY),
        s(KEY_WEEKDAY),
        s(KEY_HOUR),
        s(KEY_MINUTE),
        s(KEY_SECOND),
        s(KEY_TIME_ZONE_NAME),
        s(KEY_HOUR_CYCLE),
    );
    icu_parts_at(
        &DateRequest {
            locale,
            time_zone,
            date_style: ds,
            time_style: ts,
            year: y,
            month: mo,
            day: d,
            weekday: wd,
            hour: h,
            minute: mi,
            second: se,
            time_zone_name: tzn,
            hour12,
            hour_cycle: hc,
        },
        ms,
    )
}

#[cfg(feature = "intl-full-data")]
pub(super) fn join_parts(parts: Vec<(&'static str, String)>) -> String {
    parts.into_iter().map(|(_, value)| value).collect()
}
