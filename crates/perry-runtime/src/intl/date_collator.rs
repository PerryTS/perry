use super::*;
use crate::intl::date_collator::icu::CivilTime;
use crate::intl::date_collator::icu::DateOptions;
use crate::intl::date_collator::icu::StyleOptions;

use crate::array::{js_array_alloc, js_array_push_f64};
use crate::closure::ClosureHeader;
use crate::object::{ObjectHeader, js_object_alloc};
use crate::value::{JSValue, js_nanbox_pointer};

mod compare;
#[cfg(feature = "intl-collation")]
mod search_collation;
pub(crate) use compare::CollatorCompareOptions;
use compare::collator_compare_order;
mod icu;
use icu::{
    dtf_locale, icu_component_parts, icu_components, icu_numeric_time_parts,
    icu_range_endpoint_parts, icu_style, icu_style_parts,
};
#[cfg(all(test, feature = "intl-datetime"))]
mod calendar_option_tests;
#[cfg(all(test, feature = "intl-datetime"))]
mod combined_date_time_tests;
mod day_period;
mod icu_full;
#[cfg(all(test, feature = "intl-datetime"))]
mod locale_time_tests;
#[cfg(all(test, feature = "intl-datetime"))]
mod two_digit_date_tests;
#[cfg(all(test, feature = "intl-full-data"))]
mod weekday_time_tests;

/// ECMA-402 FormatDateTime / HandleDateTimeValue step 1: coerce the
/// `format`/`formatToParts` argument to a TimeClip'd integer-millisecond value.
/// `undefined` means "now". Every other value goes through ToNumber — a Date
/// object's ToNumber is its timestamp; a string is *parsed*, never fed to the
/// `Date` constructor; a Symbol throws TypeError; an object's abrupt
/// valueOf/toString propagates. A non-finite or out-of-range (|t| > 8.64e15)
/// result is a RangeError, per TimeClip.
///
/// Temporal values are handled via their brand: epoch-milliseconds are extracted
/// directly from the cell rather than going through ToNumber (which would throw).
fn date_arg_to_clipped_ms(value: f64) -> f64 {
    if let Some(tv) = crate::temporal::temporal_value_ref(value) {
        // ECMA-402 HandleDateTimeValue rejects `Temporal.ZonedDateTime` outright
        // with a TypeError (it carries a time zone the formatter can't honor; the
        // spec steers callers to `Temporal.ZonedDateTime.prototype.toLocaleString`).
        if tv.kind() == crate::temporal::TemporalKind::ZonedDateTime {
            throw_type_error(
                "Intl.DateTimeFormat: Temporal.ZonedDateTime is not supported; \
                 use Temporal.ZonedDateTime.prototype.toLocaleString instead",
            );
        }
        return match crate::temporal::temporal_to_epoch_ms(tv) {
            Some(ms) => ms,
            None => {
                throw_type_error("Temporal.Duration cannot be formatted with Intl.DateTimeFormat")
            }
        };
    }
    let js = JSValue::from_bits(value.to_bits());
    let ms = if js.is_undefined() {
        crate::clock::real_wall_millis()
    } else {
        // Date cells fast-path to their stored timestamp (identical to
        // ToNumber(date)); `date_cell_timestamp` returns its argument unchanged
        // for non-cells, so everything else is routed through ToNumber.
        let ts = crate::date::date_cell_timestamp(value);
        if ts.to_bits() == value.to_bits() {
            crate::builtins::js_number_coerce(value)
        } else {
            ts
        }
    };
    const TIME_CLIP_LIMIT_MS: f64 = 8.64e15;
    if !ms.is_finite() || ms.abs() > TIME_CLIP_LIMIT_MS {
        throw_range_error("Invalid time value");
    }
    ms.trunc()
}

pub(crate) extern "C" fn date_time_format_bound_format_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let obj = captured_intl_object(closure, "format", KIND_DATE_TIME);
    let temporal_kind = crate::temporal::temporal_kind(value);
    if let Some(kind) = temporal_kind {
        validate_temporal_dtf_overlap(kind, obj);
    }
    let ms = date_arg_to_clipped_ms(value);
    string_value(&format_ms_with_dtf_obj(obj, ms, temporal_kind))
}

/// `get Intl.DateTimeFormat.prototype.format` — the ECMA-402 accessor. Validates
/// that `this` is an initialized DateTimeFormat (TypeError otherwise) and returns
/// the instance's [[BoundFormat]] (stored in KEY_DTF_BOUND_FORMAT, set at
/// construction with name `""` and length 1).
pub(crate) extern "C" fn date_time_format_format_getter_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let obj = this_intl_object(this, "format", KIND_DATE_TIME);
    get_field(obj, KEY_DTF_BOUND_FORMAT)
}

pub(crate) extern "C" fn date_time_format_to_parts_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let obj = this_intl_object(this, "formatToParts", KIND_DATE_TIME);
    if let Some(kind) = crate::temporal::temporal_kind(value) {
        validate_temporal_dtf_overlap(kind, obj);
    }
    date_time_format_to_parts_value(obj, value)
}

fn date_time_format_to_parts_value(obj: *const ObjectHeader, value: f64) -> f64 {
    let temporal_kind = crate::temporal::temporal_kind(value);
    let ms = date_arg_to_clipped_ms(value);
    parts_to_js_array(&format_parts_with_dtf_obj(obj, ms, temporal_kind))
}

