//! Shared `toLocaleString` implementation for the Temporal types.
//! Split out of `date_collator.rs` to keep it under the 2000-line cap.
//! It reads the options of the call and formats as the DateTimeFormat of the
//! same options does.

use super::*;
use crate::temporal::TemporalKind::{
    Instant, PlainDate, PlainDateTime, PlainMonthDay, PlainTime, PlainYearMonth,
};

/// Context tag for [`temporal_locale_string`] — which Temporal type is being formatted.
/// Controls default options, type-specific TypeError guards, and timezone handling.
#[derive(Clone, Copy, PartialEq, Eq)]
// only the temporal feature builds these contexts
#[cfg_attr(not(feature = "temporal"), allow(dead_code))]
pub(crate) enum TemporalLocaleCtx {
    PlainDate,
    PlainDateTime,
    PlainTime,
    PlainYearMonth,
    PlainMonthDay,
    Instant,
    ZonedDateTime,
}

/// Shared `toLocaleString` implementation for all Temporal types.
///
/// Parses `locale_arg` / `opts_arg`, validates option conflicts and
/// type-specific restrictions (TypeError), applies type-appropriate defaults,
/// then formats `epoch_ms` as `Intl.DateTimeFormat.format` does.
pub(crate) fn temporal_locale_string(
    epoch_ms: f64,
    locale_arg: f64,
    opts_arg: f64,
    ctx: TemporalLocaleCtx,
) -> f64 {
    // An Instant has no zone of its own: its wall clock is in the `timeZone`
    // option or the host zone, as a Date's is.
    let zone = matches!(ctx, TemporalLocaleCtx::Instant)
        .then(|| crate::intl::resolved_date_time_zone(opts_arg));
    let instant = zone.as_deref().map(|zone| (epoch_ms, zone));
    temporal_locale_string_at(epoch_ms, locale_arg, opts_arg, ctx, instant)
}

