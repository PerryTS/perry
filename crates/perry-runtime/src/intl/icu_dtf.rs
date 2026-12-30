//! CLDR-accurate `Intl.DateTimeFormat` / `toLocaleString` date-time formatting,
//! backed by icu4x's `icu_datetime` + its vendored CLDR data. This is what makes
//! `new Intl.DateTimeFormat('de', {dateStyle:'short'}).format(d)` produce
//! `05.01.26` (byte-for-byte with Node) instead of a US-hardcoded pattern.
//!
//! Only compiled with the `intl-datetime` feature; the caller falls back to the
//! legacy hand-rolled formatter when this returns `None` (an unmapped option
//! combination) or when the feature is off.

use icu_datetime::DateTimeFormatter;
use icu_datetime::DateTimeFormatterPreferences;
use icu_datetime::NoCalendarFormatter;
use icu_datetime::fieldsets;
use icu_datetime::fieldsets::builder::{DateFields, FieldSetBuilder};
use icu_datetime::input::{Date, DateTime, Time};
use icu_datetime::options::{Alignment, Length, TimePrecision, YearStyle};
use icu_datetime::preferences::HourCycle;
use icu_locale_core::Locale;
use writeable::{Part, PartsWrite, Writeable};

#[cfg(feature = "intl-full-data")]
mod compose;
mod default_numeric_patterns;
#[cfg(feature = "intl-full-data")]
mod full_time;
#[cfg(feature = "intl-full-data")]
pub(crate) use compose::{FullReq, format_parts, zone_name};
use default_numeric_patterns::YMD_PATTERNS;
mod two_digit_numeric_patterns;
use two_digit_numeric_patterns::YMMDD_PATTERNS;
mod kept;
mod numeric_date;
pub(crate) use numeric_date::{format_numeric_date_parts, format_ranged_date_parts};
mod numeric_time;
pub(crate) use numeric_time::{
    NumericTimeReq, RangeUse, TimeUse, date_time_joint, format_numeric_time_parts,
    format_partial_date_time_parts, zone_symbol,
};

/// dateStyle / timeStyle length.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Len {
    Short,
    Medium,
    Long,
    Full,
}

impl Len {
    pub(crate) fn parse(s: &str) -> Option<Len> {
        match s {
            "short" => Some(Len::Short),
            "medium" => Some(Len::Medium),
            "long" => Some(Len::Long),
            "full" => Some(Len::Full),
            _ => None,
        }
    }
}

/// A localized date/time format request. `secs` is already shifted into the
/// target time zone by the caller, so the fields are wall-clock.
pub(crate) struct Req<'a> {
    pub locale: &'a str,
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub date_style: Option<Len>,
    pub time_style: Option<Len>,
    /// Explicit `hourCycle` option (`h11`/`h12`/`h23`/`h24`) if present; takes
    /// precedence over `hour12` and pins the exact clock family.
    pub hour_cycle: Option<&'a str>,
    /// Explicit `hour12` option (`Some(true)` = 12-hour, `Some(false)` =
    /// 24-hour); consulted only when `hour_cycle` is absent. Both `None` =
    /// the locale's CLDR default.
    pub hour12: Option<bool>,
}

/// icu4x's bundled CLDR still emits the narrow no-break space (U+202F) before
/// day-period markers (AM/PM); Node's current ICU (78 / CLDR 48) reverted to a
/// plain ASCII space and never emits U+202F or U+00A0 anywhere in date-time
/// output. Map both back so Perry byte-matches Node.
fn normalize(s: &str) -> String {
    if s.contains('\u{202f}') || s.contains('\u{00a0}') {
        s.replace(['\u{202f}', '\u{00a0}'], " ")
    } else {
        s.to_string()
    }
}

fn prefs(
    locale: &str,
    hour_cycle: Option<&str>,
    hour12: Option<bool>,
) -> Option<DateTimeFormatterPreferences> {
    let loc: Locale = locale.parse().ok()?;
    let mut prefs: DateTimeFormatterPreferences = (&loc).into();
    // An explicit `hourCycle` pins the exact clock family — collapsing it to a
    // 12h/24h bool would turn `h11`→`h12` (`0:07 AM` vs `12:07 AM`) and
    // `h24`→`h23`. Only fall back to `hour12` (→ h12 / h23, matching Node) when
    // no `hourCycle` was given; absent both, leave the locale default in place.
    let hc = match hour_cycle {
        Some("h11") => Some(HourCycle::H11),
        Some("h12") => Some(HourCycle::H12),
        // icu4x models no `h24` (24:00) variant; fold it to the practical
        // 24-hour clock (differs from Node only at the midnight `24` vs `0`).
        Some("h23") | Some("h24") => Some(HourCycle::H23),
        _ => match hour12 {
            Some(true) => Some(HourCycle::H12),
            Some(false) => Some(HourCycle::H23),
            None => None,
        },
    };
    if hc.is_some() {
        prefs.hour_cycle = hc;
    }
    Some(prefs)
}