/// Decompose the formatted output into typed parts matching `format_ms_with_dtf_obj`.
/// Shift a UTC epoch-second count into the DTF instance's configured time zone,
/// so `timestamp_to_components` yields the zone-local wall-clock fields. Only
/// applied to plain `Date`/timestamp values — Temporal values carry their own
/// zone/date semantics — so callers pass `temporal_kind` and get `secs`
/// unchanged for any Temporal input.
fn dtf_zone_local_secs(
    obj: *const ObjectHeader,
    secs: i64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> i64 {
    if temporal_kind.is_some() {
        return secs;
    }
    let tz = get_string_field(obj, KEY_TIME_ZONE)
        .unwrap_or_else(|| crate::date::host_time_zone_name().to_string());
    secs + crate::date::zone_offset_seconds(&tz, secs)
}

/// The locale a DateTimeFormat draws its fields in: `dtf_locale` (the
/// resolved locale with a non-default calendar), plus the numbering system.
/// ResolveLocale keeps a `nu` keyword in the resolved locale only when the tag itself carried it,
/// so a `numberingSystem` option other than the locale's default is added
/// back here (`ar-EG` with `latn` writes `2:07`, not `٢:٠٧`).
fn dtf_format_locale(obj: *const ObjectHeader) -> String {
    let locale = dtf_locale(obj);
    match get_string_field(obj, KEY_NUMBERING_SYSTEM) {
        Some(ns) => locale_with_digits(locale, &ns),
        None => locale,
    }
}

/// `locale` with the resolved numbering system `ns` as its `nu` keyword, unless
/// it has one or `ns` is its default.
fn locale_with_digits(locale: String, ns: &str) -> String {
    if numbering_system::numbering_system_from_locale(&locale).is_none()
        && ns != numbering_system::default_numbering_system(&locale)
    {
        numbering_system::with_numbering_system_keyword(&locale, ns)
    } else {
        locale
    }
}

fn format_parts_with_dtf_obj(
    obj: *const ObjectHeader,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> Vec<(&'static str, String)> {
    #[cfg(feature = "intl-full-data")]
    if let Some(parts) = icu_full::dtf_icu_parts(obj, ms, temporal_kind) {
        return parts;
    }
    let mut parts = fallback_parts_with_dtf_obj(obj, ms, temporal_kind);
    if let Some((literal, name)) = time_zone_name_suffix(obj, ms, temporal_kind) {
        // A pattern that ends in a literal (`00 Uhr`, `0時`) runs it into the
        // zone's: one `literal= Uhr ` part, as ICU reports it.
        match parts.last_mut() {
            Some(("literal", text)) => text.push_str(literal),
            _ => parts.push(("literal", literal.to_string())),
        }
        parts.push(("timeZoneName", name));
    }
    parts
}

fn fallback_parts_with_dtf_obj(
    obj: *const ObjectHeader,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> Vec<(&'static str, String)> {
    use crate::temporal::TemporalKind::*;
    if let Some(parts) = icu_numeric_time_parts(obj, ms, temporal_kind) {
        return parts;
    }
    let secs = dtf_zone_local_secs(obj, (ms as i64).div_euclid(1000), temporal_kind);
    let (year, month, day, hour, minute, second) = crate::date::timestamp_to_components(secs);
    let mi = month.saturating_sub(1).min(11) as usize;
    let locale = dtf_format_locale(obj);

    let date_style = get_string_field(obj, KEY_DATE_STYLE);
    let time_style = get_string_field(obj, KEY_TIME_STYLE);

    let hour12_v = {
        let v = JSValue::from_bits(get_field(obj, KEY_HOUR12).to_bits());
        if v.is_bool() { Some(v.as_bool()) } else { None }
    };
    let hour_cycle = get_string_field(obj, KEY_HOUR_CYCLE);
    let (hour12_v, hour_cycle) =
        temporal_hour_options(&locale, hour12_v, hour_cycle, temporal_kind.is_some());
    let hour_cycle_eff = dtf_hour_cycle(
        &locale,
        hour12_v,
        hour_cycle.as_deref(),
        temporal_kind.is_some(),
    );
    let use_24h = matches!(hour_cycle_eff, "h23" | "h24");

    // Apply same Temporal-kind style filtering as format_ms_with_dtf_obj.
    let (eff_date_style, eff_time_style) = match temporal_kind {
        Some(PlainDate | PlainYearMonth | PlainMonthDay) => {
            if date_style.is_some() {
                (date_style.as_deref(), None)
            } else {
                (date_style.as_deref(), time_style.as_deref())
            }
        }
        Some(PlainTime) => {
            if time_style.is_some() {
                (None, time_style.as_deref())
            } else {
                (date_style.as_deref(), time_style.as_deref())
            }
        }
        _ => (date_style.as_deref(), time_style.as_deref()),
    };

    let date_parts = |ds: &str| -> Vec<(&'static str, String)> {
        let wi = weekday_index(secs);
        match ds {
            "short" => vec![
                ("month", month.to_string()),
                ("literal", "/".to_string()),
                ("day", day.to_string()),
                ("literal", "/".to_string()),
                ("year", year.to_string()),
            ],
            "medium" => vec![
                ("month", MONTH_ABBR[mi].to_string()),
                ("literal", " ".to_string()),
                ("day", day.to_string()),
                ("literal", ", ".to_string()),
                ("year", year.to_string()),
            ],
            "long" => vec![
                ("month", MONTH_FULL[mi].to_string()),
                ("literal", " ".to_string()),
                ("day", day.to_string()),
                ("literal", ", ".to_string()),
                ("year", year.to_string()),
            ],
            "full" => vec![
                ("weekday", WEEKDAY_FULL[wi].to_string()),
                ("literal", ", ".to_string()),
                ("month", MONTH_FULL[mi].to_string()),
                ("literal", " ".to_string()),
                ("day", day.to_string()),
                ("literal", ", ".to_string()),
                ("year", year.to_string()),
            ],
            _ => vec![
                ("month", month.to_string()),
                ("literal", "/".to_string()),
                ("day", day.to_string()),
                ("literal", "/".to_string()),
                ("year", year.to_string()),
            ],
        }
    };

    let time_parts = |ts: &str| -> Vec<(&'static str, String)> {
        let inc_secs = ts != "short";
        if use_24h {
            if inc_secs {
                vec![
                    ("hour", format!("{:02}", hour)),
                    ("literal", ":".to_string()),
                    ("minute", format!("{:02}", minute)),
                    ("literal", ":".to_string()),
                    ("second", format!("{:02}", second)),
                ]
            } else {
                vec![
                    ("hour", format!("{:02}", hour)),
                    ("literal", ":".to_string()),
                    ("minute", format!("{:02}", minute)),
                ]
            }
        } else {
            let (h, ampm) = if hour == 0 {
                (12u32, "AM")
            } else if hour < 12 {
                (hour, "AM")
            } else if hour == 12 {
                (12, "PM")
            } else {
                (hour - 12, "PM")
            };
            if inc_secs {
                vec![
                    ("hour", h.to_string()),
                    ("literal", ":".to_string()),
                    ("minute", format!("{:02}", minute)),
                    ("literal", ":".to_string()),
                    ("second", format!("{:02}", second)),
                    ("literal", " ".to_string()),
                    ("dayPeriod", ampm.to_string()),
                ]
            } else {
                vec![
                    ("hour", h.to_string()),
                    ("literal", ":".to_string()),
                    ("minute", format!("{:02}", minute)),
                    ("literal", " ".to_string()),
                    ("dayPeriod", ampm.to_string()),
                ]
            }
        }
    };

    // The same icu formatter `format_ms_with_dtf_obj` uses, so the parts join
    // to its string.
    let use_icu = matches!(temporal_kind, None | Some(PlainDate) | Some(PlainDateTime));
    let styled = match (eff_date_style, eff_time_style) {
        (None, None) => None,
        (Some(_), None) if matches!(temporal_kind, Some(PlainYearMonth | PlainMonthDay)) => None,
        (ds, ts) => icu_style_parts(
            use_icu,
            &locale,
            CivilTime {
                year,
                month,
                day,
                hour,
                minute,
                second,
            },
            StyleOptions {
                date_style: ds,
                time_style: ts,
                hour_cycle: hour_cycle.as_deref(),
                hour12: hour12_v,
            },
        ),
    };
    if let Some(parts) = styled {
        return parts;
    }
    match (eff_date_style, eff_time_style) {
        (Some(ds), Some(ts)) => {
            let mut parts = date_parts(ds);
            parts.push(("literal", ", ".to_string()));
            parts.extend(time_parts(ts));
            parts
        }
        (Some(ds), None) => match temporal_kind {
            Some(PlainYearMonth) => vec![
                (
                    "month",
                    match ds {
                        "medium" => MONTH_ABBR[mi].to_string(),
                        "long" | "full" => MONTH_FULL[mi].to_string(),
                        _ => month.to_string(),
                    },
                ),
                (
                    "literal",
                    if matches!(ds, "long" | "medium" | "full") {
                        " ".to_string()
                    } else {
                        "/".to_string()
                    },
                ),
                (
                    "year",
                    if ds == "short" {
                        format!("{:02}", year.rem_euclid(100))
                    } else {
                        year.to_string()
                    },
                ),
            ],
            Some(PlainMonthDay) => vec![
                (
                    "month",
                    match ds {
                        "medium" => MONTH_ABBR[mi].to_string(),
                        "long" | "full" => MONTH_FULL[mi].to_string(),
                        _ => month.to_string(),
                    },
                ),
                (
                    "literal",
                    if matches!(ds, "long" | "medium" | "full") {
                        " ".to_string()
                    } else {
                        "/".to_string()
                    },
                ),
                ("day", day.to_string()),
            ],
            _ => date_parts(ds),
        },
        (None, Some(ts)) => time_parts(ts),
        (None, None) => {
            let is_default = get_field(obj, KEY_DT_IS_DEFAULT).to_bits() == crate::value::TAG_TRUE;
            let no_primary = dtf_primary_mask(obj) == 0;
            let ampm_for = |h: u32| -> (u32, &'static str) {
                if h == 0 {
                    (12, "AM")
                } else if h < 12 {
                    (h, "AM")
                } else if h == 12 {
                    (12, "PM")
                } else {
                    (h - 12, "PM")
                }
            };
            // When default DTF or only supplementary options are used with a
            // Temporal type, emit Temporal-type-appropriate default parts.
            let era_opt_for_default = get_string_field(obj, KEY_ERA);
            if is_default || no_primary {
                // The era goes right after the date's `date_len` parts.
                let append_era = |mut v: Vec<(&'static str, String)>, date_len: usize| {
                    if let Some(ref era_s) = era_opt_for_default {
                        let era = era_string(year, era_s.as_str()).to_string();
                        v.splice(
                            date_len..date_len,
                            [("literal", " ".to_string()), ("era", era)],
                        );
                    }
                    v
                };
                // An Instant takes a Date's `any`/`all` defaults: date and time.
                match temporal_kind {
                    Some(PlainDateTime | Instant) => {
                        let (h, ampm) = ampm_for(hour);
                        return append_era(
                            vec![
                                ("month", month.to_string()),
                                ("literal", "/".to_string()),
                                ("day", day.to_string()),
                                ("literal", "/".to_string()),
                                ("year", year.to_string()),
                                ("literal", ", ".to_string()),
                                ("hour", h.to_string()),
                                ("literal", ":".to_string()),
                                ("minute", format!("{:02}", minute)),
                                ("literal", ":".to_string()),
                                ("second", format!("{:02}", second)),
                                ("literal", " ".to_string()),
                                ("dayPeriod", ampm.to_string()),
                            ],
                            5,
                        );
                    }
                    Some(PlainTime) => {
                        let (h, ampm) = ampm_for(hour);
                        return vec![
                            ("hour", h.to_string()),
                            ("literal", ":".to_string()),
                            ("minute", format!("{:02}", minute)),
                            ("literal", ":".to_string()),
                            ("second", format!("{:02}", second)),
                            ("literal", " ".to_string()),
                            ("dayPeriod", ampm.to_string()),
                        ];
                    }
                    Some(PlainMonthDay) => {
                        return vec![
                            ("month", month.to_string()),
                            ("literal", "/".to_string()),
                            ("day", day.to_string()),
                        ];
                    }
                    Some(PlainYearMonth) => {
                        return append_era(
                            vec![
                                ("month", month.to_string()),
                                ("literal", "/".to_string()),
                                ("year", year.to_string()),
                            ],
                            3,
                        );
                    }
                    _ => {}
                }
            }
            // Build parts from individual component options.
            let year_opt = get_string_field(obj, KEY_YEAR);
            let month_opt = get_string_field(obj, KEY_MONTH);
            let day_opt = get_string_field(obj, KEY_DAY);
            let hour_opt = get_string_field(obj, KEY_HOUR);
            let minute_opt = get_string_field(obj, KEY_MINUTE);
            let second_opt = get_string_field(obj, KEY_SECOND);
            let weekday_opt = get_string_field(obj, KEY_WEEKDAY);
            let era_opt = get_string_field(obj, KEY_ERA);
            let day_period_opt = day_period::effective(
                get_string_field(obj, KEY_DAY_PERIOD),
                hour_opt.is_some(),
                hour_cycle_eff,
            );
            let fractional_digits =
                get_number_field(obj, KEY_FRACTIONAL).map(|n| (n as u8).clamp(1, 3));
            let has_date = [&year_opt, &month_opt, &day_opt, &weekday_opt, &era_opt]
                .iter()
                .any(|o| o.is_some());
            if let Some(parts) = day_period::flexible_parts(
                &locale,
                (hour, minute, second),
                [
                    hour_opt.as_deref(),
                    minute_opt.as_deref(),
                    second_opt.as_deref(),
                ],
                day_period_opt.as_deref(),
                hour_cycle_eff,
                has_date || fractional_digits.is_some(),
            ) {
                return parts;
            }
            if let Some(parts) = dtf_icu_component_parts(
                &locale,
                (year, month, day),
                (hour, minute, second),
                [
                    year_opt.as_deref(),
                    month_opt.as_deref(),
                    day_opt.as_deref(),
                    weekday_opt.as_deref(),
                ],
                [
                    hour_opt.as_deref(),
                    minute_opt.as_deref(),
                    second_opt.as_deref(),
                ],
                era_opt.is_some() || day_period_opt.is_some() || fractional_digits.is_some(),
                (hour_cycle.as_deref(), hour12_v),
            ) {
                return parts;
            }
            build_parts_from_components(
                LocalTime {
                    year,
                    month,
                    day,
                    hour,
                    minute,
                    second,
                    secs,
                    ms,
                    mi,
                },
                PartOptions {
                    year_opt: year_opt.as_deref(),
                    month_opt: month_opt.as_deref(),
                    day_opt: day_opt.as_deref(),
                    hour_opt: hour_opt.as_deref(),
                    minute_opt: minute_opt.as_deref(),
                    second_opt: second_opt.as_deref(),
                    weekday_opt: weekday_opt.as_deref(),
                    era_opt: era_opt.as_deref(),
                    day_period_opt: day_period_opt.as_deref(),
                    fractional_digits,
                    hour_cycle: hour_cycle_eff,
                },
            )
        }
    }
}

/// The instant and its fields in the zone of the formatter.
struct LocalTime {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    secs: i64,
    ms: f64,
    mi: usize,
}

/// The components a formatter asks for.
struct PartOptions<'a> {
    year_opt: Option<&'a str>,
    month_opt: Option<&'a str>,
    day_opt: Option<&'a str>,
    hour_opt: Option<&'a str>,
    minute_opt: Option<&'a str>,
    second_opt: Option<&'a str>,
    weekday_opt: Option<&'a str>,
    era_opt: Option<&'a str>,
    day_period_opt: Option<&'a str>,
    fractional_digits: Option<u8>,
    hour_cycle: &'a str,
}

/// Build `formatToParts` parts from individual component options (no dateStyle/timeStyle).
fn build_parts_from_components(
    LocalTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
        secs,
        ms,
        mi,
    }: LocalTime,
    PartOptions {
        year_opt,
        month_opt,
        day_opt,
        hour_opt,
        minute_opt,
        second_opt,
        weekday_opt,
        era_opt,
        day_period_opt,
        fractional_digits,
        hour_cycle,
    }: PartOptions<'_>,
) -> Vec<(&'static str, String)> {
    let use_24h = matches!(hour_cycle, "h23" | "h24");
    let mut parts: Vec<(&'static str, String)> = Vec::new();
    let has_date = year_opt.is_some() || month_opt.is_some() || day_opt.is_some();
    let has_time = hour_opt.is_some()
        || minute_opt.is_some()
        || second_opt.is_some()
        || day_period_opt.is_some();

    // Weekday prepended before date parts.
    if let Some(wk_s) = weekday_opt {
        parts.push(("weekday", weekday_name(secs, wk_s)));
        if has_date || has_time {
            parts.push(("literal", ", ".to_string()));
        }
    }

    if has_date {
        if let Some(month_s) = month_opt {
            let month_str = match month_s {
                "long" => MONTH_FULL[mi].to_string(),
                "short" | "narrow" => MONTH_ABBR[mi].to_string(),
                "2-digit" => format!("{:02}", month),
                _ => month.to_string(),
            };
            let is_named = matches!(month_s, "long" | "short" | "narrow");
            parts.push(("month", month_str));
            // emit day (if requested) after month
            if let Some(day_s) = day_opt {
                let sep = if is_named { " " } else { "/" };
                parts.push(("literal", sep.to_string()));
                let day_str = if day_s == "2-digit" {
                    format!("{:02}", day)
                } else {
                    day.to_string()
                };
                parts.push(("day", day_str));
            }
            if let Some(year_s) = year_opt {
                let sep = if is_named { ", " } else { "/" };
                parts.push(("literal", sep.to_string()));
                let year_str = if year_s == "2-digit" {
                    format!("{:02}", year.rem_euclid(100))
                } else {
                    year.to_string()
                };
                parts.push(("year", year_str));
            }
        } else {
            // No month in the options
            if let Some(day_s) = day_opt {
                let day_str = if day_s == "2-digit" {
                    format!("{:02}", day)
                } else {
                    day.to_string()
                };
                parts.push(("day", day_str));
                if year_opt.is_some() {
                    parts.push(("literal", "/".to_string()));
                }
            }
            if let Some(year_s) = year_opt {
                let year_str = if year_s == "2-digit" {
                    format!("{:02}", year.rem_euclid(100))
                } else {
                    year.to_string()
                };
                parts.push(("year", year_str));
            }
        }
    }

    // The era belongs to the date (`1/1/1970 AD, 12:00 AM`), not after the time.
    if let (true, Some(era_s)) = (has_date, era_opt) {
        parts.push(("literal", " ".to_string()));
        parts.push(("era", era_string(year, era_s).to_string()));
    }

    if has_date && has_time {
        parts.push(("literal", ", ".to_string()));
    }

    if has_time {
        let inc_hour = hour_opt.is_some();
        let inc_secs = second_opt.is_some();
        let inc_mins = minute_opt.is_some() || inc_secs;
        let ampm = if hour < 12 { "AM" } else { "PM" };
        // Emit hour / minute / second parts (only those requested), colon-joined.
        let mut emitted_time = false;
        if let Some(h_s) = hour_opt {
            let shown = cycle_hour(hour, hour_cycle);
            // As `format_components`: a 24-hour clock always pads.
            let h_str = if use_24h || h_s == "2-digit" {
                format!("{shown:02}")
            } else {
                shown.to_string()
            };
            parts.push(("hour", h_str));
            emitted_time = true;
        }
        if inc_mins {
            if emitted_time {
                parts.push(("literal", ":".to_string()));
            }
            parts.push(("minute", format!("{:02}", minute)));
            emitted_time = true;
        }
        if inc_secs {
            if emitted_time {
                parts.push(("literal", ":".to_string()));
            }
            parts.push(("second", format!("{:02}", second)));
            emitted_time = true;
            // fractionalSecondDigits: a `.` literal then a `fractionalSecond` part.
            if let Some(digits) = fractional_digits {
                parts.push(("literal", ".".to_string()));
                parts.push(("fractionalSecond", fractional_seconds_str(ms, digits)));
            }
        }
        // Day period: an explicit `dayPeriod` option always surfaces; the 12-hour
        // clock adds AM/PM only when an hour was actually requested.
        if let Some(dp_s) = day_period_opt {
            if emitted_time {
                parts.push(("literal", " ".to_string()));
            }
            parts.push(("dayPeriod", day_period_string(hour, dp_s).to_string()));
        } else if inc_hour && !use_24h {
            if emitted_time {
                parts.push(("literal", " ".to_string()));
            }
            parts.push(("dayPeriod", ampm.to_string()));
        }
    }

    // Without a date field the era trails: after a weekday, or alone for an
    // era-only DTF (so formatToParts still reports an `era` part).
    if let Some(era_s) = era_opt
        && !has_date
        && (weekday_opt.is_some() || !has_time)
    {
        if !parts.is_empty() {
            parts.push(("literal", " ".to_string()));
        }
        parts.push(("era", era_string(year, era_s).to_string()));
    }

    if parts.is_empty() {
        // Absolute fallback.
        return date_range_parts_from_ms((secs * 1000) as f64);
    }
    parts
}

/// The `timeZoneName` part a fallback-formatted value ends with, and the
/// literal before it: a space after a time (`12:00 AM UTC`), a comma after a
/// date (`1/1/1970, UTC`). Only a value anchored to the timeline carries one;
/// a Temporal *plain* value has no time zone (`temporal-*-formatting-timezonename.js`).
/// Perry ships no CLDR zone-name data here, so the label is best-effort.
fn time_zone_name_suffix(
    obj: *const ObjectHeader,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> Option<(&'static str, String)> {
    use crate::temporal::TemporalKind::*;
    if matches!(
        temporal_kind,
        Some(PlainDate | PlainTime | PlainDateTime | PlainYearMonth | PlainMonthDay)
    ) {
        return None;
    }
    let style = get_string_field(obj, KEY_TIME_ZONE_NAME)?;
    let tz = get_string_field(obj, KEY_TIME_ZONE).unwrap_or_else(|| "UTC".to_string());
    let mask = dtf_primary_mask(obj);
    let has_time = mask & 0x08 != 0 || (mask == 0 && temporal_kind == Some(Instant));
    let literal = if has_time { " " } else { ", " };
    if matches!(style.as_str(), "shortOffset" | "longOffset") {
        let offset = crate::date::zone_offset_seconds(&tz, (ms as i64).div_euclid(1000));
        return Some((literal, gmt_offset_name(offset, style == "longOffset")));
    }
    Some((literal, time_zone_name_display(&tz, &style)))
}

/// The English localized GMT format of a zone offset: `GMT-5`, `GMT+5:30`,
/// `GMT+0` (short); `GMT-05:00`, `GMT+00:00` (long); a local mean time keeps
/// its seconds (`GMT+0:09:21`).
fn gmt_offset_name(offset_secs: i64, long: bool) -> String {
    let sign = if offset_secs < 0 { '-' } else { '+' };
    let abs = offset_secs.unsigned_abs();
    let (h, m, s) = (abs / 3600, abs / 60 % 60, abs % 60);
    let secs = if s == 0 {
        String::new()
    } else {
        format!(":{s:02}")
    };
    if long {
        format!("GMT{sign}{h:02}:{m:02}{secs}")
    } else if m == 0 && s == 0 {
        format!("GMT{sign}{h}")
    } else {
        format!("GMT{sign}{h}:{m:02}{secs}")
    }
}

/// Best-effort display label for a non-offset `timeZoneName` part. Perry has
/// no CLDR zone-name database, so this covers the UTC default and an offset
/// zone with a plausible `GMT` string; named IANA zones fall back to `GMT`.
fn time_zone_name_display(time_zone: &str, style: &str) -> String {
    if time_zone == "UTC" {
        return match style {
            "long" | "longGeneric" | "shortGeneric" => "Coordinated Universal Time".to_string(),
            _ => "UTC".to_string(),
        };
    }
    if matches!(time_zone.as_bytes().first(), Some(b'+') | Some(b'-')) {
        return format!("GMT{time_zone}");
    }
    "GMT".to_string()
}

pub(crate) fn date_range_parts_from_ms(ms: f64) -> Vec<(&'static str, String)> {
    let secs = (ms as i64).div_euclid(1000);
    let (year, month, day, _, _, _) = crate::date::timestamp_to_components(secs);
    vec![
        ("month", month.to_string()),
        ("literal", "/".to_string()),
        ("day", day.to_string()),
        ("literal", "/".to_string()),
        ("year", year.to_string()),
    ]
}

/// ECMA-402 §11.1.3: field-presence bitmask for the DTF object's *primary*
/// date/time components. Only fields that directly indicate a date or time
/// dimension contribute; supplementary fields (`era`, `timeZoneName`) do not
/// participate in the no-overlap check.
///
///   bit 0 (0x01) — year dimension  (year, dateStyle)
///   bit 1 (0x02) — month dimension (month, dateStyle)
///   bit 2 (0x04) — day dimension   (day, weekday, dateStyle)
///   bit 3 (0x08) — time dimension  (hour, minute, second, fractional, timeStyle)
fn dtf_primary_mask(obj: *const ObjectHeader) -> u8 {
    const BIT_YEAR: u8 = 0x01;
    const BIT_MONTH: u8 = 0x02;
    const BIT_DAY: u8 = 0x04;
    const BIT_TIME: u8 = 0x08;
    let mut mask = 0u8;
    if get_string_field(obj, KEY_DATE_STYLE).is_some() {
        mask |= BIT_YEAR | BIT_MONTH | BIT_DAY;
    }
    if get_string_field(obj, KEY_TIME_STYLE).is_some() {
        mask |= BIT_TIME;
    }
    if get_string_field(obj, KEY_YEAR).is_some() {
        mask |= BIT_YEAR;
    }
    if get_string_field(obj, KEY_MONTH).is_some() {
        mask |= BIT_MONTH;
    }
    if get_string_field(obj, KEY_DAY).is_some() {
        mask |= BIT_DAY;
    }
    if get_string_field(obj, KEY_WEEKDAY).is_some() {
        mask |= BIT_DAY;
    }
    if get_string_field(obj, KEY_HOUR).is_some()
        || get_string_field(obj, KEY_MINUTE).is_some()
        || get_string_field(obj, KEY_SECOND).is_some()
        || get_string_field(obj, KEY_DAY_PERIOD).is_some()
        || get_number_field(obj, KEY_FRACTIONAL).is_some()
    {
        mask |= BIT_TIME;
    }
    mask
}

/// Field-presence bitmask for a Temporal type's data model (same bit layout as
/// `dtf_primary_mask`). Used to check whether the DTF's requested fields overlap
/// with the fields the Temporal value actually carries.
fn temporal_primary_mask(kind: crate::temporal::TemporalKind) -> u8 {
    use crate::temporal::TemporalKind::*;
    const BIT_YEAR: u8 = 0x01;
    const BIT_MONTH: u8 = 0x02;
    const BIT_DAY: u8 = 0x04;
    const BIT_TIME: u8 = 0x08;
    match kind {
        PlainDate => BIT_YEAR | BIT_MONTH | BIT_DAY,
        PlainTime => BIT_TIME,
        PlainDateTime => BIT_YEAR | BIT_MONTH | BIT_DAY | BIT_TIME,
        PlainYearMonth => BIT_YEAR | BIT_MONTH,
        PlainMonthDay => BIT_MONTH | BIT_DAY,
        Instant | ZonedDateTime => BIT_YEAR | BIT_MONTH | BIT_DAY | BIT_TIME,
        Duration => 0,
    }
}

/// ECMA-402 §11.5.5 / HandleDateTimeValue: throw a TypeError when the DTF's
/// explicit options have no field in common with the Temporal type's data model.
/// DTFs created with *no* options (defaults applied) skip the check — the spec
/// only applies to explicitly-constructed option sets.
fn validate_temporal_dtf_overlap(kind: crate::temporal::TemporalKind, obj: *const ObjectHeader) {
    let is_default = get_field(obj, KEY_DT_IS_DEFAULT).to_bits() == crate::value::TAG_TRUE;
    if is_default {
        return;
    }
    let dtf_mask = dtf_primary_mask(obj);
    if dtf_mask == 0 {
        return;
    }
    let type_mask = temporal_primary_mask(kind);
    if dtf_mask & type_mask == 0 {
        throw_type_error(
            "Intl.DateTimeFormat: the requested options have no overlap \
             with the Temporal type's data model",
        );
    }
}

// ---- Locale-aware date/time formatting (DTF and Temporal.toLocaleString) ---
use super::date_names::{MONTH_ABBR, MONTH_FULL, WEEKDAY_ABBR, WEEKDAY_FULL, WEEKDAY_NARROW};

/// Weekday index (0=Sunday…6=Saturday) from a UTC epoch-seconds value.
/// 1970-01-01 was Thursday = index 4.
fn weekday_index(secs: i64) -> usize {
    ((secs.div_euclid(86400) + 4).rem_euclid(7)) as usize
}

fn weekday_name(secs: i64, style: &str) -> String {
    let wi = weekday_index(secs);
    match style {
        "long" => WEEKDAY_FULL[wi].to_string(),
        "short" => WEEKDAY_ABBR[wi].to_string(),
        "narrow" => WEEKDAY_NARROW[wi].to_string(),
        _ => WEEKDAY_ABBR[wi].to_string(),
    }
}

/// `en` CLDR day-period boundaries (hour-granularity): morning covers
/// midnight through 11:00, noon is the 12:00 hour exactly, afternoon 13:00
/// through 17:00, evening 18:00 through 20:00, night 21:00 through 23:00.
/// `narrow` abbreviates only "noon" to "n" — the other four periods use the
/// same word in all three widths for `en`.
fn day_period_string(hour: u32, style: &str) -> &'static str {
    let wide = match hour {
        12 => "noon",
        13..=17 => "in the afternoon",
        18..=20 => "in the evening",
        21..=23 => "at night",
        _ => "in the morning",
    };
    if style == "narrow" && wide == "noon" {
        "n"
    } else {
        wide
    }
}

fn era_string(year: i32, style: &str) -> &'static str {
    // Proleptic Gregorian: year > 0 → AD, year <= 0 → BC.
    // "narrow": "A"/"B", "short": "AD"/"BC", "long": "Anno Domini"/"Before Christ"
    let is_ad = year > 0;
    match style {
        "narrow" => {
            if is_ad {
                "A"
            } else {
                "B"
            }
        }
        "long" => {
            if is_ad {
                "Anno Domini"
            } else {
                "Before Christ"
            }
        }
        _ => {
            if is_ad {
                "AD"
            } else {
                "BC"
            }
        }
    }
}

fn format_date_style(year: i32, month: u32, day: u32, secs: i64, style: &str) -> String {
    let mi = month.saturating_sub(1).min(11) as usize;
    match style {
        "short" => format!("{}/{}/{}", month, day, year),
        "medium" => format!("{} {}, {}", MONTH_ABBR[mi], day, year),
        "long" => format!("{} {}, {}", MONTH_FULL[mi], day, year),
        "full" => format!(
            "{}, {} {}, {}",
            WEEKDAY_FULL[weekday_index(secs)],
            MONTH_FULL[mi],
            day,
            year
        ),
        _ => format!("{}/{}/{}", month, day, year),
    }
}

/// Like `format_date_style` but for PlainYearMonth: omits the day field.
fn format_year_month_style(year: i32, month: u32, style: &str) -> String {
    let mi = month.saturating_sub(1).min(11) as usize;
    match style {
        "short" => format!("{}/{:02}", month, year.rem_euclid(100)),
        "medium" => format!("{} {}", MONTH_ABBR[mi], year),
        "long" | "full" => format!("{} {}", MONTH_FULL[mi], year),
        _ => format!("{}/{}", month, year),
    }
}

/// Like `format_date_style` but for PlainMonthDay: omits the year field.
fn format_month_day_style(month: u32, day: u32, style: &str) -> String {
    let mi = month.saturating_sub(1).min(11) as usize;
    match style {
        "short" => format!("{}/{}", month, day),
        "medium" => format!("{} {}", MONTH_ABBR[mi], day),
        "long" | "full" => format!("{} {}", MONTH_FULL[mi], day),
        _ => format!("{}/{}", month, day),
    }
}

fn format_time_12h(hour: u32, minute: u32, second: u32, inc_secs: bool) -> String {
    let (h, ampm) = if hour == 0 {
        (12u32, "AM")
    } else if hour < 12 {
        (hour, "AM")
    } else if hour == 12 {
        (12, "PM")
    } else {
        (hour - 12, "PM")
    };
    if inc_secs {
        format!("{}:{:02}:{:02} {}", h, minute, second, ampm)
    } else {
        format!("{}:{:02} {}", h, minute, ampm)
    }
}

fn format_time_24h(hour: u32, minute: u32, second: u32, inc_secs: bool) -> String {
    if inc_secs {
        format!("{:02}:{:02}:{:02}", hour, minute, second)
    } else {
        format!("{:02}:{:02}", hour, minute)
    }
}

fn format_time_style(hour: u32, minute: u32, second: u32, style: &str, use_24h: bool) -> String {
    let inc_secs = style != "short";
    if use_24h {
        format_time_24h(hour, minute, second, inc_secs)
    } else {
        format_time_12h(hour, minute, second, inc_secs)
    }
}

/// The `hour12` / `hourCycle` a Temporal value is formatted with. Node reads
/// an `hourCycle` option there only as a 12- or 24-hour clock and takes the
/// locale's own cycle of that kind (`h11` writes `12:30 AM` in `en-US`,
/// `午前0:30` in `ja`); a `-u-hc` keyword in the locale keeps its exact cycle,
/// and a `Date` keeps both.
fn temporal_hour_options(
    locale: &str,
    hour12: Option<bool>,
    hour_cycle: Option<String>,
    temporal: bool,
) -> (Option<bool>, Option<String>) {
    match hour_cycle {
        Some(hc)
            if temporal
                && hour12.is_none()
                && unicode_extension_keyword(locale, "hc").is_none() =>
        {
            let twelve = matches!(hc.as_str(), "h11" | "h12");
            match icu_full::resolved_hour_cycle(locale, Some(twelve), None) {
                Some(cycle) => (None, Some(cycle.to_string())),
                None => (Some(twelve), None),
            }
        }
        hc => (hour12, hc),
    }
}

/// The hour cycle the DateTimeFormat hand formatter draws: for a `Date`, the
/// one `resolvedOptions()` reports when the locale data resolves one. Temporal
/// values keep the explicit options, as their default parts draw a 12-hour
/// clock.
fn dtf_hour_cycle(
    locale: &str,
    hour12: Option<bool>,
    hour_cycle: Option<&str>,
    temporal: bool,
) -> &'static str {
    if let Some(hc) = icu_full::resolved_hour_cycle(locale, hour12, hour_cycle)
        && !temporal
    {
        return hc;
    }
    match (hour12, hour_cycle) {
        (Some(true), _) => "h12",
        (Some(false), _) => "h23",
        (None, Some("h11")) => "h11",
        (None, Some("h23")) => "h23",
        (None, Some("h24")) => "h24",
        _ => "h12",
    }
}

