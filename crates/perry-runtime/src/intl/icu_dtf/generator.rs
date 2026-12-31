//! ICU's `DateTimePatternGenerator`: the pattern of a component format, picked
//! from the locale's CLDR rows by the distance between skeletons. The steps and
//! their order are ICU's, because ties go to the row read first.

use super::kept;
use super::numeric_date::date_chain;
use super::*;
use crate::intl::cldr::INTERVALS;
use std::rc::Rc;

/// ICU's fields that a DateTimeFormat has, in ICU's order.
const ERA: usize = 0;
const YEAR: usize = 1;
const MONTH: usize = 2;
const WEEKDAY: usize = 3;
const DAY: usize = 4;
const DAY_PERIOD: usize = 5;
const HOUR: usize = 6;
const MINUTE: usize = 7;
const SECOND: usize = 8;
const FRACTION: usize = 9;
const ZONE: usize = 10;
const FIELDS: usize = 11;

/// The fields of a date.
const DATE: u32 = (1 << DAY_PERIOD) - 1;
const ALL: u32 = (1 << FIELDS) - 1;

/// The rows `append/<name>` in the order of the fields.
const NAMES: [&str; FIELDS] = [
    "era", "year", "month", "weekday", "day", "", "hour", "minute", "second", "", "zone",
];

const NUMERIC: i32 = 0x100;
const NARROW: i32 = -0x101;
const SHORT: i32 = -0x103;
const LONG: i32 = -0x104;

/// The field of a pattern letter, how far a field of `width` letters is from
/// others of that field, and the width its kind starts at.
fn field_of(letter: char, width: usize) -> Option<(usize, i32, usize)> {
    let name = |shift: i32| match width {
        0..=3 => (SHORT - shift, 3),
        4 => (LONG - shift, 4),
        _ => (NARROW - shift, 5),
    };
    let digits = |shift: i32| (NUMERIC + shift + width as i32, 1);
    let month = |shift: i32| {
        if width < 3 {
            digits(shift)
        } else {
            name(shift)
        }
    };
    let (field, (kind, least)) = match letter {
        'G' => (ERA, name(0)),
        'y' => (YEAR, digits(0)),
        'M' => (MONTH, month(0)),
        'L' => (MONTH, month(16)),
        'E' => (WEEKDAY, name(0)),
        'c' => (WEEKDAY, name(32)),
        'd' => (DAY, digits(0)),
        'a' => (DAY_PERIOD, (name(0).0, 1)),
        'B' => (DAY_PERIOD, (name(48).0, 1)),
        'h' => (HOUR, digits(0)),
        'K' => (HOUR, digits(16)),
        'H' => (HOUR, digits(160)),
        'k' => (HOUR, digits(176)),
        'm' => (MINUTE, digits(0)),
        's' => (SECOND, digits(0)),
        'S' => (FRACTION, digits(0)),
        'z' => (ZONE, name(0)),
        'v' => (ZONE, name(32)),
        'O' => (ZONE, name(16)),
        _ => return None,
    };
    Some((field, kind, least))
}

/// A piece of a pattern.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Piece<'a> {
    Field(char, usize),
    /// Text outside the fields, with its quotes.
    Text(&'a str),
}

pub(super) fn pieces(pattern: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = pattern;
    while let Some(first) = rest.chars().next() {
        let end = if first.is_ascii_alphabetic() {
            rest.find(|c| c != first)
        } else {
            let mut quoted = false;
            rest.find(|c: char| {
                quoted ^= c == '\'';
                !quoted && c.is_ascii_alphabetic()
            })
        }
        .unwrap_or(rest.len());
        out.push(if first.is_ascii_alphabetic() {
            Piece::Field(first, end)
        } else {
            Piece::Text(&rest[..end])
        });
        rest = &rest[end..];
    }
    out
}

/// The fields a pattern has or a format asks for, whatever their order.
#[derive(Clone, Default, PartialEq, Debug)]
pub(super) struct Skeleton {
    /// ICU's distances, 0 for an absent field.
    kinds: [i32; FIELDS],
    /// Letter and width.
    fields: [Option<(char, usize)>; FIELDS],
    /// Letters and widths of the kinds, by which ICU looks for another
    /// pattern with the same fields.
    base: [Option<(char, usize)>; FIELDS],
    /// The hour is written as wide as the pattern found has it.
    pub(super) own_hour: bool,
}