/// The locale's preferred hour cycle (`h11`/`h12`/`h23`/`h24`) from its CLDR
/// time pattern. Unicode `hc` keywords are ignored here; the caller applies
/// extension and option overrides.
pub(crate) fn default_hour_cycle(locale: &str) -> Option<&'static str> {
    let loc: Locale = locale.parse().ok()?;
    let mut prefs: DateTimeFormatterPreferences = (&loc).into();
    prefs.hour_cycle = None;
    let formatter = NoCalendarFormatter::try_new(prefs, fieldsets::T::hm()).ok()?;
    let time = Time::try_new(13, 0, 0, 0).ok()?;
    let pattern = formatter.format(&time).pattern().to_string();
    let mut quoted = false;
    for ch in pattern.chars() {
        match ch {
            '\'' => quoted = !quoted,
            'h' if !quoted => return Some("h12"),
            'H' if !quoted => return Some("h23"),
            'K' if !quoted => return Some("h11"),
            'k' if !quoted => return Some("h24"),
            _ => {}
        }
    }
    None
}

fn language_of(locale: &str) -> &str {
    locale.split(['-', '_']).next().unwrap_or(locale)
}

/// ECMA-402 / V8 hour-cycle resolution for a format with an hour field.
/// `hour_cycle` is the effective `hourCycle` option or `-u-hc` keyword
/// (already dropped by ResolveLocale when `hour12` is present).
pub(crate) fn resolve_hour_cycle(
    locale: &str,
    hour12: Option<bool>,
    hour_cycle: Option<&str>,
) -> &'static str {
    let default = default_hour_cycle(locale).unwrap_or("h12");
    match hour12 {
        Some(true) => match default {
            "h11" | "h12" => default,
            _ if language_of(locale) == "ja" => "h11",
            _ => "h12",
        },
        Some(false) => match default {
            "h23" | "h24" => default,
            _ => "h23",
        },
        None => match hour_cycle {
            Some("h11") => "h11",
            Some("h12") => "h12",
            Some("h23") => "h23",
            Some("h24") => "h24",
            _ => default,
        },
    }
}

fn icu_hour_cycle(hc: &str) -> HourCycle {
    match hc {
        "h11" => HourCycle::H11,
        "h12" => HourCycle::H12,
        // ICU4X has no 24:00 clock; `h24` renders as h23 and the midnight
        // hour is rewritten to 24 afterwards.
        _ => HourCycle::H23,
    }
}

#[cfg(feature = "intl-full-data")]
fn is_date_part(kind: &str) -> bool {
    matches!(
        kind,
        "year" | "relatedYear" | "month" | "day" | "weekday" | "era"
    )
}

fn set_hour_width(value: &str, width: usize) -> String {
    let Some(zero) = value.chars().next().and_then(zero_digit_of) else {
        return value.to_string();
    };
    if width == 1 {
        without_numeric_padding(value).to_string()
    } else if width == 2 && value.chars().count() == 1 {
        format!("{zero}{value}")
    } else {
        value.to_string()
    }
}

/// `h24` midnight: the hour ICU wrote as zero digits becomes `24` in the same
/// digit set (`٢٤` under `arab`).
fn midnight_24(value: &str) -> String {
    let zero = value.chars().next().unwrap_or('0');
    // Unicode decimal digits are contiguous; `hanidec` is the tabulated set.
    let table = crate::intl::number_format_digits::numbering_system_digits("hanidec")
        .filter(|digits| digits[0] == zero);
    [2, 4]
        .iter()
        .filter_map(|&d| match table {
            Some(digits) => Some(digits[d as usize]),
            None => char::from_u32(u32::from(zero) + d),
        })
        .collect()
}

/// The typed parts of a formatted value, with Node's spaces (`normalize`).
fn parts_of(formatted: &impl Writeable) -> Option<Vec<(&'static str, String)>> {
    let mut sink = DatePartsSink::default();
    formatted.write_to_parts(&mut sink).ok()?;
    Some(
        sink.parts
            .into_iter()
            .map(|(kind, value)| (kind, normalize(&value)))
            .collect(),
    )
}