/// The hour field's value on `hour_cycle` (`h24` midnight is `24`, `h11`
/// noon is `0`).
fn cycle_hour(hour: u32, hour_cycle: &str) -> u32 {
    match hour_cycle {
        "h23" => hour,
        "h24" if hour == 0 => 24,
        "h24" => hour,
        "h11" => hour % 12,
        _ if hour % 12 == 0 => 12,
        _ => hour % 12,
    }
}

/// Resolve 24-hour-clock mode from hour12/hourCycle options.
fn resolve_24h(hour12: Option<bool>, hour_cycle: Option<&str>) -> bool {
    if let Some(h12) = hour12 {
        return !h12;
    }
    matches!(hour_cycle, Some("h23") | Some("h24"))
}

/// Format date+time components from the individual component options (no style).
/// Render the first `digits` (1..=3) of the sub-second millisecond fraction of
/// `ms`, zero-padded and truncated (round-down), for `fractionalSecondDigits`.
/// e.g. ms whose millisecond component is 234 → `"2"` / `"23"` / `"234"`.
fn fractional_seconds_str(ms: f64, digits: u8) -> String {
    // Millisecond-of-second in [0, 999]. `ms` may be negative (pre-epoch);
    // rem_euclid keeps the fraction non-negative and clock-aligned.
    let millis = (ms as i64).rem_euclid(1000) as u32;
    let three = format!("{:03}", millis);
    let n = (digits as usize).clamp(1, 3);
    three[..n].to_string()
}