impl Skeleton {
    pub(super) fn new(fields: impl IntoIterator<Item = (char, usize)>) -> Self {
        let mut skeleton = Self::default();
        for (letter, width) in fields {
            if let Some((field, kind, least)) = field_of(letter, width) {
                skeleton.kinds[field] = kind;
                skeleton.fields[field] = Some((letter, width));
                skeleton.base[field] = Some((letter, least));
            }
        }
        // ICU has no pattern from minutes to a fraction without seconds.
        if skeleton.kinds[MINUTE] != 0
            && skeleton.kinds[FRACTION] != 0
            && skeleton.kinds[SECOND] == 0
        {
            skeleton.kinds[SECOND] = NUMERIC + 1;
            skeleton.fields[SECOND] = Some(('s', 1));
            skeleton.base[SECOND] = Some(('s', 1));
        }
        // A 12-hour clock has a day period, a 24-hour one drops it.
        match skeleton.fields[HOUR] {
            Some(('h' | 'K', _)) if skeleton.kinds[DAY_PERIOD] == 0 => {
                skeleton.kinds[DAY_PERIOD] = SHORT;
                skeleton.fields[DAY_PERIOD] = Some(('a', 1));
                skeleton.base[DAY_PERIOD] = Some(('a', 1));
            }
            Some(('H' | 'k', _)) => {
                skeleton.kinds[DAY_PERIOD] = 0;
                skeleton.fields[DAY_PERIOD] = None;
                skeleton.base[DAY_PERIOD] = None;
            }
            _ => {}
        }
        skeleton
    }

    fn of_pattern(pattern: &str) -> Self {
        Self::new(pieces(pattern).into_iter().filter_map(|piece| match piece {
            Piece::Field(letter, width) => Some((letter, width)),
            Piece::Text(_) => None,
        }))
    }

    fn mask(&self) -> u32 {
        (0..FIELDS).fold(0, |mask, at| mask | u32::from(self.kinds[at] != 0) << at)
    }

    /// The distance of `other` from the fields of `self` in `mask`, and those
    /// it lacks. A field too many weighs more than one that is missing.
    fn distance(&self, other: &Self, mask: u32) -> (i32, u32, u32) {
        let (mut sum, mut missing, mut extra) = (0, 0, 0);
        for at in 0..FIELDS {
            let own = if mask & 1 << at == 0 {
                0
            } else {
                self.kinds[at]
            };
            match (own, other.kinds[at]) {
                (own, theirs) if own == theirs => {}
                (0, _) => {
                    sum += 0x10000;
                    extra |= 1 << at;
                }
                (_, 0) => {
                    sum += 0x1000;
                    missing |= 1 << at;
                }
                (own, theirs) => sum += (own - theirs).abs(),
            }
        }
        (sum, missing, extra)
    }
}

struct Entry {
    skeleton: Skeleton,
    pattern: &'static str,
    /// CLDR lists the skeleton with the pattern.
    listed: bool,
}

impl Entry {
    fn listed(&self) -> Option<&Skeleton> {
        self.listed.then_some(&self.skeleton)
    }
}