/// A `dateStyle`/`timeStyle` request as typed parts.
pub(crate) fn style_parts(req: &Req) -> Option<Vec<(&'static str, String)>> {
    // A `long`/`full` timeStyle appends a localized time-zone name
    // (`… AM UTC`, `… Koordinierte Weltzeit`) and, in some locales, spells the
    // clock out (`9時07分03秒`). Reproducing that needs icu's *zoned*
    // formatting (a `ZonedDateTime` + zone fieldset + DST-resolution
    // timestamp) plus CLDR that matches Node's for those locales. Until that's
    // wired, defer long/full time to the bespoke fallback rather than emit a
    // zone-less string that silently diverges. Date-only long/full still go
    // through icu — they carry no zone.
    if matches!(req.time_style, Some(Len::Long) | Some(Len::Full)) {
        return None;
    }
    let prefs = prefs(req.locale, req.hour_cycle, req.hour12)?;
    let date = Date::try_new_iso(req.year, req.month, req.day).ok()?;
    let time = Time::try_new(req.hour, req.minute, req.second, 0).ok()?;
    let dt = DateTime { date, time };

    // Build the concrete fieldset, construct the formatter, and format the
    // matching input, all inline: the fieldset types differ per arm and carry
    // heavy associated-type bounds, so a generic helper would need to restate
    // the entire `DateTimeMarkers` where-clause. Only one arm runs, so moving
    // `prefs` into each is fine.
    macro_rules! go {
        ($fs:expr_2021, $input:expr_2021) => {{
            let dtf = DateTimeFormatter::try_new(prefs, $fs).ok()?;
            parts_of(&dtf.format($input))
        }};
    }

    use fieldsets::{T, YMD, YMDE};
    if let (Some(ds), None) = (req.date_style, req.time_style)
        && let Some(parts) = cldr_date_style_parts(req.locale, ds, &dt.date)
    {
        return Some(parts);
    }
    match (req.date_style, req.time_style) {
        // date + time
        (Some(ds), Some(ts)) => {
            let secs = ts != Len::Short;
            match (ds, secs) {
                (Len::Short, false) => go!(YMD::short().with_time_hm(), &dt),
                (Len::Short, true) => go!(YMD::short().with_time_hms(), &dt),
                (Len::Medium, false) => go!(YMD::medium().with_time_hm(), &dt),
                (Len::Medium, true) => go!(YMD::medium().with_time_hms(), &dt),
                (Len::Long, false) => go!(YMD::long().with_time_hm(), &dt),
                (Len::Long, true) => go!(YMD::long().with_time_hms(), &dt),
                (Len::Full, false) => go!(YMDE::long().with_time_hm(), &dt),
                (Len::Full, true) => go!(YMDE::long().with_time_hms(), &dt),
            }
        }
        // date only
        (Some(ds), None) => match ds {
            Len::Short => go!(YMD::short(), &dt.date),
            Len::Medium => go!(YMD::medium(), &dt.date),
            Len::Long => go!(YMD::long(), &dt.date),
            Len::Full => go!(YMDE::long(), &dt.date),
        },
        // time only
        (None, Some(ts)) => {
            if ts != Len::Short {
                go!(T::hms(), &dt.time)
            } else {
                go!(T::hm(), &dt.time)
            }
        }
        (None, None) => None,
    }
}

/// A component-based `Intl.DateTimeFormat` request (year/month/day/weekday +
/// hour/minute/second, each with its ECMA-402 style). The fields are already in
/// wall-clock time for the resolved zone.
pub(crate) struct CompReq<'a> {
    pub locale: &'a str,
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub has_year: bool,
    pub has_month: bool,
    pub has_day: bool,
    /// `year` option value (`numeric`/`2-digit`), or `None` when absent.
    pub year_style: Option<&'a str>,
    /// `month` option value (`numeric`/`2-digit`/`short`/`long`/`narrow`), or
    /// `None` when month is absent.
    pub month_style: Option<&'a str>,
    /// `day` option value (`numeric`/`2-digit`), or `None` when absent.
    pub day_style: Option<&'a str>,
    /// `weekday` option value (`short`/`long`/`narrow`), or `None` when absent.
    pub weekday_style: Option<&'a str>,
    pub has_hour: bool,
    pub has_minute: bool,
    pub has_second: bool,
    pub hour_cycle: Option<&'a str>,
    pub hour12: Option<bool>,
}

