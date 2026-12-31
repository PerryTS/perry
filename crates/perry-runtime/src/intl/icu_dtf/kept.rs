//! Patterns that were found for a locale and a set of fields, compiled and
//! kept: finding one reads the CLDR rows of every candidate skeleton, and a
//! program formats many values with one format.

use super::*;
use icu_calendar::Gregorian;
use icu_datetime::fieldsets::enums::CompositeDateTimeFieldSet;
use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use writeable::TryWriteable;

/// A program with more formats than this finds their patterns again.
const MOST: usize = 128;

/// More than any width.
pub(super) const STYLE: usize = 10;

/// What a pattern was looked up by.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub locale: String,
    /// Year, month and day, or hour, minute and second, or [`STYLE`] and a
    /// `dateStyle`.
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
    static FORMATTERS: RefCell<Vec<Built>> = const { RefCell::new(Vec::new()) };
    /// The pattern generators, and the compiled patterns of whole formats.
    pub(super) static GENERATORS: RefCell<HashMap<String, Option<Rc<super::generator::Generator>>>> =
        RefCell::new(HashMap::new());
    pub(super) static PLANS: RefCell<HashMap<String, Option<Rc<super::Plan>>>> =
        RefCell::new(HashMap::new());
    /// The joint of a date and a time, by locale, as the other tables here.
    pub(super) static JOINTS: RefCell<HashMap<String, Option<Rc<str>>>> =
        RefCell::new(HashMap::new());
    pub(super) static HOUR_CYCLES: RefCell<HashMap<String, Option<&'static str>>> =
        RefCell::new(HashMap::new());
    pub(super) static CALENDARS: RefCell<HashMap<String, Option<&'static str>>> =
        RefCell::new(HashMap::new());
    /// The `yMd` patterns, and the `yMMdd` ones.
    pub(super) static YMD: [RefCell<HashMap<String, Option<&'static str>>>; 2] =
        [RefCell::new(HashMap::new()), RefCell::new(HashMap::new())];
}

/// A formatter with the locale, the clock and the fields it was built for.
type Built = (
    String,
    Option<HourCycle>,
    FieldSetBuilder,
    Option<Rc<DateTimeFormatter<CompositeDateTimeFieldSet>>>,
);

/// The formatter of `fields` for `locale`, on the clock `hour_cycle` or, with
/// none, on the locale's own.
pub(super) fn formatter(
    locale: &str,
    hour_cycle: Option<HourCycle>,
    fields: FieldSetBuilder,
) -> Option<Rc<DateTimeFormatter<CompositeDateTimeFieldSet>>> {
    /// A formatter holds its names, so there is place for few.
    const MOST: usize = 32;
    let kept = FORMATTERS.with(|all| {
        all.borrow()
            .iter()
            .find(|(l, h, f, _)| *h == hour_cycle && *f == fields && l == locale)
            .map(|built| built.3.clone())
    });
    if let Some(kept) = kept {
        return kept;
    }
    let build = || {
        let mut prefs = prefs(locale, None, None)?;
        prefs.hour_cycle = hour_cycle.or(prefs.hour_cycle);
        let fields = fields.clone().build_composite_datetime().ok()?;
        DateTimeFormatter::try_new(prefs, fields).ok().map(Rc::new)
    };
    let built = build();
    FORMATTERS.with(|all| {
        let mut all = all.borrow_mut();
        if all.len() >= MOST {
            all.remove(0);
        }
        all.push((locale.to_string(), hour_cycle, fields, built.clone()));
    });
    built
}

/// The value of `locale` in `table`, from `find` the first time.
pub(super) fn of_locale<V: Clone>(
    table: &RefCell<HashMap<String, V>>,
    locale: &str,
    find: impl FnOnce() -> V,
) -> V {
    if let Some(kept) = table.borrow().get(locale) {
        return kept.clone();
    }
    let found = find();
    let mut table = table.borrow_mut();
    if table.len() >= MOST {
        table.clear();
    }
    table.insert(locale.to_string(), found.clone());
    found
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