#[allow(clippy::too_many_arguments)]
fn format_components(
    locale: &str,
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    secs: i64,
    ms: f64,
    year_opt: Option<&str>,
    month_opt: Option<&str>,
    day_opt: Option<&str>,
    hour_opt: Option<&str>,
    minute_opt: Option<&str>,
    second_opt: Option<&str>,
    weekday_opt: Option<&str>,
    era_opt: Option<&str>,
    day_period_opt: Option<&str>,
    fractional_digits: Option<u8>,
    hour_cycle: &str,
) -> String {
    let use_24h = matches!(hour_cycle, "h23" | "h24");
    let has_date = year_opt.is_some() || month_opt.is_some() || day_opt.is_some();
    let has_weekday = weekday_opt.is_some();
    let has_time = hour_opt.is_some()
        || minute_opt.is_some()
        || second_opt.is_some()
        || day_period_opt.is_some();

    // A date-only, name-bearing component set (a spelled month or a weekday)
    // localizes cleanly through icu4x — correct month/weekday names AND the
    // locale's field order (`5. Januar 2026`, `2026年1月5日`), which the numeric
    // hand assembly below can't do. icu returns None for numeric-only / narrow
    // combos, and we skip it when era/fractional-second options are in play
    // (unmodeled) or a time part is present (hour-cycle handling stays on the
    // fallback) — so those fall through unchanged.
    if (has_date || has_weekday)
        && !has_time
        && era_opt.is_none()
        && fractional_digits.is_none()
        && let Some(s) = icu_components(
            locale,
            year,
            month,
            day,
            DateOptions {
                year_opt,
                month_opt,
                day_opt,
                weekday_opt,
            },
        )
    {
        return s;
    }

    let date_part = if has_date {
        let has_m = month_opt.is_some();
        let has_d = day_opt.is_some();
        let has_y = year_opt.is_some();
        let fmt_month = match month_opt {
            Some("long") => MONTH_FULL[month.saturating_sub(1).min(11) as usize].to_string(),
            Some("short") | Some("narrow") => {
                MONTH_ABBR[month.saturating_sub(1).min(11) as usize].to_string()
            }
            Some("2-digit") => format!("{:02}", month),
            Some(_) => month.to_string(), // "numeric" or unrecognised
            None => String::new(),        // absent — do NOT leak the raw month
        };
        let fmt_day = match day_opt {
            Some("2-digit") => format!("{:02}", day),
            Some(_) => day.to_string(),
            None => String::new(),
        };
        let fmt_year = match year_opt {
            Some("2-digit") => format!("{:02}", year.rem_euclid(100)),
            Some(_) => year.to_string(),
            None => String::new(),
        };
        // Named-month styles (long/short/narrow) use word-first layout.
        // Numeric styles assemble the present fields with "/" separators —
        // only fields whose option is Some appear in the output.
        match month_opt {
            Some("long") | Some("short") | Some("narrow") => Some(match (has_d, has_y) {
                (true, true) => format!("{} {}, {}", fmt_month, fmt_day, fmt_year),
                (true, false) => format!("{} {}", fmt_month, fmt_day),
                (false, true) => format!("{} {}", fmt_month, fmt_year),
                (false, false) => fmt_month,
            }),
            _ => {
                // Build "M/D/YYYY" using only the fields that are present.
                let parts: Vec<&str> = [
                    if has_m { fmt_month.as_str() } else { "" },
                    if has_d { fmt_day.as_str() } else { "" },
                    if has_y { fmt_year.as_str() } else { "" },
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
                Some(parts.join("/"))
            }
        }
    } else {
        None
    };

    // The era belongs to the date (`1/1/1970 AD, 12:00 AM`), not after the time.
    let date_part = match (date_part, era_opt) {
        (Some(d), Some(era_s)) => Some(format!("{} {}", d, era_string(year, era_s))),
        (d, _) => d,
    };

    let time_part = if has_time {
        // Compose only the requested components, colon-joined. The hour appears
        // *only* when `hour` was requested — a `{minute, second}`-only DTF must
        // render `mm:ss`, never inject an hour or an AM/PM. `fractionalSecondDigits`
        // appends `.<n digits>` after the seconds (round-down / truncate).
        let inc_hour = hour_opt.is_some();
        let inc_secs = second_opt.is_some();
        let inc_mins = minute_opt.is_some() || inc_secs;
        // 12-hour clock only shows AM/PM alongside an hour; an explicit
        // `dayPeriod` option surfaces it independently.
        let ampm = if hour < 12 { "AM" } else { "PM" };
        let mut segs: Vec<String> = Vec::new();
        if inc_hour {
            let shown = cycle_hour(hour, hour_cycle);
            if use_24h || hour_opt == Some("2-digit") {
                segs.push(format!("{shown:02}"));
            } else {
                segs.push(shown.to_string());
            }
        }
        if inc_mins {
            segs.push(format!("{:02}", minute));
        }
        if inc_secs {
            let mut s = format!("{:02}", second);
            if let Some(digits) = fractional_digits {
                s.push('.');
                s.push_str(&fractional_seconds_str(ms, digits));
            }
            segs.push(s);
        }
        let base = segs.join(":");
        // Determine the trailing day-period label, if any.
        let suffix = if let Some(dp_s) = day_period_opt {
            Some(day_period_string(hour, dp_s).to_string())
        } else if inc_hour && !use_24h {
            Some(ampm.to_string())
        } else {
            None
        };
        Some(match (base.is_empty(), suffix) {
            (false, Some(sfx)) => format!("{} {}", base, sfx),
            (false, None) => base,
            (true, Some(sfx)) => sfx,
            // No component and no dayPeriod: fall back to a bare dayPeriod label.
            (true, None) => day_period_string(hour, "long").to_string(),
        })
    } else {
        None
    };

    // Weekday-only (no year/month/day/time fields): suppress the M/D/YYYY
    // fallback so the caller only sees the weekday name. For era-only or any
    // other no-field combination, keep the fallback so there's date context.
    let core = match (date_part, time_part) {
        (Some(d), Some(t)) => format!("{}, {}", d, t),
        (Some(d), None) => d,
        (None, Some(t)) => t,
        (None, None) => {
            if weekday_opt.is_some() {
                String::new()
            } else {
                format!("{}/{}/{}", month, day, year)
            }
        }
    };
    // Prepend weekday; if core is empty the weekday stands alone.
    let with_weekday = if let Some(wk_s) = weekday_opt {
        let wk = weekday_name(secs, wk_s);
        if core.is_empty() {
            wk
        } else {
            format!("{}, {}", wk, core)
        }
    } else {
        core
    };
    // Without a date field the era trails: after a weekday, or after the
    // fallback date string of an era-only DTF.
    if let Some(era_s) = era_opt {
        if !has_date && (weekday_opt.is_some() || !has_time) {
            format!("{} {}", with_weekday, era_string(year, era_s))
        } else {
            with_weekday
        }
    } else {
        with_weekday
    }
}

/// Format a millisecond timestamp using the options stored on a DTF instance.
fn format_ms_with_dtf_obj(
    obj: *const ObjectHeader,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> String {
    #[cfg(feature = "intl-full-data")]
    if let Some(parts) = icu_full::dtf_icu_parts(obj, ms, temporal_kind) {
        return icu_full::join_parts(parts);
    }
    let mut out = fallback_format_with_dtf_obj(obj, ms, temporal_kind);
    if let Some((literal, name)) = time_zone_name_suffix(obj, ms, temporal_kind) {
        out.push_str(literal);
        out.push_str(&name);
    }
    out
}

fn fallback_format_with_dtf_obj(
    obj: *const ObjectHeader,
    ms: f64,
    temporal_kind: Option<crate::temporal::TemporalKind>,
) -> String {
    use crate::temporal::TemporalKind::*;
    if let Some(parts) = icu_numeric_time_parts(obj, ms, temporal_kind) {
        return parts.into_iter().map(|(_, value)| value).collect();
    }
    let secs = dtf_zone_local_secs(obj, (ms as i64).div_euclid(1000), temporal_kind);
    let (year, month, day, hour, minute, second) = crate::date::timestamp_to_components(secs);

    let date_style = get_string_field(obj, KEY_DATE_STYLE);
    let time_style = get_string_field(obj, KEY_TIME_STYLE);
    let hour12_v = {
        let v = JSValue::from_bits(get_field(obj, KEY_HOUR12).to_bits());
        if v.is_bool() { Some(v.as_bool()) } else { None }
    };
    let hour_cycle = get_string_field(obj, KEY_HOUR_CYCLE);
    let locale = dtf_format_locale(obj);
    let (hour12_v, hour_cycle) =
        temporal_hour_options(&locale, hour12_v, hour_cycle, temporal_kind.is_some());
    let hour_cycle_eff = dtf_hour_cycle(
        &locale,
        hour12_v,
        hour_cycle.as_deref(),
        temporal_kind.is_some(),
    );
    let use_24h = matches!(hour_cycle_eff, "h23" | "h24");
    // The icu path receives the caller's explicit `hourCycle` / `hour12` verbatim
    // (both absent → icu applies its own CLDR locale default, matching Node);
    // it maps an explicit hourCycle to the exact clock family rather than
    // collapsing it through `use_24h`.
    // Route ordinary `Date`/`DateTime` styling through icu4x (byte-parity CLDR
    // patterns + locale-correct date⇄time separators). Temporal partials
    // (PlainYearMonth/MonthDay/Time) keep the bespoke formatters below.
    let use_icu = matches!(temporal_kind, None | Some(PlainDate) | Some(PlainDateTime));

    // When both dateStyle and timeStyle are set for a date-only or time-only
    // Temporal value, the spec says the inapplicable style is silently ignored.
    let (eff_date_style, eff_time_style) = match temporal_kind {
        Some(PlainDate | PlainYearMonth | PlainMonthDay) => {
            // Date-only: ignore timeStyle when dateStyle also set.
            if date_style.is_some() {
                (date_style.as_deref(), None)
            } else {
                (date_style.as_deref(), time_style.as_deref())
            }
        }
        Some(PlainTime) => {
            // Time-only: ignore dateStyle when timeStyle also set.
            if time_style.is_some() {
                (None, time_style.as_deref())
            } else {
                (date_style.as_deref(), time_style.as_deref())
            }
        }
        _ => (date_style.as_deref(), time_style.as_deref()),
    };

    match (eff_date_style, eff_time_style) {
        (Some(ds), Some(ts)) => icu_style(
            use_icu,
            &locale,
            CivilTime {
                year,
                month,
                day,
                hour,
                minute,
                second,
            },
            StyleOptions {
                date_style: Some(ds),
                time_style: Some(ts),
                hour_cycle: hour_cycle.as_deref(),
                hour12: hour12_v,
            },
        )
        .unwrap_or_else(|| {
            format!(
                "{}, {}",
                format_date_style(year, month, day, secs, ds),
                format_time_style(hour, minute, second, ts, use_24h),
            )
        }),
        (Some(ds), None) => match temporal_kind {
            Some(PlainYearMonth) => format_year_month_style(year, month, ds),
            Some(PlainMonthDay) => format_month_day_style(month, day, ds),
            _ => icu_style(
                use_icu,
                &locale,
                CivilTime {
                    year,
                    month,
                    day,
                    hour,
                    minute,
                    second,
                },
                StyleOptions {
                    date_style: Some(ds),
                    time_style: None,
                    hour_cycle: hour_cycle.as_deref(),
                    hour12: hour12_v,
                },
            )
            .unwrap_or_else(|| format_date_style(year, month, day, secs, ds)),
        },
        (None, Some(ts)) => icu_style(
            use_icu,
            &locale,
            CivilTime {
                year,
                month,
                day,
                hour,
                minute,
                second,
            },
            StyleOptions {
                date_style: None,
                time_style: Some(ts),
                hour_cycle: hour_cycle.as_deref(),
                hour12: hour12_v,
            },
        )
        .unwrap_or_else(|| format_time_style(hour, minute, second, ts, use_24h)),
        (None, None) => {
            let is_default = get_field(obj, KEY_DT_IS_DEFAULT).to_bits() == crate::value::TAG_TRUE;
            // Also treat DTFs that only have supplementary options (era, timeZoneName)
            // — no primary date/time fields — as needing Temporal-type-driven defaults.
            let no_primary = dtf_primary_mask(obj) == 0;
            // An Instant takes a Date's `any`/`all` defaults, date and time:
            // the same parts `formatToParts` builds, era included.
            if (is_default || no_primary) && temporal_kind == Some(Instant) {
                return fallback_parts_with_dtf_obj(obj, ms, temporal_kind)
                    .into_iter()
                    .map(|(_, value)| value)
                    .collect();
            }
            let (year_opt, month_opt, day_opt, hour_opt, minute_opt, second_opt) =
                if is_default || no_primary {
                    match temporal_kind {
                        Some(PlainDateTime) => (
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                        ),
                        Some(PlainTime) => (
                            None,
                            None,
                            None,
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                        ),
                        Some(PlainMonthDay) => (
                            None,
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                            None,
                            None,
                            None,
                        ),
                        Some(PlainYearMonth) => (
                            Some("numeric".to_string()),
                            Some("numeric".to_string()),
                            None,
                            None,
                            None,
                            None,
                        ),
                        _ => (
                            get_string_field(obj, KEY_YEAR),
                            get_string_field(obj, KEY_MONTH),
                            get_string_field(obj, KEY_DAY),
                            get_string_field(obj, KEY_HOUR),
                            get_string_field(obj, KEY_MINUTE),
                            get_string_field(obj, KEY_SECOND),
                        ),
                    }
                } else {
                    (
                        get_string_field(obj, KEY_YEAR),
                        get_string_field(obj, KEY_MONTH),
                        get_string_field(obj, KEY_DAY),
                        get_string_field(obj, KEY_HOUR),
                        get_string_field(obj, KEY_MINUTE),
                        get_string_field(obj, KEY_SECOND),
                    )
                };
            let weekday_opt = get_string_field(obj, KEY_WEEKDAY);
            let era_opt = get_string_field(obj, KEY_ERA);
            let day_period_opt = day_period::effective(
                get_string_field(obj, KEY_DAY_PERIOD),
                hour_opt.is_some(),
                hour_cycle_eff,
            );
            let fractional_digits =
                get_number_field(obj, KEY_FRACTIONAL).map(|n| (n as u8).clamp(1, 3));
            let has_date = [&year_opt, &month_opt, &day_opt, &weekday_opt, &era_opt]
                .iter()
                .any(|o| o.is_some());
            if let Some(parts) = day_period::flexible_parts(
                &locale,
                (hour, minute, second),
                [
                    hour_opt.as_deref(),
                    minute_opt.as_deref(),
                    second_opt.as_deref(),
                ],
                day_period_opt.as_deref(),
                hour_cycle_eff,
                has_date || fractional_digits.is_some(),
            ) {
                return parts.into_iter().map(|(_, value)| value).collect();
            }
            if let Some(parts) = dtf_icu_component_parts(
                &locale,
                (year, month, day),
                (hour, minute, second),
                [
                    year_opt.as_deref(),
                    month_opt.as_deref(),
                    day_opt.as_deref(),
                    weekday_opt.as_deref(),
                ],
                [
                    hour_opt.as_deref(),
                    minute_opt.as_deref(),
                    second_opt.as_deref(),
                ],
                era_opt.is_some() || day_period_opt.is_some() || fractional_digits.is_some(),
                (hour_cycle.as_deref(), hour12_v),
            ) {
                return parts.into_iter().map(|(_, value)| value).collect();
            }
            format_components(
                &locale,
                year,
                month,
                day,
                hour,
                minute,
                second,
                secs,
                ms,
                year_opt.as_deref(),
                month_opt.as_deref(),
                day_opt.as_deref(),
                hour_opt.as_deref(),
                minute_opt.as_deref(),
                second_opt.as_deref(),
                weekday_opt.as_deref(),
                era_opt.as_deref(),
                day_period_opt.as_deref(),
                fractional_digits,
                hour_cycle_eff,
            )
        }
    }
}

/// The component options `format` and `formatToParts` both send to icu4x:
/// none of `era`, `dayPeriod` or `fractionalSecondDigits` (icu4x models them
/// differently), and either date fields alone or time fields alone with a
/// `numeric` hour. icu4x's semantic date-with-time sets spell a short month
/// as digits (`05.01., 14:07` for Node's `5. Jan., 14:07`).
fn dtf_icu_component_parts(
    locale: &str,
    date: (i32, u32, u32),
    time: (u32, u32, u32),
    date_opts: [Option<&str>; 4],
    time_opts: [Option<&str>; 3],
    unmodeled: bool,
    (hour_cycle, hour12): (Option<&str>, Option<bool>),
) -> Option<Vec<(&'static str, String)>> {
    let has_date = date_opts.iter().any(Option::is_some);
    let has_time = time_opts.iter().any(Option::is_some);
    if unmodeled || (has_date && has_time) || !matches!(time_opts[0], None | Some("numeric")) {
        return None;
    }
    icu_component_parts(locale, date, time, date_opts, time_opts, hour_cycle, hour12)
}

/// Parse a raw option value as a string; treat `undefined`/`null` as absent.
fn opt_string(raw: f64) -> Option<String> {
    string_from_string_value(raw)
}

mod temporal;
pub(crate) use temporal::{TemporalLocaleCtx, temporal_locale_string, temporal_locale_string_at};
pub(super) mod range;
pub(crate) use range::*;

pub(crate) extern "C" fn date_time_format_resolved_options_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let obj = this_intl_object(this, "resolvedOptions", KIND_DATE_TIME);
    date_time_format_resolved_options_object(obj)
}

pub(crate) fn date_time_format_resolved_options_object(obj: *const ObjectHeader) -> f64 {
    let out = js_object_alloc(0, 16);
    // Properties are inserted in ECMA-402 resolvedOptions order
    // (resolvedOptions/order*.js asserts this): locale, calendar,
    // numberingSystem, timeZone, [hourCycle, hour12], the date/time components,
    // then [dateStyle, timeStyle]. Only requested components are emitted, so an
    // absent option is reported as a missing own property.
    set_field(
        out,
        "locale",
        string_value(&get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string())),
    );
    set_field(
        out,
        "calendar",
        string_value(&get_string_field(obj, KEY_CALENDAR).unwrap_or_else(|| "gregory".to_string())),
    );
    set_field(
        out,
        "numberingSystem",
        string_value(
            &get_string_field(obj, KEY_NUMBERING_SYSTEM).unwrap_or_else(|| "latn".to_string()),
        ),
    );
    set_field(
        out,
        "timeZone",
        string_value(
            &get_string_field(obj, KEY_TIME_ZONE)
                .unwrap_or_else(|| crate::date::host_time_zone_name().to_string()),
        ),
    );
    // hourCycle / hour12 surface only when the format has an hour field (an
    // `hour` option or a `timeStyle`). With CLDR data the cycle is the locale's
    // own (`en-US` h12, `en-DE`/`de`/`ja` h23) adjusted by hour12/hourCycle;
    // without it the default is the 12-hour clock (`h11` for `ja`, else `h12`).
    if get_string_field(obj, KEY_HOUR).is_some()
        || (cfg!(feature = "intl-full-data") && get_string_field(obj, KEY_TIME_STYLE).is_some())
    {
        let locale = get_string_field(obj, KEY_LOCALE).unwrap_or_default();
        let is_ja = locale == "ja" || locale.starts_with("ja-");
        let raw_h12 = {
            let v = JSValue::from_bits(get_field(obj, KEY_HOUR12).to_bits());
            if v.is_bool() { Some(v.as_bool()) } else { None }
        };
        let raw_hc = get_string_field(obj, KEY_HOUR_CYCLE);
        let default_12h = if is_ja { "h11" } else { "h12" };
        let cldr = icu_full::resolved_hour_cycle(&locale, raw_h12, raw_hc.as_deref());
        let (hc, h12): (&str, bool) = if let Some(hc) = cldr {
            (hc, matches!(hc, "h11" | "h12"))
        } else if let Some(h12) = raw_h12 {
            if h12 {
                (default_12h, true)
            } else {
                ("h23", false)
            }
        } else if let Some(ref hc) = raw_hc {
            (hc.as_str(), hc == "h11" || hc == "h12")
        } else {
            (default_12h, true)
        };
        set_field(out, "hourCycle", string_value(hc));
        set_field(out, "hour12", bool_value(h12));
    }
    for (key, name) in [
        (KEY_WEEKDAY, "weekday"),
        (KEY_ERA, "era"),
        (KEY_YEAR, "year"),
        (KEY_MONTH, "month"),
        (KEY_DAY, "day"),
        (KEY_DAY_PERIOD, "dayPeriod"),
        (KEY_HOUR, "hour"),
        (KEY_MINUTE, "minute"),
        (KEY_SECOND, "second"),
    ] {
        if let Some(value) = get_string_field(obj, key) {
            set_field(out, name, string_value(&value));
        }
    }
    if let Some(n) = get_number_field(obj, KEY_FRACTIONAL) {
        set_field(out, "fractionalSecondDigits", n);
    }
    if let Some(value) = get_string_field(obj, KEY_TIME_ZONE_NAME) {
        set_field(out, "timeZoneName", string_value(&value));
    }
    if let Some(value) = get_string_field(obj, KEY_DATE_STYLE) {
        set_field(out, "dateStyle", string_value(&value));
    }
    if let Some(value) = get_string_field(obj, KEY_TIME_STYLE) {
        set_field(out, "timeStyle", string_value(&value));
    }
    js_nanbox_pointer(out as i64)
}