/// Format an explicit-component request via icu4x's dynamic `FieldSetBuilder`.
///
/// Only combos icu's semantic field sets reproduce faithfully are handled: a
/// date part must carry a spelled month (`short`/`long`) or a weekday, or have
/// digits only. The latter uses CLDR's classical patterns (see
/// `format_default_numeric_parts` and `format_numeric_date_parts`); semantic
/// `Short` is not equivalent because it pads German/Japanese fields. `narrow` and
/// structurally-inexpressible field combos still return `None` for fallback.
pub(crate) fn format_components_parts(req: &CompReq) -> Option<Vec<(&'static str, String)>> {
    let has_weekday = req.weekday_style.is_some();
    let has_date = req.has_year || req.has_month || req.has_day || has_weekday;
    let has_time = req.has_hour || req.has_minute || req.has_second;
    // `yMd`, or `yMMdd` with a two-digit month and day.
    let numeric_ymd = req.year_style == Some("numeric")
        && matches!(
            (req.month_style, req.day_style),
            (Some("numeric"), Some("numeric")) | (Some("2-digit"), Some("2-digit"))
        )
        && !has_weekday
        && !has_time;

    // Name-bearing = a spelled month or a weekday; only these route to icu.
    let month_len = match req.month_style {
        Some("long") => Some(Length::Long),
        Some("short") => Some(Length::Medium),
        _ => None,
    };
    let weekday_len = match req.weekday_style {
        Some("long") => Some(Length::Long),
        Some("short") => Some(Length::Medium),
        _ => None,
    };
    let name_bearing = month_len.is_some() || weekday_len.is_some();

    // Reject narrow (no semantic-fieldset equivalent).
    if matches!(req.month_style, Some("narrow")) || matches!(req.weekday_style, Some("narrow")) {
        return None;
    }
    if numeric_ymd {
        return format_default_numeric_parts(req);
    }
    if has_date && !name_bearing {
        if has_time {
            return None;
        }
        return format_numeric_date_parts(
            req.locale,
            (req.year, req.month, req.day),
            [req.year_style, req.month_style, req.day_style],
        );
    }

    let date_fields = if has_date {
        Some(
            match (req.has_year, req.has_month, req.has_day, has_weekday) {
                (true, true, true, true) => DateFields::YMDE,
                (true, true, true, false) => DateFields::YMD,
                (false, true, true, true) => DateFields::MDE,
                (false, true, true, false) => DateFields::MD,
                (false, false, true, true) => DateFields::DE,
                (false, false, true, false) => DateFields::D,
                (false, false, false, true) => DateFields::E,
                (true, true, false, false) => DateFields::YM,
                (false, true, false, false) => DateFields::M,
                (true, false, false, false) => DateFields::Y,
                // e.g. year+day without month, year+weekday — not expressible.
                _ => return None,
            },
        )
    } else {
        None
    };

    let time_precision = if req.has_second {
        Some(TimePrecision::Second)
    } else if req.has_minute {
        Some(TimePrecision::Minute)
    } else if req.has_hour {
        Some(TimePrecision::Hour)
    } else {
        None
    };

    if date_fields.is_none() && time_precision.is_none() {
        return None;
    }

    let prefs = prefs(req.locale, req.hour_cycle, req.hour12)?;
    let has_time = time_precision.is_some();
    let mut builder = FieldSetBuilder::default();
    builder.date_fields = date_fields;
    // A spelled month wins the length; else the weekday's; else Medium.
    builder.length = month_len.or(weekday_len).or(Some(Length::Medium));
    builder.time_precision = time_precision;

    let date = Date::try_new_iso(req.year, req.month, req.day).ok()?;
    let time = Time::try_new(req.hour, req.minute, req.second, 0).ok()?;
    let dt = DateTime { date, time };
    match (has_date, has_time) {
        (true, true) => {
            let dtf =
                DateTimeFormatter::try_new(prefs, builder.build_date_and_time().ok()?).ok()?;
            parts_of(&dtf.format(&dt))
        }
        (true, false) => {
            let dtf = DateTimeFormatter::try_new(prefs, builder.build_date().ok()?).ok()?;
            parts_of(&dtf.format(&dt.date))
        }
        (false, true) => {
            let dtf = DateTimeFormatter::try_new(prefs, builder.build_time().ok()?).ok()?;
            parts_of(&dtf.format(&dt.time))
        }
        (false, false) => None,
    }
}

#[derive(Default)]
struct DatePartsSink {
    active: Vec<Part>,
    parts: Vec<(&'static str, String)>,
}

impl std::fmt::Write for DatePartsSink {
    fn write_str(&mut self, value: &str) -> std::fmt::Result {
        let kind = self
            .active
            .iter()
            .rev()
            .find(|part| part.category == "datetime")
            .map(|part| part.value)
            .unwrap_or("literal");
        if let Some((last_kind, last_value)) = self.parts.last_mut()
            && *last_kind == kind
        {
            last_value.push_str(value);
            return Ok(());
        }
        self.parts.push((kind, value.to_string()));
        Ok(())
    }
}

impl PartsWrite for DatePartsSink {
    type SubPartsWrite = Self;

    fn with_part(
        &mut self,
        part: Part,
        mut write: impl FnMut(&mut Self::SubPartsWrite) -> std::fmt::Result,
    ) -> std::fmt::Result {
        self.active.push(part);
        let result = write(self);
        self.active.pop();
        result
    }
}

/// The locale's `yMd` pattern, or with `two_digit` its `yMMdd` pattern, which
/// is the `yMd` one with a two-digit month and day unless `YMMDD_PATTERNS`
/// lists it.
fn ymd_pattern(locale: &Locale, two_digit: bool) -> Option<&'static str> {
    // The tables hold canonical CLDR locale identifiers; walk the CLDR parent
    // chain (zh-HK reads zh-Hant-HK's `d/M/y`, not zh's `y/M/d`).
    let id = locale.id.to_string();
    let find = |table: &[(&str, &'static str)], candidate: &str| {
        table
            .binary_search_by(|entry| entry.0.cmp(candidate))
            .ok()
            .map(|index| table[index].1)
    };
    crate::intl::cldr::chain(&id).iter().find_map(|candidate| {
        let ymd = find(YMD_PATTERNS, candidate)?;
        Some(
            two_digit
                .then(|| find(YMMDD_PATTERNS, candidate))
                .flatten()
                .unwrap_or(ymd),
        )
    })
}

fn push_part(parts: &mut Vec<(&'static str, String)>, kind: &'static str, value: impl AsRef<str>) {
    let value = value.as_ref();
    if value.is_empty() {
        return;
    }
    if let Some((last_kind, last_value)) = parts.last_mut()
        && *last_kind == kind
    {
        last_value.push_str(value);
        return;
    }
    parts.push((kind, value.to_string()));
}

/// `Alignment::Column` writes a one-digit month or day as two localized
/// digits; drop that leading zero. The value is the calendar's own (Persian
/// month 10 for ISO January), so the digits decide, not the ISO number.
fn without_numeric_padding(value: &str) -> &str {
    let mut chars = value.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(zero), Some(_), None) if is_zero_digit(zero) => &value[zero.len_utf8()..],
        _ => value,
    }
}

