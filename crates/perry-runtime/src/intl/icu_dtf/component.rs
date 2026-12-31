//! A DateTimeFormat as one compiled pattern: the fields that the options ask
//! for become the letters of a skeleton, [`Generator`] picks its pattern, and
//! ICU4X writes the names and digits. `format`, `formatToParts` and
//! `toLocaleString` all read these parts.

use super::generator::{Generator, Piece, Skeleton, letters_of, pieces};
use super::kept::{self, Kept};
use super::*;
use std::rc::Rc;

/// The options of a format, `None` for a field that it does not write.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Fields<'a> {
    pub weekday: Option<&'a str>,
    pub era: Option<&'a str>,
    pub year: Option<&'a str>,
    pub month: Option<&'a str>,
    pub day: Option<&'a str>,
    pub day_period: Option<&'a str>,
    pub hour: Option<&'a str>,
    pub minute: Option<&'a str>,
    pub second: Option<&'a str>,
    pub fraction: Option<u8>,
    pub zone: Option<&'a str>,
    pub date_style: Option<&'a str>,
    pub time_style: Option<&'a str>,
    /// The letters of the fields that a Temporal value has: V8 asks for its
    /// pattern by the ones that the pattern of the format has of them.
    pub only: Option<&'static str>,
    /// For an endpoint of a range: the date fields that it writes besides.
    pub added: Option<&'static str>,
    /// See `Skeleton::own_hour`.
    pub own_hour: bool,
}

/// What a value writes in a pattern, all of the wall clock of its zone.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    pub date: (i32, u8, u8),
    pub time: (u8, u8, u8),
    pub millis: u32,
}

/// Fields that ICU4X does not write stand in its pattern as these characters.
const FRACTION: char = '\u{e000}';
const DAY_PERIOD: char = '\u{e001}';
const ZONE: char = '\u{e002}';

pub(crate) struct Plan {
    kept: Kept,
    /// The width of a `B` and whether the pattern has minutes and seconds.
    day_period: Option<(&'static str, bool, bool)>,
    fraction: usize,
    /// The width of the zone's name.
    zone: Option<&'static str>,
    /// The hours of the day go from 1 to 24.
    to_24: bool,
    /// A month or a weekday has the name it has alone (`LLLL`, `cccc`).
    pub alone: bool,
    pub month_alone: bool,
}

impl Fields<'_> {
    /// The letters of the skeleton that V8 asks ICU for.
    fn letters(&self, hour: char) -> Vec<(char, usize)> {
        let name = |style: &str| match style {
            "long" => 4,
            "narrow" => 5,
            _ => 3,
        };
        let digits = |style: &str| if style == "2-digit" { 2 } else { 1 };
        let month = |style| match style {
            "numeric" | "2-digit" => digits(style),
            _ => name(style),
        };
        let zone = |style| match style {
            "long" => ('z', 4),
            "shortOffset" => ('O', 1),
            "longOffset" => ('O', 4),
            "shortGeneric" => ('v', 1),
            "longGeneric" => ('v', 4),
            _ => ('z', 1),
        };
        let fields = [
            self.weekday.map(|style| ('E', name(style))),
            self.era.map(|style| ('G', name(style))),
            // ICU writes a year in as many digits as it has.
            self.year.map(|style| ('y', digits(style))),
            self.month.map(|style| ('M', month(style))),
            self.day.map(|style| ('d', digits(style))),
            self.day_period
                .map(|style| ('B', if style == "short" { 1 } else { name(style) })),
            self.hour.map(|style| (hour, digits(style))),
            self.minute.map(|style| ('m', digits(style))),
            self.second.map(|style| ('s', digits(style))),
            self.fraction.map(|digits| ('S', usize::from(digits))),
            self.zone.map(zone),
        ];
        fields.into_iter().flatten().collect()
    }