pub(crate) fn swedish_collation_key(s: &str) -> Vec<u32> {
    s.chars()
        .flat_map(|ch| {
            let lower = ch.to_lowercase().next().unwrap_or(ch);
            let rank = match lower {
                'a'..='z' => lower as u32,
                '\u{00e5}' => ('z' as u32) + 1,
                '\u{00e4}' => ('z' as u32) + 2,
                '\u{00f6}' => ('z' as u32) + 3,
                other => other as u32,
            };
            [rank]
        })
        .collect()
}

/// Normalize to NFD so canonically-equivalent strings (e.g. `"ö"` precomposed
/// vs. `"ö"` decomposed) collate equal — the ECMA-402 requirement that
/// `Collator.compare` treats canonical equivalents as 0 (canonically-equivalent
/// -strings.js). Without `string-normalize` this is an identity passthrough, so
/// the precomposed/decomposed pair still compares unequal (best effort).
use crate::string::normalize_hooked::{base_collation_key, collation_normalize};

fn locale_base_name(locale: &str) -> String {
    locale
        .split('-')
        .take_while(|part| part.len() != 1)
        .collect::<Vec<_>>()
        .join("-")
}

fn supports_collation(locale: &str, collation: &str) -> bool {
    #[cfg(feature = "intl-collation")]
    return super::collator_locale::supports(locale, collation);
    #[cfg(not(feature = "intl-collation"))]
    return collation == "eor"
        || (collation == "phonebk" && (locale == "de" || locale.starts_with("de-")));
}

