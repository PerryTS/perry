//! Thin feature-gated adapters from DateTimeFormat state to `icu_dtf`.
//!
//! Kept separate from `date_collator.rs` so the primary implementation stays
//! below the repository's 2,000-line limit.

/// A date and time of the wall clock.
#[derive(Clone, Copy)]
pub(super) struct CivilTime {
    pub(super) year: i32,
    pub(super) month: u32,
    pub(super) day: u32,
    pub(super) hour: u32,
    pub(super) minute: u32,
    pub(super) second: u32,
}

/// The styles and the hour cycle a formatter asks for.
#[derive(Clone, Copy)]
pub(super) struct StyleOptions<'a> {
    pub(super) date_style: Option<&'a str>,
    pub(super) time_style: Option<&'a str>,
    pub(super) hour_cycle: Option<&'a str>,
    pub(super) hour12: Option<bool>,
}

/// Format a `dateStyle`/`timeStyle` combination via icu4x (CLDR patterns).
/// Returns `None` when the icu feature is off, the caller opted out (`enabled`
/// = false, e.g. a Temporal partial), or the option combination is unmapped.
#[cfg(feature = "intl-datetime")]
pub(super) fn icu_style_parts(
    enabled: bool,
    locale: &str,
    CivilTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }: CivilTime,
    StyleOptions {
        date_style,
        time_style,
        hour_cycle,
        hour12,
    }: StyleOptions<'_>,
) -> Option<Vec<(&'static str, String)>> {
    use super::super::icu_dtf::{self, Len, Req};
    if !enabled {
        return None;
    }
    icu_dtf::style_parts(&Req {
        locale,
        year,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
        date_style: date_style.and_then(Len::parse),
        time_style: time_style.and_then(Len::parse),
        hour_cycle,
        hour12,
    })
}

#[cfg(not(feature = "intl-datetime"))]
pub(super) fn icu_style_parts(
    _enabled: bool,
    _locale: &str,
    _time: CivilTime,
    _style: StyleOptions<'_>,
) -> Option<Vec<(&'static str, String)>> {
    None
}

/// Format a component set via icu4x, as typed parts. `None` when the feature
/// is off or icu cannot reproduce the combination.
#[cfg(feature = "intl-datetime")]
pub(super) fn icu_component_parts(
    locale: &str,
    (year, month, day): (i32, u32, u32),
    (hour, minute, second): (u32, u32, u32),
    [year_opt, month_opt, day_opt, weekday_opt]: [Option<&str>; 4],
    [hour_opt, minute_opt, second_opt]: [Option<&str>; 3],
    hour_cycle: Option<&str>,
    hour12: Option<bool>,
) -> Option<Vec<(&'static str, String)>> {
    use super::super::icu_dtf::{self, CompReq};
    icu_dtf::format_components_parts(&CompReq {
        locale,
        year,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
        has_year: year_opt.is_some(),
        has_month: month_opt.is_some(),
        has_day: day_opt.is_some(),
        year_style: year_opt,
        month_style: month_opt,
        day_style: day_opt,
        weekday_style: weekday_opt,
        has_hour: hour_opt.is_some(),
        has_minute: minute_opt.is_some(),
        has_second: second_opt.is_some(),
        hour_cycle,
        hour12,
    })
}

#[cfg(not(feature = "intl-datetime"))]
pub(super) fn icu_component_parts(
    _locale: &str,
    _date: (i32, u32, u32),
    _time: (u32, u32, u32),
    _date_opts: [Option<&str>; 4],
    _time_opts: [Option<&str>; 3],
    _hour_cycle: Option<&str>,
    _hour12: Option<bool>,
) -> Option<Vec<(&'static str, String)>> {
    None
}

/// `icu_style_parts` joined into the formatted string.
pub(super) fn icu_style(
    enabled: bool,
    locale: &str,
    CivilTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }: CivilTime,
    StyleOptions {
        date_style,
        time_style,
        hour_cycle,
        hour12,
    }: StyleOptions<'_>,
) -> Option<String> {
    icu_style_parts(
        enabled,
        locale,
        CivilTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        },
        StyleOptions {
            date_style,
            time_style,
            hour_cycle,
            hour12,
        },
    )
    .map(join)
}

