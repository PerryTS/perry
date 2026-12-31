//! The slots of a DateTimeFormat, read once (see [`crate::intl::kept`]).

use super::*;
#[cfg(feature = "intl-datetime")]
use std::cell::RefCell;
use std::rc::Rc;

pub(super) struct DtfSlots {
    /// The slots that hold a string.
    texts: Vec<(&'static str, String)>,
    pub(super) fractional: Option<f64>,
    pub(super) hour12: Option<bool>,
    /// Built without a style and without a field.
    pub(super) is_default: bool,
    /// The compiled patterns, by the kind of value that they write.
    #[cfg(feature = "intl-datetime")]
    pub(super) plans: RefCell<Vec<plan::OfKind>>,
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
            DtfSlots::new(
                TEXTS
                    .into_iter()
                    .filter_map(|key| Some((key, get_string_field_from_raw_handle(slots, key)?)))
                    .collect(),
                fractional.map(|v| v.to_number()),
                flag(KEY_HOUR12),
                flag(KEY_DT_IS_DEFAULT) == Some(true),
            )
        })
    })
}

impl DtfSlots {
    pub(super) fn new(
        texts: Vec<(&'static str, String)>,
        fractional: Option<f64>,
        hour12: Option<bool>,
        is_default: bool,
    ) -> Self {
        let mut read = Self {
            texts,
            fractional,
            hour12,
            is_default,
            #[cfg(feature = "intl-datetime")]
            plans: RefCell::new(Vec::new()),
            format_locale: String::new(),
        };
        read.format_locale = dtf_format_locale(&read);
        read
    }

    pub(super) fn text(&self, key: &str) -> Option<&str> {
        self.texts
            .iter()
            .find(|(held, _)| *held == key)
            .map(|(_, text)| text.as_str())
    }
}