/// The patterns of a locale.
pub(super) struct Generator {
    entries: Vec<Entry>,
    /// The date-time joints: full, long, medium, short.
    joints: [&'static str; 4],
    append: [&'static str; FIELDS],
    /// What stands before a fraction of a second.
    decimal: char,
}

const STYLES: [&str; 4] = ["full", "long", "medium", "short"];

impl Generator {
    /// The generator of a locale in the Gregorian calendar.
    pub(super) fn of(locale: &str) -> Option<Rc<Self>> {
        kept::GENERATORS
            .with(|all| kept::of_locale(all, locale, || Self::build(locale).map(Rc::new)))
    }

    fn build(locale: &str) -> Option<Self> {
        if default_calendar(locale)? != "gregory" {
            return None;
        }
        let id: Locale = locale.parse().ok()?;
        let chain = date_chain(&id);
        let row = |key: &str| INTERVALS.get(&chain, key);
        let mut made = Self {
            entries: Vec::new(),
            joints: STYLES.map(|length| row(&format!("glue/atTime/{length}")).unwrap_or("{1} {0}")),
            append: NAMES.map(|name| row(&format!("append/{name}")).unwrap_or("{0} {1}")),
            decimal: crate::intl::number_format::locale_decimal(locale),
        };
        for letter in ["G", "y", "M", "E", "d", "a", "H", "m", "s", "S", "v"] {
            made.add(letter, None, false);
        }
        for kind in ["timeFormat", "dateFormat"] {
            for length in STYLES {
                if let Some(pattern) = row(&format!("{kind}/{length}")) {
                    made.add(pattern, None, false);
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for tag in &chain {
            for (key, pattern) in INTERVALS.entries_after(tag, "available/") {
                let Some(skeleton) = key.strip_prefix("available/") else {
                    break;
                };
                if seen.insert(skeleton) {
                    made.add(pattern, Some(skeleton), true);
                }
            }
        }
        // ICU walks its map by the first letter of a skeleton.
        made.entries
            .sort_by_key(|entry| entry.skeleton.base.iter().flatten().next().map(|f| f.0));
        Some(made)
    }

    fn add(&mut self, pattern: &'static str, skeleton: Option<&str>, replace: bool) {
        let listed = skeleton.is_some();
        let skeleton = Skeleton::of_pattern(skeleton.unwrap_or(pattern));
        let same_base = self
            .entries
            .iter()
            .find(|entry| entry.skeleton.base == skeleton.base);
        if same_base.is_some_and(|entry| (!entry.listed || listed) && !replace) {
            return;
        }
        let same = self
            .entries
            .iter()
            .find(|entry| entry.skeleton.fields == skeleton.fields);
        if same.is_some_and(|entry| !replace || (listed && entry.listed)) {
            return;
        }
        let entry = Entry {
            skeleton,
            pattern,
            listed,
        };
        match self.entries.iter_mut().find(|old| {
            old.skeleton.base == entry.skeleton.base && old.skeleton.kinds == entry.skeleton.kinds
        }) {
            Some(old) => {
                old.pattern = entry.pattern;
                old.listed = entry.listed;
            }
            None => self.entries.push(entry),
        }
    }

    /// The closest entry for the fields of `mask`, those it lacks and those it
    /// has too many. Of two equally close ones the one that lacks a smaller
    /// field wins.
    fn closest(&self, wanted: &Skeleton, mask: u32) -> Option<(&Entry, u32, u32)> {
        let mut best: Option<(i32, u32, u32, &Entry)> = None;
        for entry in &self.entries {
            let (distance, missing, extra) = wanted.distance(&entry.skeleton, mask);
            if best.is_none_or(|(least, lacks, ..)| {
                distance < least || (distance == least && lacks < missing)
            }) {
                best = Some((distance, missing, extra, entry));
            }
        }
        best.map(|(_, missing, extra, entry)| (entry, missing, extra))
    }

    /// `pattern` with its fields in the widths asked for, `listed` when CLDR
    /// gave it for that skeleton, and with the fraction after its seconds.
    fn adjust(
        &self,
        wanted: &Skeleton,
        pattern: &str,
        listed: Option<&Skeleton>,
        with_fraction: bool,
    ) -> String {
        let mut out = String::new();
        for piece in pieces(pattern) {
            let (letter, width) = match piece {
                Piece::Text(text) => {
                    out.push_str(text);
                    continue;
                }
                Piece::Field(letter, width) => (letter, width),
            };
            let Some((field, kind, _)) = field_of(letter, width) else {
                continue;
            };
            let Some((asked, asked_width)) = wanted.fields[field] else {
                out.extend(std::iter::repeat_n(letter, width));
                continue;
            };
            if with_fraction && field == SECOND {
                out.extend(std::iter::repeat_n(letter, width));
                out.push(self.decimal);
                let digits = wanted.fields[FRACTION].map_or(0, |fraction| fraction.1);
                out.extend(std::iter::repeat_n('S', digits));
                continue;
            }
            // CLDR wrote the width of a listed skeleton's field on purpose.
            let keeps = matches!(field, MINUTE | SECOND)
                || (field == HOUR && wanted.own_hour)
                || listed.is_some_and(|own| {
                    own.fields[field].is_some_and(|own| own.1 == asked_width)
                        || (kind > 0) != (wanted.kinds[field] > 0)
                });
            let written = if matches!(field, HOUR | MONTH | WEEKDAY | YEAR) {
                letter
            } else {
                asked
            };
            let width = if keeps { width } else { asked_width };
            out.extend(std::iter::repeat_n(written, width));
        }
        out
    }

    /// The pattern of the fields in `mask`, the ones no pattern has together
    /// joined one after the other.
    fn appended(&self, wanted: &Skeleton, mask: u32) -> Option<String> {
        const SECONDS: u32 = 1 << FRACTION | 1 << SECOND;
        if mask == 0 {
            return None;
        }
        let (mut entry, mut missing, _) = self.closest(wanted, mask)?;
        let mut pattern = self.adjust(wanted, entry.pattern, entry.listed(), false);
        while missing != 0 {
            if missing & SECONDS == 1 << FRACTION && mask & SECONDS == SECONDS {
                pattern = self.adjust(wanted, &pattern, entry.listed(), true);
                missing &= !(1 << FRACTION);
                continue;
            }
            let still;
            (entry, still, _) = self.closest(wanted, missing)?;
            let found = missing & !still;
            if found == 0 {
                break;
            }
            let field = (u32::BITS - 1 - found.leading_zeros()) as usize;
            let next = self.adjust(wanted, entry.pattern, entry.listed(), false);
            pattern = fill(self.append[field], &next, &pattern);
            missing = still;
        }
        Some(pattern)
    }

    /// The pattern of the fields `letters`.
    pub(super) fn pattern(&self, letters: &[(char, usize)]) -> Option<String> {
        self.pattern_of(&Skeleton::new(letters.iter().copied()))
    }

    pub(super) fn pattern_of(&self, wanted: &Skeleton) -> Option<String> {
        let (entry, missing, extra) = self.closest(wanted, ALL)?;
        if missing == 0 && extra == 0 {
            return Some(self.adjust(wanted, entry.pattern, entry.listed(), false));
        }
        let mask = wanted.mask();
        match (
            self.appended(wanted, mask & DATE),
            self.appended(wanted, mask & !DATE),
        ) {
            (Some(date), Some(time)) => {
                let length = match (wanted.base[MONTH], wanted.base[WEEKDAY]) {
                    (Some((_, 4)), Some(_)) => 0,
                    (Some((_, 4)), None) => 1,
                    (Some((_, 3)), _) => 2,
                    _ => 3,
                };
                Some(fill(self.joints[length], &date, &time))
            }
            (date, time) => date.or(time),
        }
    }

    /// The pattern of a `dateStyle` beside a `timeStyle`.
    pub(super) fn joined(&self, date_style: usize, date: &str, time: &str) -> String {
        fill(self.joints[date_style], date, time)
    }
}

/// `template` with `one` for its `{1}` and `zero` for its `{0}`.
fn fill(template: &str, one: &str, zero: &str) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        out.push_str(if rest[at..].starts_with("{1}") {
            one
        } else {
            zero
        });
        rest = &rest[at + 3..];
    }
    out + rest
}

/// The letters and widths of a pattern's fields, in ICU's order of fields and
/// with the hour on the clock `hour`.
pub(super) fn letters_of(pattern: &str, hour: char) -> Vec<(char, usize)> {
    let twelve = matches!(hour, 'h' | 'K');
    let fields = pieces(pattern).into_iter().filter_map(|piece| match piece {
        Piece::Field('h' | 'H' | 'K' | 'k', width) => Some((hour, width)),
        Piece::Field('a' | 'B' | 'b', _) if !twelve => None,
        Piece::Field(letter, width) => Some((letter, width)),
        Piece::Text(_) => None,
    });
    fields.collect()
}