/// The date components a formatter asks for.
pub(super) struct DateOptions<'a> {
    pub(super) year_opt: Option<&'a str>,
    pub(super) month_opt: Option<&'a str>,
    pub(super) day_opt: Option<&'a str>,
    pub(super) weekday_opt: Option<&'a str>,
}

/// A date-only `icu_component_parts`, joined into the formatted string.
pub(super) fn icu_components(
    locale: &str,
    year: i32,
    month: u32,
    day: u32,
    DateOptions {
        year_opt,
        month_opt,
        day_opt,
        weekday_opt,
    }: DateOptions<'_>,
) -> Option<String> {
    icu_component_parts(
        locale,
        (year, month, day),
        (0, 0, 0),
        [year_opt, month_opt, day_opt, weekday_opt],
        [None; 3],
        None,
        None,
    )
    .map(join)
}

fn join(parts: Vec<(&'static str, String)>) -> String {
    parts.into_iter().map(|(_, value)| value).collect()
}

/// Typed parts for a `Date` value whose component format has an hour field,
/// or a numeric Y/M/D date with an era, on the locale's CLDR data
/// (`icu_dtf::format_numeric_time_parts`). `None` keeps the hand-assembled
/// formatter: Temporal values, styles, weekday, spelled dates,
/// dayPeriod, fractional seconds and non-Gregorian calendars.
#[cfg(feature = "intl-datetime")]
pub(super) fn icu_numeric_time_parts(
    obj: *const super::ObjectHeader,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> Option<Vec<(&'static str, String)>> {
    time_parts_for(obj, ms, temporal_kind, None)
}

/// [`icu_numeric_time_parts`] of an endpoint of a range that no interval
/// pattern covers, `one_day` when both have the same date.
#[cfg(feature = "intl-datetime")]
pub(super) fn icu_range_endpoint_parts(
    obj: *const super::ObjectHeader,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
    one_day: bool,
) -> Option<Vec<(&'static str, String)>> {
    use super::super::icu_dtf::RangeUse;
    let range = if one_day {
        RangeUse::OneDay
    } else {
        RangeUse::Endpoint
    };
    time_parts_for(obj, ms, temporal_kind, Some(range))
}

#[cfg(not(feature = "intl-datetime"))]
pub(super) fn icu_range_endpoint_parts(
    _obj: *const super::ObjectHeader,
    _ms: f64,
    _temporal_kind: Option<crate::temporal::TemporalKind>,
    _one_day: bool,
) -> Option<Vec<(&'static str, String)>> {
    None
}

#[cfg(feature = "intl-datetime")]
fn time_parts_for(
    obj: *const super::ObjectHeader,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
    range: Option<super::super::icu_dtf::RangeUse>,
) -> Option<Vec<(&'static str, String)>> {
    use super::*;
    let s = |key: &str| get_string_field(obj, key);
    // An Instant with no date or time field takes a Date's `any`/`all`
    // defaults: every field `numeric`, in the locale's pattern.
    let instant_defaults = temporal_kind == Some(crate::temporal::TemporalKind::Instant)
        && (get_field(obj, KEY_DT_IS_DEFAULT).to_bits() == crate::value::TAG_TRUE
            || dtf_primary_mask(obj) == 0)
        && s(KEY_TIME_ZONE_NAME).is_none();
    if (temporal_kind.is_some() && !instant_defaults)
        || s(KEY_CALENDAR).is_some_and(|c| c != "gregory")
        || [KEY_DATE_STYLE, KEY_TIME_STYLE, KEY_WEEKDAY]
            .iter()
            .any(|key| s(key).is_some())
        || get_number_field(obj, KEY_FRACTIONAL).is_some()
    {
        return None;
    }
    let locale = super::dtf_format_locale(obj);
    let hour12 = {
        let v = JSValue::from_bits(get_field(obj, KEY_HOUR12).to_bits());
        v.is_bool().then(|| v.as_bool())
    };
    // Beside an hour on a 24-hour clock a `dayPeriod` writes nothing, and the
    // format is the one without it (en-GB `{hour, minute, dayPeriod}` is `6:00`).
    if s(KEY_DAY_PERIOD).is_some()
        && (s(KEY_HOUR).is_none()
            || !matches!(
                super::super::icu_dtf::resolve_hour_cycle(
                    &locale,
                    hour12,
                    s(KEY_HOUR_CYCLE).as_deref()
                ),
                "h23" | "h24"
            ))
    {
        return None;
    }
    let secs = dtf_zone_local_secs(obj, (ms as i64).div_euclid(1000), None);
    let field = |key: &str| s(key).or_else(|| instant_defaults.then(|| "numeric".to_string()));
    let (year_opt, month_opt, day_opt) = (field(KEY_YEAR), field(KEY_MONTH), field(KEY_DAY));
    let (hour_opt, minute_opt, second_opt) =
        (field(KEY_HOUR), field(KEY_MINUTE), field(KEY_SECOND));
    numeric_time_parts_at(
        &locale,
        secs,
        [
            year_opt.as_deref(),
            month_opt.as_deref(),
            day_opt.as_deref(),
        ],
        s(KEY_ERA).as_deref(),
        [
            hour_opt.as_deref(),
            minute_opt.as_deref(),
            second_opt.as_deref(),
        ],
        HourOptions {
            hour12,
            hour_cycle: s(KEY_HOUR_CYCLE).as_deref(),
        },
        super::super::icu_dtf::TimeUse {
            zone: s(KEY_TIME_ZONE_NAME)
                .as_deref()
                .map(super::super::icu_dtf::zone_symbol),
            range,
        },
    )
}

/// The hour cycle a formatter asks for.
pub(super) struct HourOptions<'a> {
    pub(super) hour12: Option<bool>,
    pub(super) hour_cycle: Option<&'a str>,
}

/// [`icu_numeric_time_parts`] from option values: `secs` is wall-clock in the
/// format's zone and `hour_cycle` the `hourCycle` option or `-u-hc` keyword.
/// `None` unless the date run is absent or of digits, with an era only beside
/// an all-`numeric` Y/M/D. A partial date without a time is `None` too: it
/// is a component date (`icu_component_parts`).
#[cfg(feature = "intl-datetime")]
pub(super) fn numeric_time_parts_at(
    locale: &str,
    secs: i64,
    [year_opt, month_opt, day_opt]: [Option<&str>; 3],
    era: Option<&str>,
    [hour_opt, minute_opt, second_opt]: [Option<&str>; 3],
    HourOptions { hour12, hour_cycle }: HourOptions<'_>,
    time_use: super::super::icu_dtf::TimeUse,
) -> Option<Vec<(&'static str, String)>> {
    use super::super::icu_dtf::{self, NumericTimeReq};
    let numeric_date = match (year_opt, month_opt, day_opt) {
        (Some("numeric"), Some(m @ ("numeric" | "2-digit")), Some(d)) if m == d => Some(m),
        _ => None,
    };
    let any_date = year_opt.is_some() || month_opt.is_some() || day_opt.is_some();
    let partial_date = any_date && numeric_date.is_none();
    let has_time = hour_opt.is_some() || minute_opt.is_some() || second_opt.is_some();
    if (partial_date && !has_time) || (era.is_some() && numeric_date != Some("numeric")) {
        return None;
    }
    let hour_cycle = icu_dtf::resolve_hour_cycle(locale, hour12, hour_cycle);
    let (year, month, day, hour, minute, second) = crate::date::timestamp_to_components(secs);
    let request = NumericTimeReq {
        locale,
        year,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
        numeric_date,
        era_style: era,
        hour_style: hour_opt,
        minute_style: minute_opt,
        second_style: second_opt,
        hour_cycle,
        time_use,
    };
    if partial_date {
        return icu_dtf::format_partial_date_time_parts(&request, [year_opt, month_opt, day_opt]);
    }
    icu_dtf::format_numeric_time_parts(&request)
}

#[cfg(not(feature = "intl-datetime"))]
pub(super) fn icu_numeric_time_parts(
    _obj: *const super::ObjectHeader,
    _ms: f64,
    _temporal_kind: Option<crate::temporal::TemporalKind>,
) -> Option<Vec<(&'static str, String)>> {
    None
}

/// The locale a DateTimeFormat formats in: its resolved locale plus the
/// resolved calendar when that is not the locale's own (#16436).
pub(super) fn dtf_locale(obj: *const super::ObjectHeader) -> String {
    use super::*;
    let locale = get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string());
    #[cfg(feature = "intl-datetime")]
    if let Some(with_calendar) = get_string_field(obj, KEY_CALENDAR)
        .and_then(|calendar| super::super::icu_dtf::locale_with_calendar(&locale, &calendar))
    {
        return with_calendar;
    }
    locale
}