    fn pattern(&self, locale: &str, cycle: &str) -> Option<String> {
        let pattern = self.own_pattern(locale, cycle)?;
        let Some(added) = self.added else {
            return Some(pattern);
        };
        let hour = hour_letter(cycle);
        let mut letters = letters_of(&pattern, hour);
        for added in added.chars() {
            let has = |letter| letters.iter().any(|(own, _)| *own == letter);
            if !has(added) && !(added == 'M' && has('L')) {
                letters.push((added, 1));
            }
        }
        let mut wanted = Skeleton::new(letters);
        wanted.own_hour = true;
        let pattern = Generator::of(locale)?.pattern_of(&wanted)?;
        Some(on_clock(&pattern, hour))
    }

    fn own_pattern(&self, locale: &str, cycle: &str) -> Option<String> {
        let hour = hour_letter(cycle);
        let generator = Generator::of(locale)?;
        if self.date_style.is_none() && self.time_style.is_none() {
            let mut wanted = Skeleton::new(self.letters(hour));
            wanted.own_hour = self.own_hour;
            let pattern = on_clock(&generator.pattern_of(&wanted)?, hour);
            return match self.only {
                Some(only) => again(&generator, &pattern, hour, only),
                None => Some(pattern),
            };
        }
        const STYLES: [&str; 4] = ["full", "long", "medium", "short"];
        let id: Locale = locale.parse().ok()?;
        let chain = super::numeric_date::date_chain(&id);
        let style = |kind: &str, style: Option<&str>| {
            let Some(style) = style else {
                return Some(None);
            };
            let at = STYLES.iter().position(|length| *length == style)?;
            let row = crate::intl::cldr::INTERVALS.get(&chain, &format!("{kind}/{style}"))?;
            Some(Some((at, row)))
        };
        let pattern = match (
            style("dateFormat", self.date_style)?,
            style("timeFormat", self.time_style)?,
        ) {
            (Some((at, date)), Some((_, time))) => generator.joined(at, date, time),
            (date, time) => date.or(time)?.1.to_string(),
        };
        let other_clock = pieces(&pattern).iter().any(
            |piece| matches!(piece, Piece::Field(own @ ('h' | 'H' | 'K' | 'k'), _) if *own != hour),
        );
        match self.only {
            Some(only) => again(&generator, &pattern, hour, only),
            None if other_clock => {
                let letters = letters_of(&pattern, hour);
                Some(on_clock(&generator.pattern(&letters)?, hour))
            }
            None => Some(pattern),
        }
    }
}

/// The pattern of the fields of `pattern` that are in `only`.
fn again(generator: &Generator, pattern: &str, hour: char, only: &str) -> Option<String> {
    let mut letters = letters_of(pattern, hour);
    letters.retain(|(letter, _)| only.contains(*letter));
    let mut wanted = Skeleton::new(letters);
    wanted.own_hour = true;
    Some(on_clock(&generator.pattern_of(&wanted)?, hour))
}

fn hour_letter(cycle: &str) -> char {
    match cycle {
        "h11" => 'K',
        "h12" => 'h',
        "h24" => 'k',
        _ => 'H',
    }
}

/// `pattern` with its hours on the clock of the letter `hour`.
fn on_clock(pattern: &str, hour: char) -> String {
    let mut out = String::new();
    for piece in pieces(pattern) {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Field('h' | 'H' | 'K' | 'k', width) => {
                // V8 puts a space between a day and an hour that touch.
                if out.ends_with('d') {
                    out.push(' ');
                }
                out.extend(std::iter::repeat_n(hour, width));
            }
            Piece::Field(letter, width) => out.extend(std::iter::repeat_n(letter, width)),
        }
    }
    out
}

/// The plan of `fields` in `locale` with the hours on `cycle`, compiled once.
/// `None` when the locale formats in another calendar than the Gregorian one.
pub(crate) fn plan(locale: &str, fields: &Fields, cycle: &'static str) -> Option<Rc<Plan>> {
    let key = format!(
        "{locale} {cycle} {:?} {:?} {:?} {:?} {:?} {}",
        fields.letters('H'),
        fields.date_style,
        fields.time_style,
        fields.only,
        fields.added,
        fields.own_hour
    );
    kept::PLANS.with(|all| {
        kept::of_locale(all, &key, || {
            Plan::new(locale, &fields.pattern(locale, cycle)?).map(Rc::new)
        })
    })
}

