//! Patterns that were found for a locale and a set of fields, compiled and
//! kept: finding one reads the CLDR rows of every candidate skeleton, and a
//! program formats many values with one format.

use super::*;
use icu_calendar::Gregorian;
use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use writeable::TryWriteable;

/// A program with more formats than this finds their patterns again.
const MOST: usize = 128;

/// What a pattern was looked up by.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub locale: String,
    /// Year, month and day, or hour, minute and second.
    pub widths: [usize; 3],
    /// The hour cycle and the use of a time, `None` for a date.
    pub time: Option<(HourCycle, bool, TimeUse)>,
    /// A date looked up again by the fields of the pattern first found.
    pub again: bool,
}

pub(super) struct Kept {
    pattern: DateTimePattern,
    names: RefCell<FixedCalendarDateTimeNames<Gregorian>>,
    /// The digits of the hour, when they are not the pattern's.
    pub hour_width: Option<usize>,
}

crate::perry_thread_local! {
    static KEPT: RefCell<HashMap<Key, Option<Rc<Kept>>>> = RefCell::new(HashMap::new());
    /// The joint of a date and a time, by locale.
    static JOINTS: RefCell<HashMap<String, Option<Rc<str>>>> = RefCell::new(HashMap::new());
}

/// The pattern of `key`, from `find` the first time.
pub(super) fn pattern(key: Key, find: impl FnOnce(&Key) -> Option<Kept>) -> Option<Rc<Kept>> {
    if let Some(kept) = KEPT.with(|all| all.borrow().get(&key).cloned()) {
        return kept;
    }
    let kept = find(&key).map(Rc::new);
    KEPT.with(|all| {
        let mut all = all.borrow_mut();
        if all.len() >= MOST {
            all.clear();
        }
        all.insert(key, kept.clone());
    });
    kept
}

/// The joint of `locale`, from `find` the first time.
pub(super) fn joint(locale: &str, find: impl FnOnce(&str) -> Option<Rc<str>>) -> Option<Rc<str>> {
    if let Some(joint) = JOINTS.with(|all| all.borrow().get(locale).cloned()) {
        return joint;
    }
    let joint = find(locale);
    JOINTS.with(|all| {
        let mut all = all.borrow_mut();
        if all.len() >= MOST {
            all.clear();
        }
        all.insert(locale.to_string(), joint.clone());
    });
    joint
}

impl Kept {
    pub fn new(
        prefs: DateTimeFormatterPreferences,
        pattern: &str,
        hour_width: Option<usize>,
    ) -> Option<Self> {
        Some(Self {
            pattern: pattern.parse().ok()?,
            names: RefCell::new(FixedCalendarDateTimeNames::try_new(prefs).ok()?),
            hour_width,
        })
    }

    /// The parts of a Gregorian date and a time of day.
    pub fn parts(
        &self,
        (year, month, day): (i32, u8, u8),
        time: Time,
    ) -> Option<Vec<(&'static str, String)>> {
        let input = DateTime {
            date: Date::try_new_gregorian(year, month, day).ok()?,
            time,
        };
        let mut sink = DatePartsSink::default();
        self.names
            .borrow_mut()
            .include_for_pattern(&self.pattern)
            .ok()?
            .format(&input)
            .try_write_to_parts(&mut sink)
            .ok()?
            .ok()?;
        Some(sink.parts)
    }
}
