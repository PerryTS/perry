//! The slots of a DateTimeFormat as the fields that `icu_dtf` writes, for each
//! kind of value: a Temporal value writes only the fields that it has.

use super::*;
use crate::intl::icu_dtf::{self, Fields, Moment, Plan};
use crate::temporal::TemporalKind;
use std::rc::Rc;

/// The pattern for one kind of value, `None` when the parts are hand-made.
pub(super) type OfKind = (Option<TemporalKind>, Option<Rc<Plan>>);

/// The pattern letters of the fields that a Temporal value has.
fn letters_of(kind: Option<TemporalKind>) -> Option<&'static str> {
    Some(match kind? {
        TemporalKind::PlainDate => "GyMLdEc",
        TemporalKind::PlainTime => "aBhHKkmsS",
        TemporalKind::PlainDateTime => "GyMLdEcaBhHKkmsS",
        TemporalKind::PlainYearMonth => "GyML",
        TemporalKind::PlainMonthDay => "MLd",
        _ => "GyMLdEcaBhHKkmsSzOv",
    })
}

/// Whether a Temporal value of this kind writes the era that the format asks for.
pub(super) fn writes_era(kind: Option<TemporalKind>, obj: &DtfSlots) -> bool {
    obj.text(KEY_ERA).is_some() && letters_of(kind).is_some_and(|all| all.contains('G'))
}

fn find(
    obj: &DtfSlots,
    kind: Option<TemporalKind>,
    added: Option<&'static str>,
) -> Option<Rc<Plan>> {
    // A Temporal value without a field of its own writes all that it has. An
    // era is such a field, also beside the fields a format has by default.
    let own_era = writes_era(kind, obj);
    let defaults = kind.is_some() && !own_era && (obj.is_default || dtf_primary_mask(obj) == 0);
    let only = letters_of(kind).filter(|_| !defaults);
    let has = |letter: char| letters_of(kind).is_none_or(|all| all.contains(letter));
    let field = |letter: char, key: &str| {
        obj.text(key)
            .or_else(|| (defaults && "yMdhms".contains(letter)).then_some("numeric"))
            .filter(|_| !defaults || has(letter))
            .filter(|_| !(own_era && obj.is_default && "yMdhms".contains(letter)))
    };
    let locale = obj.format_locale.as_str();
    let (date_style, time_style) = (obj.text(KEY_DATE_STYLE), obj.text(KEY_TIME_STYLE));
    let fields = if date_style.is_some() || time_style.is_some() {
        Fields {
            date_style,
            time_style,
            only,
            ..Fields::default()
        }
    } else {
        Fields {
            weekday: field('E', KEY_WEEKDAY),
            era: field('G', KEY_ERA),
            year: field('y', KEY_YEAR),
            month: field('M', KEY_MONTH),
            day: field('d', KEY_DAY),
            day_period: field('B', KEY_DAY_PERIOD),
            hour: field('h', KEY_HOUR),
            minute: field('m', KEY_MINUTE),
            second: field('s', KEY_SECOND),
            fraction: obj
                .fractional
                .filter(|_| !defaults || has('S'))
                .map(|digits| (digits as u8).clamp(1, 3)),
            zone: field('z', KEY_TIME_ZONE_NAME),
            only,
            ..Fields::default()
        }
    };
    // Beside no hour of the format's own its clock does not count.
    let of_locale = unicode_extension_keyword(locale, "hc");
    let (hour12, hour_cycle) = if defaults {
        (None, of_locale.as_deref())
    } else {
        temporal_hour_options(locale, obj.hour12, obj.text(KEY_HOUR_CYCLE), kind.is_some())
    };
    let cycle = icu_dtf::resolve_hour_cycle(locale, hour12, hour_cycle);
    let fields = Fields {
        added,
        own_hour: defaults,
        ..fields
    };
    icu_dtf::plan(locale, &fields, cycle)
}

/// The pattern that a value is written with.
pub(super) fn of(obj: &DtfSlots, kind: Option<TemporalKind>) -> Option<Rc<Plan>> {
    let kept = obj
        .plans
        .borrow()
        .iter()
        .find(|(of, _)| *of == kind)
        .cloned();
    match kept {
        Some((_, plan)) => plan,
        None => {
            let plan = find(obj, kind, None);
            obj.plans.borrow_mut().push((kind, plan.clone()));
            plan
        }
    }
}

/// The typed parts of a value. `None` in another calendar than the Gregorian.
pub(super) fn parts(
    obj: &DtfSlots,
    ms: f64,
    kind: Option<TemporalKind>,
) -> Option<Vec<(&'static str, String)>> {
    write(&*of(obj, kind)?, obj, ms, kind)
}

/// [`parts`] with the date fields `added`, for an endpoint of a range whose
/// ends the fields of the format do not tell apart.
pub(super) fn parts_with(
    obj: &DtfSlots,
    ms: f64,
    kind: Option<TemporalKind>,
    added: &'static str,
) -> Option<Vec<(&'static str, String)>> {
    write(&*find(obj, kind, Some(added))?, obj, ms, kind)
}

fn write(
    plan: &Plan,
    obj: &DtfSlots,
    ms: f64,
    kind: Option<TemporalKind>,
) -> Option<Vec<(&'static str, String)>> {
    let utc = (ms as i64).div_euclid(1000);
    let (year, month, day, hour, minute, second) =
        crate::date::timestamp_to_components(dtf_zone_local_secs(obj, utc, kind));
    let moment = Moment {
        date: (year, month as u8, day as u8),
        time: (hour as u8, minute as u8, second as u8),
        millis: (ms as i64).rem_euclid(1000) as u32,
    };
    let zone = obj
        .text(KEY_TIME_ZONE)
        .unwrap_or_else(|| crate::date::host_time_zone_name());
    plan.parts(&obj.format_locale, moment, |style| {
        zone_label(&obj.format_locale, zone, utc, style)
    })
}
