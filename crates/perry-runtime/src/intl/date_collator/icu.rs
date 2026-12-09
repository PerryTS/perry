//! Thin feature-gated adapters from DateTimeFormat state to `icu_dtf`.
//!
//! Kept separate from `date_collator.rs` so the primary implementation stays
//! below the repository's 2,000-line limit.

/// Format a `dateStyle`/`timeStyle` combination via icu4x (CLDR patterns).
/// Returns `None` when the icu feature is off, the caller opted out (`enabled`
/// = false, e.g. a Temporal partial), or the option combination is unmapped.
#[cfg(feature = "intl-datetime")]
#[allow(clippy::too_many_arguments)]
pub(super) fn icu_style_parts(
    enabled: bool,
    locale: &str,
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    date_style: Option<&str>,
    time_style: Option<&str>,
    hour_cycle: Option<&str>,
    hour12: Option<bool>,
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
#[allow(clippy::too_many_arguments)]
pub(super) fn icu_style_parts(
    _enabled: bool,
    _locale: &str,
    _year: i32,
    _month: u32,
    _day: u32,
    _hour: u32,
    _minute: u32,
    _second: u32,
    _date_style: Option<&str>,
    _time_style: Option<&str>,
    _hour_cycle: Option<&str>,
    _hour12: Option<bool>,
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
#[allow(clippy::too_many_arguments)]
pub(super) fn icu_style(
    enabled: bool,
    locale: &str,
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    date_style: Option<&str>,
    time_style: Option<&str>,
    hour_cycle: Option<&str>,
    hour12: Option<bool>,
) -> Option<String> {
    icu_style_parts(
        enabled, locale, year, month, day, hour, minute, second, date_style, time_style,
        hour_cycle, hour12,
    )
    .map(join)
}

/// A date-only `icu_component_parts`, joined into the formatted string.
#[allow(clippy::too_many_arguments)]
pub(super) fn icu_components(
    locale: &str,
    year: i32,
    month: u32,
    day: u32,
    year_opt: Option<&str>,
    month_opt: Option<&str>,
    day_opt: Option<&str>,
    weekday_opt: Option<&str>,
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