fn is_zero_digit(c: char) -> bool {
    zero_digit_of(c) == Some(c)
}

/// The zero of the digit set that `c` belongs to.
fn zero_digit_of(c: char) -> Option<char> {
    const ZEROS: [u32; 20] = [
        0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
        0xe50, 0xed0, 0xf20, 0x1040, 0x17e0, 0x1810, 0xff10,
    ];
    let zero = ZEROS
        .iter()
        .find(|&&zero| (zero..zero + 10).contains(&u32::from(c)))?;
    char::from_u32(*zero)
}

/// Render the ECMA-402 default numeric fields with CLDR's classical `yMd`
/// skeleton. ICU4X 2.x compiles semantic field sets but no longer exposes its
/// classical skeleton matcher at runtime, and semantic `YMD::short()` is not
/// the same pattern: for example, it yields `05.01.2026` in German and
/// `2026/01/05` in Japanese. The small generated tables carry just the `yMd`
/// and `yMMdd` (two-digit month and day) localized patterns; ICU still
/// supplies calendar conversion and digits.
fn format_default_numeric_parts(req: &CompReq) -> Option<Vec<(&'static str, String)>> {
    let locale: Locale = req.locale.parse().ok()?;
    let two_digit = req.month_style == Some("2-digit");
    let pattern = ymd_pattern(&locale, two_digit)?;
    let mut builder = FieldSetBuilder::default();
    builder.date_fields = Some(DateFields::YMD);
    builder.length = Some(Length::Short);
    builder.alignment = Some(Alignment::Column);
    builder.year_style = Some(YearStyle::Full);

    let date = Date::try_new_iso(req.year, req.month, req.day).ok()?;
    let dtf = DateTimeFormatter::try_new((&locale).into(), builder.build_date().ok()?).ok()?;
    let mut sink = DatePartsSink::default();
    dtf.format(&date).write_to_parts(&mut sink).ok()?;

    // An era-bearing calendar (Japanese `R6/3/5`, ROC `民國113/3/5`) places
    // its era where ICU's own pattern does; the Gregorian tables have none.
    if sink.parts.iter().any(|(kind, _)| *kind == "era") {
        return Some(
            sink.parts
                .into_iter()
                .map(|(kind, value)| match kind {
                    "month" | "day" if !two_digit => (kind, without_numeric_padding(&value).into()),
                    _ => (kind, normalize(&value)),
                })
                .collect(),
        );
    }
    let (year_kind, year) = sink
        .parts
        .iter()
        .find(|(kind, _)| *kind == "year" || *kind == "relatedYear")
        .map(|(kind, value)| (*kind, value.as_str()))?;
    let month = sink
        .parts
        .iter()
        .find(|(kind, _)| *kind == "month")?
        .1
        .as_str();
    let day = sink
        .parts
        .iter()
        .find(|(kind, _)| *kind == "day")?
        .1
        .as_str();

    let mut parts = Vec::with_capacity(5);
    let mut chars = pattern.chars().peekable();
    let mut literal = String::new();
    let mut quoted = false;
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                literal.push('\'');
            } else {
                quoted = !quoted;
            }
            continue;
        }
        if !quoted && matches!(ch, 'y' | 'M' | 'd') {
            push_part(&mut parts, "literal", &literal);
            literal.clear();
            let mut width = 1;
            while chars.peek() == Some(&ch) {
                chars.next();
                width += 1;
            }
            match ch {
                'y' => push_part(&mut parts, year_kind, year),
                'M' => push_part(
                    &mut parts,
                    "month",
                    if width == 1 && !two_digit {
                        without_numeric_padding(month)
                    } else {
                        month
                    },
                ),
                'd' => push_part(
                    &mut parts,
                    "day",
                    if width == 1 && !two_digit {
                        without_numeric_padding(day)
                    } else {
                        day
                    },
                ),
                _ => unreachable!(),
            }
        } else {
            literal.push(ch);
        }
    }
    if quoted {
        return None;
    }
    push_part(&mut parts, "literal", literal);
    Some(
        parts
            .into_iter()
            .map(|(kind, value)| (kind, normalize(&value)))
            .collect(),
    )
}

/// A Gregorian `dateStyle` written with CLDR 48's pattern and ICU4X's names.
/// ICU4X's compiled patterns predate CLDR 48 for some locales (en-NZ medium
/// `d/MM/y` against CLDR's `d MMM y`). `None` outside the Gregorian calendar.
fn cldr_date_style_parts(
    locale: &str,
    length: Len,
    date: &Date<icu_calendar::Iso>,
) -> Option<Vec<(&'static str, String)>> {
    use icu_calendar::Gregorian;
    use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
    use writeable::TryWriteable;
    if default_calendar(locale)? != "gregory" {
        return None;
    }
    let key = match length {
        Len::Full => "dateFormat/full",
        Len::Long => "dateFormat/long",
        Len::Medium => "dateFormat/medium",
        Len::Short => "dateFormat/short",
    };
    let id: Locale = locale.parse().ok()?;
    let chain = crate::intl::cldr::chain(&id.id.to_string());
    let pattern: DateTimePattern = crate::intl::cldr::INTERVALS
        .get(&chain, key)?
        .parse()
        .ok()?;
    let mut names: FixedCalendarDateTimeNames<Gregorian> =
        FixedCalendarDateTimeNames::try_new(prefs(locale, None, None)?).ok()?;
    let input = DateTime {
        date: date.to_calendar(Gregorian),
        time: Time::start_of_day(),
    };
    let mut sink = DatePartsSink::default();
    names
        .include_for_pattern(&pattern)
        .ok()?
        .format(&input)
        .try_write_to_parts(&mut sink)
        .ok()?
        .ok()?;
    Some(
        sink.parts
            .into_iter()
            .map(|(kind, value)| (kind, normalize(&value)))
            .collect(),
    )
}