/// [`temporal_locale_string`] of a point in time, a `Date` too: `instant` is its UTC
/// epoch milliseconds and its resolved time zone, which let the locale's CLDR
/// patterns (hour cycle, `timeZoneName`) format it like
/// `new Intl.DateTimeFormat(locales, options).format(date)`.
pub(crate) fn temporal_locale_string_at(
    epoch_ms: f64,
    locale_arg: f64,
    opts_arg: f64,
    ctx: TemporalLocaleCtx,
    instant: Option<(f64, &str)>,
) -> f64 {
    // ---- parse options object ----
    let opts_obj = object_ptr_from_value(opts_arg);

    let get_opt =
        |key: &str| -> Option<String> { opts_obj.and_then(|o| opt_string(get_field(o, key))) };
    let get_bool_opt = |key: &str| -> Option<bool> {
        let raw = opts_obj
            .map(|o| get_field(o, key))
            .unwrap_or_else(undefined);
        let v = JSValue::from_bits(raw.to_bits());
        if v.is_bool() { Some(v.as_bool()) } else { None }
    };

    let date_style = get_opt("dateStyle");
    let time_style = get_opt("timeStyle");
    let year_opt = get_opt("year");
    let month_opt = get_opt("month");
    let day_opt = get_opt("day");
    let hour_opt = get_opt("hour");
    let minute_opt = get_opt("minute");
    let second_opt = get_opt("second");
    let hour12 = get_bool_opt("hour12");
    let hour_cycle = get_opt("hourCycle");
    let weekday_opt = get_opt("weekday");
    let era_opt = get_opt("era");
    let day_period_opt = get_opt("dayPeriod");
    let tz_name_opt = get_opt("timeZoneName");
    let tz_opt = get_opt("timeZone");
    let fractional_digits = opts_obj.and_then(|o| {
        let raw = get_field(o, "fractionalSecondDigits");
        let v = JSValue::from_bits(raw.to_bits());
        if v.is_undefined() {
            None
        } else {
            let n = v.to_number();
            (n.is_finite() && (1.0..=3.0).contains(&n)).then_some(n as u8)
        }
    });

    let has_style = date_style.is_some() || time_style.is_some();
    let has_component = year_opt.is_some()
        || month_opt.is_some()
        || day_opt.is_some()
        || hour_opt.is_some()
        || minute_opt.is_some()
        || second_opt.is_some()
        || weekday_opt.is_some()
        || era_opt.is_some()
        || day_period_opt.is_some()
        || tz_name_opt.is_some();

    // ---- validate option conflicts ----

    // dateStyle/timeStyle cannot mix with explicit components (DTF constructor rule).
    if has_style && has_component {
        throw_type_error(
            "dateStyle and timeStyle cannot be used with explicit date-time component options",
        );
    }

    // Type-specific restrictions:
    match ctx {
        TemporalLocaleCtx::PlainDate
        | TemporalLocaleCtx::PlainYearMonth
        | TemporalLocaleCtx::PlainMonthDay => {
            // Date-only Temporal types run `ToDateTimeOptions(options, "date",
            // "date")`, whose `required = "date"` step throws a TypeError if ANY
            // time-only style is present — `timeStyle` is rejected even when
            // `dateStyle` is also supplied (test262
            // .../toLocaleString/datestyle-and-timestyle for
            // PlainDate/PlainYearMonth/PlainMonthDay).
            if time_style.is_some() {
                throw_type_error(
                    "timeStyle option is not valid for this Temporal type (no time component)",
                );
            }
        }
        TemporalLocaleCtx::PlainTime => {
            // Symmetric: `ToDateTimeOptions(options, "time", "time")` rejects any
            // `dateStyle` on a time-only value, combined with `timeStyle` or not.
            if date_style.is_some() {
                throw_type_error(
                    "dateStyle option is not valid for Temporal.PlainTime (no date component)",
                );
            }
        }
        TemporalLocaleCtx::ZonedDateTime => {
            // The timeZone option is disallowed (ZDT carries its own timezone).
            if tz_opt.is_some() {
                throw_type_error(
                    "timeZone option is not allowed when formatting Temporal.ZonedDateTime",
                );
            }
        }
        _ => {}
    }

    // ---- the default fields (ECMA-402 ToDateTimeOptions) ----
    // A method writes the fields of its class when the options name none of
    // them: `toLocaleTimeString` with a month writes the time too.
    let (want_date, want_time) = match ctx {
        TemporalLocaleCtx::PlainDate
        | TemporalLocaleCtx::PlainYearMonth
        | TemporalLocaleCtx::PlainMonthDay => (true, false),
        TemporalLocaleCtx::PlainTime => (false, true),
        _ => (true, true),
    };
    let has_date_field =
        weekday_opt.is_some() || year_opt.is_some() || month_opt.is_some() || day_opt.is_some();
    let has_time_field = day_period_opt.is_some()
        || hour_opt.is_some()
        || minute_opt.is_some()
        || second_opt.is_some()
        || fractional_digits.is_some();
    // An era is a field of a Temporal value with a year, and none of a Date.
    let of_date = instant.is_some()
        && !matches!(
            ctx,
            TemporalLocaleCtx::Instant | TemporalLocaleCtx::ZonedDateTime
        );
    let own_era = era_opt.is_some()
        && !of_date
        && !matches!(
            ctx,
            TemporalLocaleCtx::PlainTime | TemporalLocaleCtx::PlainMonthDay
        );
    let own_field = match ctx {
        TemporalLocaleCtx::PlainMonthDay => month_opt.is_some() || day_opt.is_some(),
        TemporalLocaleCtx::PlainYearMonth => year_opt.is_some() || month_opt.is_some(),
        _ => want_date && has_date_field,
    } || (want_time && has_time_field)
        || own_era;
    if instant.is_none() && !own_field && (has_date_field || has_time_field) {
        throw_type_error("the options have no field of this Temporal type");
    }
    let defaults = !has_style && !own_field;
    let pick = |given: Option<String>, on: bool, style: &str| {
        given.or_else(|| (defaults && on).then(|| style.to_string()))
    };
    let (with_year, with_day) = (
        ctx != TemporalLocaleCtx::PlainMonthDay,
        ctx != TemporalLocaleCtx::PlainYearMonth,
    );
    let eff_year = pick(year_opt, want_date && with_year, "numeric");
    let eff_month = pick(month_opt, want_date, "numeric");
    let eff_day = pick(day_opt, want_date && with_day, "numeric");
    let eff_hour = pick(hour_opt, want_time, "numeric");
    let eff_min = pick(minute_opt, want_time, "numeric");
    let eff_sec = pick(second_opt, want_time, "numeric");

    let tz_name_opt = pick(
        tz_name_opt,
        ctx == TemporalLocaleCtx::ZonedDateTime,
        "short",
    );

    let locale = crate::intl::locale_or_default(locale_arg, crate::intl::KIND_DATE_TIME);
    let locale = match get_opt("numberingSystem") {
        Some(ns) => {
            let ns = ns.to_ascii_lowercase();
            let (locale, ns) = numbering_system::resolve_numbering_system(&locale, Some(&ns));
            locale_with_digits(locale, &ns)
        }
        None => locale,
    };

    // From here on this is the DateTimeFormat of the same options.
    let hour_cycle = hour_cycle
        .or_else(|| unicode_extension_keyword(&locale, "hc"))
        .filter(|_| hour12.is_none());
    // A `calendar` option that names the calendar of the locale changes nothing.
    let calendar = get_opt("calendar");
    let (ms, kind, time_zone) = match (instant, ctx) {
        (Some((utc_ms, zone)), _) => (utc_ms, (!of_date).then_some(Instant), zone),
        (None, TemporalLocaleCtx::PlainDate) => (epoch_ms, Some(PlainDate), "UTC"),
        (None, TemporalLocaleCtx::PlainTime) => (epoch_ms, Some(PlainTime), "UTC"),
        (None, TemporalLocaleCtx::PlainYearMonth) => (epoch_ms, Some(PlainYearMonth), "UTC"),
        (None, TemporalLocaleCtx::PlainMonthDay) => (epoch_ms, Some(PlainMonthDay), "UTC"),
        (None, _) => (epoch_ms, Some(PlainDateTime), "UTC"),
    };
    let texts = [
        (KEY_LOCALE, Some(locale)),
        (KEY_CALENDAR, calendar),
        (KEY_HOUR_CYCLE, hour_cycle),
        (KEY_TIME_ZONE, Some(time_zone.to_string())),
        (KEY_WEEKDAY, weekday_opt),
        (KEY_ERA, era_opt),
        (KEY_YEAR, eff_year),
        (KEY_MONTH, eff_month),
        (KEY_DAY, eff_day),
        (KEY_DAY_PERIOD, day_period_opt),
        (KEY_HOUR, eff_hour),
        (KEY_MINUTE, eff_min),
        (KEY_SECOND, eff_sec),
        (KEY_TIME_ZONE_NAME, tz_name_opt),
        (KEY_DATE_STYLE, date_style),
        (KEY_TIME_STYLE, time_style),
    ];
    let slots = DtfSlots::new(
        texts
            .into_iter()
            .filter_map(|(key, text)| Some((key, text?)))
            .collect(),
        fractional_digits.map(f64::from),
        hour12,
        defaults && kind.is_some(),
    );
    string_value(&format_ms_with_dtf_obj(&slots, ms, kind))
}