impl Plan {
    fn new(locale: &str, pattern: &str) -> Option<Self> {
        let pieces = pieces(pattern);
        let has = |wanted| {
            pieces
                .iter()
                .any(|piece| matches!(piece, Piece::Field(letter, _) if *letter == wanted))
        };
        let (mut day_period, mut fraction, mut zone, mut to_24) = (None, 0, None, false);
        let mut written = String::new();
        for piece in &pieces {
            match *piece {
                Piece::Text(text) => written.push_str(text),
                Piece::Field('B', width) => {
                    let style = match width {
                        4 => "long",
                        5 => "narrow",
                        _ => "short",
                    };
                    day_period = Some((style, has('m'), has('s')));
                    written.push(DAY_PERIOD);
                }
                Piece::Field('S', width) => {
                    fraction = width;
                    written.push(FRACTION);
                }
                Piece::Field(letter @ ('z' | 'O' | 'v'), width) => {
                    zone = Some(match (letter, width) {
                        ('z', 4) => "long",
                        ('z', _) => "short",
                        ('O', 4) => "longOffset",
                        ('O', _) => "shortOffset",
                        (_, 4) => "longGeneric",
                        _ => "shortGeneric",
                    });
                    written.push(ZONE);
                }
                Piece::Field(letter, width) => {
                    // ICU4X has no clock from 1 to 24.
                    to_24 |= letter == 'k';
                    let letter = if letter == 'k' { 'H' } else { letter };
                    written.extend(std::iter::repeat_n(letter, width));
                }
            }
        }
        Some(Self {
            kept: Kept::new(prefs(locale, None, None)?, &written, None)?,
            day_period,
            fraction,
            zone,
            to_24,
            alone: has('L') || has('c'),
            month_alone: has('L'),
        })
    }

    /// The typed parts of `moment`, with the name that `zone_name` gives its
    /// zone in the width of the pattern.
    pub(crate) fn parts(
        &self,
        locale: &str,
        moment: Moment,
        zone_name: impl Fn(&str) -> String,
    ) -> Option<Vec<(&'static str, String)>> {
        let (hour, minute, second) = moment.time;
        let time = Time::try_new(hour, minute, second, 0).ok()?;
        let mut out = Vec::new();
        for (kind, mut value) in self.kept.parts(moment.date, time)? {
            if kind == "hour" && self.to_24 && hour == 0 {
                value = midnight_24(&value);
            }
            let value = normalize_owned(value);
            if kind != "literal" || !value.contains([FRACTION, DAY_PERIOD, ZONE]) {
                push_part(&mut out, kind, value);
                continue;
            }
            for piece in value.split_inclusive([FRACTION, DAY_PERIOD, ZONE]) {
                push_part(
                    &mut out,
                    "literal",
                    piece.trim_end_matches([FRACTION, DAY_PERIOD, ZONE]),
                );
                match piece.chars().next_back() {
                    Some(FRACTION) => {
                        let digits = &format!("{:03}", moment.millis)[..self.fraction.min(3)];
                        push_part(&mut out, "fractionalSecond", localized(locale, digits));
                    }
                    Some(ZONE) => push_part(
                        &mut out,
                        "timeZoneName",
                        zone_name(self.zone.unwrap_or("short")),
                    ),
                    Some(DAY_PERIOD) => {
                        let (style, minutes, seconds) = self.day_period?;
                        let shown = (
                            u32::from(hour),
                            if minutes { u32::from(minute) } else { 0 },
                            if seconds { u32::from(second) } else { 0 },
                        );
                        let name =
                            crate::intl::date_collator::day_period_name(locale, style, shown);
                        push_part(&mut out, "dayPeriod", name?);
                    }
                    _ => {}
                }
            }
        }
        Some(out)
    }
}

/// `digits` in the numbering system of `locale`.
fn localized(locale: &str, digits: &str) -> String {
    use crate::intl::{number_format_digits, numbering_system};
    let system = numbering_system::numbering_system_from_locale(locale)
        .unwrap_or_else(|| numbering_system::default_numbering_system(locale));
    match number_format_digits::numbering_system_digits(&system) {
        Some(table) => digits
            .bytes()
            .map(|digit| table[usize::from(digit - b'0')])
            .collect(),
        None => digits.to_string(),
    }
}