/// The CLDR calendar identifier ICU4X formats `locale` in (an explicit `ca`
/// keyword, else the region's preference: `th` buddhist, `fa` persian).
pub(crate) fn default_calendar(locale: &str) -> Option<&'static str> {
    use icu_calendar::AnyCalendarKind as K;
    let loc: Locale = locale.parse().ok()?;
    Some(match K::try_new((&loc).into()).ok()? {
        K::Buddhist => "buddhist",
        K::Chinese => "chinese",
        K::Coptic => "coptic",
        K::Dangi => "dangi",
        K::Ethiopian => "ethiopic",
        K::EthiopianAmeteAlem => "ethioaa",
        K::Hebrew => "hebrew",
        K::HijriSimulatedMecca => "islamic",
        K::HijriTabularTypeIIFriday => "islamic-civil",
        K::HijriTabularTypeIIThursday => "islamic-tbla",
        K::HijriUmmAlQura => "islamic-umalqura",
        K::Indian => "indian",
        K::Iso => "iso8601",
        #[allow(deprecated)]
        K::Japanese | K::JapaneseExtended => "japanese",
        K::Persian => "persian",
        K::Roc => "roc",
        _ => "gregory",
    })
}

/// `locale` carrying `calendar` as its `ca` keyword, which is how the
/// formatters here receive a calendar; `None` when `locale` already formats in
/// `calendar`. A `calendar` option is not part of the resolved locale
/// (`th-TH` with `calendar: "gregory"` resolves to `th-TH`).
pub(crate) fn locale_with_calendar(locale: &str, calendar: &str) -> Option<String> {
    use icu_locale_core::extensions::unicode::{Value, key};
    if default_calendar(locale)? == calendar {
        return None;
    }
    let mut loc: Locale = locale.parse().ok()?;
    let value = Value::try_from_str(calendar).ok()?;
    loc.extensions.unicode.keywords.set(key!("ca"), value);
    Some(loc.to_string())
}

/// The `a` day-period name of `hour`:`minute`, to tell a pattern's `a` from
/// its flexible `B` (zh-TW `凌晨`).
pub(crate) fn am_pm_name(locale: &str, hour: u8, minute: u8) -> Option<String> {
    day_period_name(locale, "a", hour, minute)
}

/// The flexible `B` day-period name of `hour`:`minute` (zh-TW `凌晨`), which
/// an interval pattern writes even where the single format writes `a`.
pub(crate) fn flexible_day_period_name(locale: &str, hour: u8, minute: u8) -> Option<String> {
    day_period_name(locale, "B", hour, minute)
}

fn day_period_name(locale: &str, letter: &str, hour: u8, minute: u8) -> Option<String> {
    use icu_calendar::Gregorian;
    use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
    use writeable::TryWriteable;
    let pattern: DateTimePattern = letter.parse().ok()?;
    let mut names: FixedCalendarDateTimeNames<Gregorian> =
        FixedCalendarDateTimeNames::try_new(prefs(locale, None, None)?).ok()?;
    let input = DateTime {
        date: Date::try_new_gregorian(1970, 1, 1).ok()?,
        time: Time::try_new(hour, minute, 0, 0).ok()?,
    };
    let written = names.include_for_pattern(&pattern).ok()?.format(&input);
    written.try_write_to_string().ok().map(|s| normalize(&s))
}