/// Resolve Collator's relevant Unicode extension keys. Unsupported/irrelevant
/// keys and attributes are removed from the resolved locale; an explicit
/// supported option overrides the extension, while an unsupported option does
/// not displace a supported extension value.
pub(crate) fn resolve_collator_locale(
    requested: &str,
    collation_option: Option<String>,
    numeric_option: Option<bool>,
    case_first_option: Option<String>,
    usage: &str,
) -> (String, String, bool, String) {
    let base = locale_base_name(requested);
    // ICU's collation data locale (`en-GB` → `en`), as V8 reports it.
    #[cfg(feature = "intl-collation")]
    let base = super::collator_locale::data_locale(&base);
    let ext_collation =
        unicode_extension_keyword(requested, "co").filter(|value| supports_collation(&base, value));
    let effective_collation = collation_option
        .filter(|value| supports_collation(&base, value))
        .or_else(|| ext_collation.clone())
        .unwrap_or_else(|| default_collation(&base).to_string());

    let ext_numeric =
        unicode_extension_keyword(requested, "kn").and_then(|value| match value.as_str() {
            "" | "true" => Some(true),
            "false" => Some(false),
            _ => None,
        });
    let effective_numeric = numeric_option.or(ext_numeric).unwrap_or(false);
    let ext_case_first = unicode_extension_keyword(requested, "kf")
        .filter(|value| ["upper", "lower", "false"].contains(&value.as_str()));
    let effective_case_first = case_first_option
        .clone()
        .or_else(|| ext_case_first.clone())
        .unwrap_or_else(|| default_case_first(&base, usage).to_string());

    let mut keywords: Vec<(&str, String)> = Vec::new();
    // V8 (ICU data) also reports a supported `collation` *option* as a `co`
    // keyword (`{collation: "phonebk"}` → `de-u-co-phonebk`).
    let option_collation = cfg!(feature = "intl-collation")
        && effective_collation != default_collation(&base)
        && effective_collation != "default";
    if ext_collation.as_deref() == Some(effective_collation.as_str()) || option_collation {
        keywords.push(("co", effective_collation.clone()));
    }
    if ext_case_first.as_deref() == Some(effective_case_first.as_str()) {
        keywords.push(("kf", effective_case_first.clone()));
    }
    if ext_numeric == Some(effective_numeric) {
        keywords.push((
            "kn",
            if effective_numeric { "" } else { "false" }.to_string(),
        ));
    }
    let resolved_locale = if keywords.is_empty() {
        base
    } else {
        let mut locale = format!("{base}-u");
        for (key, value) in keywords {
            locale.push('-');
            locale.push_str(key);
            if !value.is_empty() {
                locale.push('-');
                locale.push_str(&value);
            }
        }
        locale
    };
    (
        resolved_locale,
        effective_collation,
        effective_numeric,
        effective_case_first,
    )
}

