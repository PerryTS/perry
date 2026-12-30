//! The slots of a DateTimeFormat, read once (see [`crate::intl::kept`]).

use super::*;
use std::rc::Rc;

pub(super) struct DtfSlots {
    /// The slots that hold a string.
    texts: Vec<(&'static str, String)>,
    pub(super) fractional: Option<f64>,
    pub(super) hour12: Option<bool>,
    /// Built without a style and without a field.
    pub(super) is_default: bool,
    /// The locale the fields are drawn in (see [`dtf_format_locale`]).
    pub(super) format_locale: String,
}

const TEXTS: [&str; 17] = [
    KEY_LOCALE,
    KEY_CALENDAR,
    KEY_NUMBERING_SYSTEM,
    KEY_HOUR_CYCLE,
    KEY_TIME_ZONE,
    KEY_WEEKDAY,
    KEY_ERA,
    KEY_YEAR,
    KEY_MONTH,
    KEY_DAY,
    KEY_DAY_PERIOD,
    KEY_HOUR,
    KEY_MINUTE,
    KEY_SECOND,
    KEY_TIME_ZONE_NAME,
    KEY_DATE_STYLE,
    KEY_TIME_STYLE,
];

crate::perry_thread_local! {
    static KEPT: kept::Table<DtfSlots> = const { kept::Table::new() };
}

/// The slots of the DateTimeFormat that keeps them in `obj`.
pub(super) fn dtf_slots(obj: *const ObjectHeader) -> Rc<DtfSlots> {
    KEPT.with(|kept| {
        kept.of(obj, |slots| {
            let value = |key| JSValue::from_bits(get_field_from_raw_handle(slots, key).to_bits());
            let flag = |key| {
                Some(value(key))
                    .filter(JSValue::is_bool)
                    .map(|v| v.as_bool())
            };
            let fractional = Some(value(KEY_FRACTIONAL)).filter(|v| !v.is_undefined());
            let mut read = DtfSlots {
                texts: TEXTS
                    .into_iter()
                    .filter_map(|key| Some((key, get_string_field_from_raw_handle(slots, key)?)))
                    .collect(),
                fractional: fractional.map(|v| v.to_number()),
                hour12: flag(KEY_HOUR12),
                is_default: flag(KEY_DT_IS_DEFAULT) == Some(true),
                format_locale: String::new(),
            };
            read.format_locale = dtf_format_locale(&read);
            read
        })
    })
}

impl DtfSlots {
    pub(super) fn text(&self, key: &str) -> Option<&str> {
        self.texts
            .iter()
            .find(|(held, _)| *held == key)
            .map(|(_, text)| text.as_str())
    }
}