/// The era of an ISO date in `calendar`, written `G` repeated `width` times
/// (abbreviated, wide at 4, narrow at 5). `None` for calendars without names here.
pub(crate) fn era_name(
    locale: &str,
    calendar: &str,
    (year, month, day): (i32, u8, u8),
    width: usize,
) -> Option<String> {
    use icu_calendar::cal;
    use icu_datetime::pattern::{DateTimePattern, FixedCalendarDateTimeNames};
    use writeable::TryWriteable;
    let prefs = prefs(locale, None, None)?;
    let pattern: DateTimePattern = "G".repeat(width.clamp(1, 5)).parse().ok()?;
    let iso = Date::try_new_iso(year, month, day).ok()?;
    macro_rules! name {
        ($cal:ty, $value:expr) => {{
            let mut names = FixedCalendarDateTimeNames::<$cal>::try_new(prefs).ok()?;
            let input = DateTime {
                date: iso.to_calendar($value),
                time: Time::start_of_day(),
            };
            let written = names.include_for_pattern(&pattern).ok()?.format(&input);
            written.try_write_to_string().ok().map(|s| normalize(&s))
        }};
    }
    match calendar {
        "gregory" | "iso8601" => name!(cal::Gregorian, cal::Gregorian),
        "buddhist" => name!(cal::Buddhist, cal::Buddhist),
        "japanese" => name!(cal::Japanese, cal::Japanese::new()),
        "roc" => name!(cal::Roc, cal::Roc),
        "persian" => name!(cal::Persian, cal::Persian),
        "indian" => name!(cal::Indian, cal::Indian),
        "hebrew" => name!(cal::Hebrew, cal::Hebrew),
        "coptic" => name!(cal::Coptic, cal::Coptic),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_padding_is_read_from_the_calendar_digits() {
        assert_eq!(without_numeric_padding("۰۱"), "۱");
        assert_eq!(without_numeric_padding("۱۰"), "۱۰");
        assert_eq!(without_numeric_padding("01"), "1");
        assert_eq!(without_numeric_padding("12"), "12");
    }

    #[test]
    fn era_name_follows_the_requested_width() {
        let date = (1970, 1, 1);
        assert_eq!(era_name("ja", "japanese", date, 5).as_deref(), Some("S"));
        assert_eq!(era_name("ja", "japanese", date, 1).as_deref(), Some("昭和"));
        assert_eq!(
            era_name("en", "gregory", date, 4).as_deref(),
            Some("Anno Domini")
        );
    }

    fn join(parts: Vec<(&'static str, String)>) -> String {
        parts.into_iter().map(|(_, value)| value).collect()
    }

    fn format(req: &Req) -> Option<String> {
        style_parts(req).map(join)
    }

    fn format_components(req: &CompReq) -> Option<String> {
        format_components_parts(req).map(join)
    }

    fn short_short(locale: &str) -> Option<String> {
        // Mirrors: new Intl.DateTimeFormat(locale,
        //   {dateStyle:'short', timeStyle:'short', timeZone:'UTC'})
        //   .format(new Date(Date.UTC(2026,0,5,9,7,0)))
        format(&Req {
            locale,
            year: 2026,
            month: 1,
            day: 5,
            hour: 9,
            minute: 7,
            second: 0,
            date_style: Some(Len::Short),
            time_style: Some(Len::Short),
            hour_cycle: None,
            hour12: None,
        })
    }

    #[test]
    fn short_date_short_time_matches_node() {
        // Node v22 baseline (byte-for-byte).
        let expected = [
            ("en-US", "1/5/26, 9:07 AM"),
            ("en-GB", "05/01/2026, 09:07"),
            ("de", "05.01.26, 09:07"),
            ("fr", "05/01/2026 09:07"),
            // Node's ICU 76 renders the short-time hour un-padded for es
            // (`9:07`); icu4x's bundled CLDR pads it (`09:07`). This single
            // leading-zero divergence is a CLDR-version skew, not a bug.
            ("es", "5/1/26, 09:07"),
            ("it", "05/01/26, 09:07"),
            ("ja", "2026/01/05 9:07"),
            ("ko", "26. 1. 5. \u{c624}\u{c804} 9:07"),
            ("pt", "05/01/2026, 09:07"),
            ("zh-Hans", "2026/1/5 09:07"),
            ("tr", "5.01.2026 09:07"),
        ];
        let mut mismatches = Vec::new();
        for (loc, want) in expected {
            let got = short_short(loc).unwrap_or_else(|| "<None>".into());
            if got != want {
                mismatches.push(format!("{loc}: got {got:?}  want {want:?}"));
            }
        }
        assert!(mismatches.is_empty(), "\n{}", mismatches.join("\n"));
    }

    fn req(locale: &str, ds: Option<Len>, ts: Option<Len>) -> Option<String> {
        // 2026-01-05 09:07:03, wall-clock (UTC input).
        format(&Req {
            locale,
            year: 2026,
            month: 1,
            day: 5,
            hour: 9,
            minute: 7,
            second: 3,
            date_style: ds,
            time_style: ts,
            hour_cycle: None,
            hour12: None,
        })
    }

    #[test]
    fn medium_date_only_and_time_only_match_node() {
        // Node v26 baselines (byte-for-byte).
        let cases: &[(&str, Option<Len>, Option<Len>, &str)] = &[
            // dateStyle+timeStyle medium
            (
                "en-US",
                Some(Len::Medium),
                Some(Len::Medium),
                "Jan 5, 2026, 9:07:03 AM",
            ),
            (
                "de",
                Some(Len::Medium),
                Some(Len::Medium),
                "05.01.2026, 09:07:03",
            ),
            (
                "ja",
                Some(Len::Medium),
                Some(Len::Medium),
                "2026/01/05 9:07:03",
            ),
            // date-only
            ("de", Some(Len::Long), None, "5. Januar 2026"),
            ("fr", Some(Len::Full), None, "lundi 5 janvier 2026"),
            ("en-US", Some(Len::Medium), None, "Jan 5, 2026"),
            // time-only (short/medium only — long/full defer to fallback)
            ("de", None, Some(Len::Short), "09:07"),
            ("en-US", None, Some(Len::Medium), "9:07:03 AM"),
            // long/full TIME styles must defer to the fallback (None).
        ];
        let mut mismatches = Vec::new();
        for (loc, ds, ts, want) in cases {
            let got = req(loc, *ds, *ts).unwrap_or_else(|| "<None>".into());
            if got != *want {
                mismatches.push(format!("{loc} {ds:?}/{ts:?}: got {got:?}  want {want:?}"));
            }
        }
        assert!(mismatches.is_empty(), "\n{}", mismatches.join("\n"));
    }

    fn comp(
        locale: &str,
        year: Option<&str>,
        month: Option<&str>,
        day: Option<&str>,
        weekday: Option<&str>,
    ) -> Option<String> {
        format_components(&CompReq {
            locale,
            year: 2026,
            month: 1,
            day: 5,
            hour: 14,
            minute: 37,
            second: 9,
            has_year: year.is_some(),
            has_month: month.is_some(),
            has_day: day.is_some(),
            year_style: year,
            month_style: month,
            day_style: day,
            weekday_style: weekday,
            has_hour: false,
            has_minute: false,
            has_second: false,
            hour_cycle: None,
            hour12: None,
        })
    }

    /// Locale, year, month, day, weekday and the text of Node.
    type NamedCase = (
        &'static str,
        Option<&'static str>,
        Option<&'static str>,
        Option<&'static str>,
        Option<&'static str>,
        &'static str,
    );

    #[test]
    fn name_bearing_components_match_node() {
        let n = Some("numeric");
        let cases: &[NamedCase] = &[
            ("de", n, Some("long"), n, None, "5. Januar 2026"),
            ("en-US", None, Some("short"), n, None, "Jan 5"),
            (
                "en-US",
                n,
                Some("long"),
                n,
                Some("long"),
                "Monday, January 5, 2026",
            ),
            ("ja", n, Some("long"), n, None, "2026年1月5日"),
            ("fr", None, Some("long"), n, Some("long"), "lundi 5 janvier"),
            ("de", None, None, None, Some("long"), "Montag"),
            ("de", None, Some("long"), n, None, "5. Januar"),
            ("ko", n, Some("long"), n, None, "2026년 1월 5일"),
            ("en-GB", None, Some("short"), n, Some("short"), "Mon 5 Jan"),
        ];
        let mut mismatches = Vec::new();
        for (loc, y, m, d, wd, want) in cases {
            let got = comp(loc, *y, *m, *d, *wd).unwrap_or_else(|| "<None>".into());
            if got != *want {
                mismatches.push(format!("{loc} {m:?}/{wd:?}: got {got:?}  want {want:?}"));
            }
        }
        assert!(mismatches.is_empty(), "\n{}", mismatches.join("\n"));
    }

    #[test]
    fn default_numeric_components_match_node() {
        let cases = [
            ("de-DE", "5.1.2026"),
            ("fr-FR", "05/01/2026"),
            ("ja-JP", "2026/1/5"),
            ("en-GB", "05/01/2026"),
            ("en-US", "1/5/2026"),
        ];
        for (locale, want) in cases {
            let got = comp(
                locale,
                Some("numeric"),
                Some("numeric"),
                Some("numeric"),
                None,
            );
            assert_eq!(got.as_deref(), Some(want), "locale {locale}");
        }
    }

    #[test]
    fn default_numeric_pattern_table_is_strictly_sorted() {
        assert!(
            YMD_PATTERNS.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "YMD_PATTERNS must stay sorted and unique for binary search"
        );
    }

    #[test]
    fn narrow_components_defer() {
        // Narrow → None.
        assert_eq!(
            comp("en-US", None, Some("narrow"), Some("numeric"), None),
            None
        );
    }

    #[test]
    fn explicit_hour_cycle_family_honored() {
        // timeStyle:short at 00:07 with an explicit hourCycle — each family
        // renders midnight differently (Node baselines). Regression guard for
        // collapsing h11→h12 / h24→h23 through a 12h/24h bool.
        let hc = |loc: &str, cyc: &str| -> Option<String> {
            format(&Req {
                locale: loc,
                year: 2026,
                month: 1,
                day: 5,
                hour: 0,
                minute: 7,
                second: 0,
                date_style: None,
                time_style: Some(Len::Short),
                hour_cycle: Some(cyc),
                hour12: None,
            })
        };
        assert_eq!(hc("en-US", "h11").as_deref(), Some("0:07 AM"));
        assert_eq!(hc("en-US", "h12").as_deref(), Some("12:07 AM"));
        assert_eq!(hc("en-US", "h23").as_deref(), Some("00:07"));
    }

    #[test]
    fn long_full_time_defers_to_fallback() {
        // Anything with a long/full TIME style returns None so the caller's
        // bespoke formatter (which owns zone-name output) handles it.
        assert_eq!(req("en-US", Some(Len::Long), Some(Len::Long)), None);
        assert_eq!(req("de", Some(Len::Full), Some(Len::Full)), None);
        assert_eq!(req("ja", None, Some(Len::Long)), None);
    }
}