/// The tailoring's default collation type (`zh` → `pinyin`) with ICU data.
fn default_collation(base: &str) -> &'static str {
    #[cfg(feature = "intl-collation")]
    return super::collator_locale::default_type(base);
    #[cfg(not(feature = "intl-collation"))]
    {
        let _ = base;
        "default"
    }
}

/// The collator's own `caseFirst` default: the standard tailoring's for
/// `usage: "sort"`, the search tailoring's for `usage: "search"`.
fn default_case_first(base: &str, usage: &str) -> &'static str {
    #[cfg(feature = "intl-collation")]
    return if usage == "search" {
        compare::search_tailoring_defaults(base).0
    } else {
        super::collator_locale::default_case_first(base)
    };
    #[cfg(not(feature = "intl-collation"))]
    {
        let _ = (base, usage);
        "false"
    }
}

/// The collator's own `ignorePunctuation` default (alternate = shifted): only
/// the Thai standard tailoring sets it; no search tailoring does.
pub(crate) fn default_ignore_punctuation(locale: &str, usage: &str) -> bool {
    if usage == "search" {
        #[cfg(feature = "intl-collation")]
        return compare::search_tailoring_defaults(&locale_base_name(locale)).1;
        #[cfg(not(feature = "intl-collation"))]
        return false;
    }
    locale == "th" || locale.starts_with("th-")
}

fn german_phonebook_key(s: &str) -> String {
    let mut out = String::new();
    for ch in collation_normalize(s).chars() {
        match ch.to_lowercase().next().unwrap_or(ch) {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            other => out.push_str(&base_collation_key(&other.to_string(), false)),
        }
    }
    out
}

/// `GetOption(options, key, "string", allowed, undefined)` for a Collator string
/// option: only `undefined` selects the default (absent); every other value —
/// `null` included — is coerced via `ToString` and rejected with a RangeError
/// when it is not in `allowed`.
fn collator_enum_option(options: f64, key: &str, allowed: &[&str]) {
    if let Some(value) = get_option_string(options, key)
        && !allowed.contains(&value.as_str())
    {
        throw_range_error(&format!(
            "Value {value} out of range for Intl.Collator options property {key}"
        ));
    }
}

/// `InitializeCollator` option reads for `String.prototype.localeCompare`, run
/// for their observable throwing side effects; Perry's collation is otherwise
/// locale-neutral, so only the resolved `numeric` flag is returned (the other
/// values are discarded). `CoerceOptionsToObject` returns an empty bag for `undefined` and
/// otherwise `ToObject`s the argument — which wraps primitives (numbers, strings,
/// booleans, bigints) rather than throwing, and only rejects `null`. Each
/// `GetOption` then runs in spec order so the first invalid option is the one
/// that throws; a primitive/array/function argument simply has no matching own
/// properties, so every read is absent and nothing throws.
pub(super) fn resolve_collator_options(options: &crate::gc::RuntimeHandle<'_>) -> bool {
    // Every GetOption can run a getter that moves the options object: re-read
    // the rooted value for each read.
    let options = &options;
    let js = JSValue::from_bits((options.get_nanbox_f64()).to_bits());
    if js.is_undefined() {
        return false;
    }
    // CoerceOptionsToObject delegates to ToObject, which throws only for `null`
    // (`undefined` handled above). A wrapped primitive exposes no option props,
    // so `get_option_*` reads below return `undefined` and never throw.
    if js.is_null() {
        throw_type_error("Cannot convert undefined or null to object");
    }
    collator_enum_option(options.get_nanbox_f64(), "usage", &["sort", "search"]);
    collator_enum_option(
        options.get_nanbox_f64(),
        "localeMatcher",
        &["lookup", "best fit"],
    );
    // `collation` (string, no enum), `numeric` / `ignorePunctuation` (boolean via
    // ToBoolean) never throw for an in-range value; read them so the GetOption
    // getter sequence still matches, but coerce a Symbol `collation` per ToString.
    let _ = get_option_string(options.get_nanbox_f64(), "collation");
    // GetOption(options, "numeric", boolean): read once here and handed back, so
    // the comparison never re-reads the getter.
    let numeric =
        crate::value::js_is_truthy(get_option_value(options.get_nanbox_f64(), "numeric")) != 0;
    collator_enum_option(
        options.get_nanbox_f64(),
        "caseFirst",
        &["upper", "lower", "false"],
    );
    collator_enum_option(
        options.get_nanbox_f64(),
        "sensitivity",
        &["base", "accent", "case", "variant"],
    );
    let _ = get_option_value(options.get_nanbox_f64(), "ignorePunctuation");
    numeric
}

pub(crate) extern "C" fn collator_bound_compare_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    left: f64,
    right: f64,
) -> f64 {
    let obj = captured_intl_object(closure, "compare", KIND_COLLATOR);
    collator_compare_object(obj, left, right)
}

/// `get Intl.Collator.prototype.compare` — validate the receiver and return its
/// stable [[BoundCompare]] function. The constructor gives that function the
/// anonymous built-in shape required by ECMA-402 (`name: ""`, `length: 2`).
pub(crate) extern "C" fn collator_compare_getter_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let obj = this_intl_object(this, "compare", KIND_COLLATOR);
    get_field(obj, KEY_COL_BOUND_COMPARE)
}

/// Strip the code points a UCA `ignorePunctuation` collator treats as ignorable
/// — whitespace and punctuation — so e.g. `compare("", " ")` and
/// `compare("", "*")` are 0 (compare/ignorePunctuation.js).
fn strip_ignorable_punctuation(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !is_punctuation(*c))
        .collect()
}

fn is_punctuation(c: char) -> bool {
    // ASCII punctuation plus an explicit set of Unicode punctuation code points,
    // deliberately NOT whole Latin-1 ranges — those contain letters/numbers
    // (`ª` U+00AA, `µ` U+00B5, `º` U+00BA, the `¹²³` superscripts, `¼½¾`
    // fractions) that must not be stripped or distinct strings would compare
    // equal. The General Punctuation block (U+2000–U+206F) and CJK punctuation
    // (U+3000–U+303F) are all punctuation/spaces and are safe as ranges.
    c.is_ascii_punctuation()
        || matches!(c,
            '\u{00A1}' | '\u{00A7}' | '\u{00AB}' | '\u{00B6}' | '\u{00B7}'
            | '\u{00BB}' | '\u{00BF}'
            | '\u{2000}'..='\u{206F}'
            | '\u{3000}'..='\u{303F}')
}

#[cfg(feature = "intl-collation")]
mod config;
#[cfg(feature = "intl-collation")]
pub(crate) use config::{locale_compare_with_config, pack_locale_compare_config};

pub(crate) fn collator_compare_object(obj: *const ObjectHeader, left: f64, right: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_const_ptr(obj);
    let left = scope.root_nanbox_f64(left);
    let right = scope.root_nanbox_f64(right);

    // Snapshot every immutable collator slot before ToString can invoke user
    // code and move the instance. Re-read the rooted object for every access.
    let options = CollatorCompareOptions {
        locale: get_string_field_from_raw_handle(&obj, KEY_LOCALE)
            .unwrap_or_else(|| "en-US".to_string()),
        usage: get_string_field_from_raw_handle(&obj, KEY_COL_USAGE)
            .unwrap_or_else(|| "sort".to_string()),
        collation: get_string_field_from_raw_handle(&obj, KEY_COL_COLLATION)
            .unwrap_or_else(|| "default".to_string()),
        sensitivity: get_string_field_from_raw_handle(&obj, KEY_COL_SENSITIVITY)
            .unwrap_or_else(|| "variant".to_string()),
        numeric: get_field_from_raw_handle(&obj, KEY_COL_NUMERIC).to_bits()
            == crate::value::TAG_TRUE,
        case_first: get_string_field_from_raw_handle(&obj, KEY_COL_CASE_FIRST)
            .unwrap_or_else(|| "false".to_string()),
        ignore_punctuation: get_field_from_raw_handle(&obj, KEY_COL_IGNORE_PUNCT).to_bits()
            == crate::value::TAG_TRUE,
    };
    // ICU compares the UTF-16 strings, lone surrogates included, so the
    // WTF-8 payloads go to the collator as they are (a lossy `String` would
    // turn every lone surrogate into U+FFFD).
    #[cfg(feature = "intl-collation")]
    {
        let l = value_to_wtf8(left.get_nanbox_f64());
        let r = value_to_wtf8(right.get_nanbox_f64());
        return match compare::locale_compare_order(&options, &l, &r) {
            std::cmp::Ordering::Less => -1.0,
            std::cmp::Ordering::Equal => 0.0,
            std::cmp::Ordering::Greater => 1.0,
        };
    }
    let (mut l, mut r) = (
        value_to_string(left.get_nanbox_f64()),
        value_to_string(right.get_nanbox_f64()),
    );
    // ICU collation handles ignorePunctuation itself (alternate = shifted).
    if options.ignore_punctuation && !cfg!(feature = "intl-collation") {
        l = strip_ignorable_punctuation(&l);
        r = strip_ignorable_punctuation(&r);
    }
    match collator_compare_order(&options, &l, &r) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    }
}

pub(crate) extern "C" fn collator_resolved_options_thunk(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let obj = this_intl_object(this, "resolvedOptions", KIND_COLLATOR);
    collator_resolved_options_object(obj)
}

pub(crate) fn collator_resolved_options_object(obj: *const ObjectHeader) -> f64 {
    let out = js_object_alloc(0, 7);
    // Property insertion order matches ECMA-402 (resolvedOptions/order.js):
    // locale, usage, sensitivity, ignorePunctuation, collation, numeric, caseFirst.
    set_field(
        out,
        "locale",
        string_value(&get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string())),
    );
    set_field(
        out,
        "usage",
        string_value(&get_string_field(obj, KEY_COL_USAGE).unwrap_or_else(|| "sort".to_string())),
    );
    set_field(
        out,
        "sensitivity",
        string_value(
            &get_string_field(obj, KEY_COL_SENSITIVITY).unwrap_or_else(|| "variant".to_string()),
        ),
    );
    set_field(
        out,
        "ignorePunctuation",
        bool_value(get_field(obj, KEY_COL_IGNORE_PUNCT).to_bits() == crate::value::TAG_TRUE),
    );
    set_field(
        out,
        "collation",
        string_value(
            &get_string_field(obj, KEY_COL_COLLATION).unwrap_or_else(|| "default".to_string()),
        ),
    );
    set_field(
        out,
        "numeric",
        bool_value(get_field(obj, KEY_COL_NUMERIC).to_bits() == crate::value::TAG_TRUE),
    );
    set_field(
        out,
        "caseFirst",
        string_value(
            &get_string_field(obj, KEY_COL_CASE_FIRST).unwrap_or_else(|| "false".to_string()),
        ),
    );
    js_nanbox_pointer(out as i64)
}

#[cfg(test)]
mod collator_compare_tests {
    use super::*;

    /// UTF-16 code units -> the WTF-8 payload Perry stores for them.
    #[cfg(feature = "intl-collation")]
    fn wtf8(units: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        for unit in char::decode_utf16(units.iter().copied()) {
            let cp = match unit {
                Ok(c) => u32::from(c),
                Err(e) => u32::from(e.unpaired_surrogate()),
            };
            if cp < 0x80 {
                out.push(cp as u8);
            } else if cp < 0x800 {
                out.extend([0xC0 | (cp >> 6) as u8, 0x80 | (cp & 0x3F) as u8]);
            } else if cp < 0x1_0000 {
                out.extend([
                    0xE0 | (cp >> 12) as u8,
                    0x80 | ((cp >> 6) & 0x3F) as u8,
                    0x80 | (cp & 0x3F) as u8,
                ]);
            } else {
                out.extend([
                    0xF0 | (cp >> 18) as u8,
                    0x80 | ((cp >> 12) & 0x3F) as u8,
                    0x80 | ((cp >> 6) & 0x3F) as u8,
                    0x80 | (cp & 0x3F) as u8,
                ]);
            }
        }
        out
    }

    /// ICU4C (V8) collates an unpaired surrogate as the unassigned-implicit
    /// CE of its own code point; ICU4X would see U+FFFD. Expected signs are
    /// Node v26.8.1 (ICU 78.3): `[default, {sensitivity:"base"},
    /// new Intl.Collator("de", {usage:"search"})]`.
    #[cfg(feature = "intl-collation")]
    #[test]
    fn lone_surrogates_collate_as_implicit_code_points_like_icu4c() {
        use std::cmp::Ordering::{Equal as E, Greater as G, Less as L};
        let cases: &[(&[u16], &[u16], [std::cmp::Ordering; 3])] = &[
            (&[0xD800], &[0xDC00], [L, L, L]),
            (&[0xD800], &[0xE000], [L, L, L]),
            (&[0xD800], &[0xFFFD], [L, L, L]),
            (&[0xDFFF], &[0xE000], [L, L, L]),
            (&[0x0378], &[0xD800], [L, L, L]),
            (&[0xD800], &[0xFFF0], [L, L, L]),
            (&[0xD800], &[0xDB80, 0xDC00], [L, L, L]), // U+F0000
            (&[0xDC00], &[0xD900, 0xDC00], [L, L, L]), // U+50000
            (&[0x61, 0xD800, 0x62], &[0x61, 0xDC00, 0x61], [L, L, L]),
            (&[0xD800, 0xE9], &[0xD800, 0x65], [G, E, G]),
            (&[0xD800, 0x41], &[0xD800, 0x61], [G, E, G]),
            (&[0xD800], &[0xD840, 0xDC00], [G, G, G]), // U+20000
            (&[0xD800], &[0x4E00], [G, G, G]),
            (&[0xE000, 0xD800], &[0xE000, 0xDBFF], [L, L, L]),
            (&[0xDBFF, 0xDFFD], &[0xDC00], [G, G, G]), // U+10FFFD
            (&[0xD800], &[0xFFFF], [L, L, L]),
            (&[0x78, 0xD800], &[0x78], [G, G, G]),
            (&[0xD800], &[0xD800], [E, E, E]),
        ];
        let mut base = options(false, "false");
        base.sensitivity = "base".to_string();
        let mut search = options(false, "false");
        search.locale = "de".to_string();
        search.usage = "search".to_string();
        let configs = [options(false, "false"), base, search];
        for (a, b, expected) in cases {
            for (config, want) in configs.iter().zip(expected) {
                assert_eq!(
                    compare::locale_compare_order(config, &wtf8(a), &wtf8(b)),
                    *want,
                    "{a:x?} vs {b:x?} ({} {} {})",
                    config.locale,
                    config.usage,
                    config.sensitivity
                );
                assert_eq!(
                    compare::locale_compare_order(config, &wtf8(b), &wtf8(a)),
                    want.reverse(),
                    "{b:x?} vs {a:x?}"
                );
            }
        }
    }

    fn options(numeric: bool, case_first: &str) -> CollatorCompareOptions {
        CollatorCompareOptions {
            locale: "en".to_string(),
            usage: "sort".to_string(),
            collation: "default".to_string(),
            sensitivity: "variant".to_string(),
            numeric,
            case_first: case_first.to_string(),
            ignore_punctuation: false,
        }
    }

    #[test]
    fn numeric_option_compares_digit_runs_by_value() {
        assert_eq!(
            collator_compare_order(&options(false, "false"), "10", "9"),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            collator_compare_order(&options(true, "false"), "10", "9"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            collator_compare_order(&options(true, "false"), "2", "02"),
            std::cmp::Ordering::Equal
        );
    }

    #[test]
    fn case_first_option_changes_case_tie_breaking() {
        assert_eq!(
            collator_compare_order(&options(false, "upper"), "A", "a"),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            collator_compare_order(&options(false, "lower"), "A", "a"),
            std::cmp::Ordering::Greater
        );
    }
}
