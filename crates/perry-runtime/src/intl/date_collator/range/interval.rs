//! `formatRange` layout from the CLDR `intervalFormats` of the locale chain,
//! following ICU's `DateIntervalFormat`: the skeleton of the formatted fields
//! picks the closest interval skeleton, the greatest differing field picks its
//! pattern, and the pattern's fields are filled from each endpoint's parts, so
//! calendar, numbering system and names stay those of the single format.

use super::*;
use crate::intl::cldr::{self, INTERVALS};

const RS: char = '\u{1e}';
const US: char = '\u{1f}';

/// The zone-local wall-clock fields of an endpoint.
type Local = (i32, u32, u32, u32, u32, u32);

struct Endpoint<'a> {
    parts: &'a [Part],
    local: Local,
}

impl Endpoint<'_> {
    fn value(&self, ty: &str) -> Option<&str> {
        self.parts
            .iter()
            .find(|part| part.0 == ty)
            .map(|part| part.1.as_str())
    }
}

pub(super) fn range_parts(
    obj: *const ObjectHeader,
    (x, y): (f64, f64),
    temporal_kind: Option<crate::temporal::TemporalKind>,
    px: &[Part],
    py: &[Part],
) -> Vec<RangePart> {
    let locale = get_string_field(obj, KEY_LOCALE).unwrap_or_else(|| "en-US".to_string());
    let chain = cldr::chain(&locale);
    let hour_cycle = get_string_field(obj, KEY_HOUR_CYCLE);
    let local = |ms: f64| {
        let secs = dtf_zone_local_secs(obj, (ms as i64).div_euclid(1000), temporal_kind);
        crate::date::timestamp_to_components(secs)
    };
    let (lx, ly) = (local(x), local(y));
    let start = Endpoint {
        parts: px,
        local: lx,
    };
    let end = Endpoint {
        parts: py,
        local: ly,
    };
    let date_differs = (lx.0, lx.1, lx.2) != (ly.0, ly.1, ly.2);
    let glue = INTERVALS.get(&chain, "glue/medium").unwrap_or("{1}, {0}");
    let fallback_pattern = INTERVALS
        .get(&chain, "fallback")
        .unwrap_or("{0}\u{2009}\u{2013}\u{2009}{1}");
    let fallback = |a: &[Part], b: &[Part]| merge_literals(fill_fallback(fallback_pattern, a, b));

    let separator = time_zone_name_suffix(obj, temporal_kind).map(|(literal, _)| literal);
    let (px, py) = (
        &split_zone_literal(px, separator),
        &split_zone_literal(py, separator),
    );
    let (zx, zy) = (zone_start(px), zone_start(py));
    if px[zx..] != py[zy..] {
        return fallback(px, py);
    }
    let zone = &px[zx..];
    let Some(skeleton) = skeleton_of(obj, &px[..zx]) else {
        return fallback(px, py);
    };
    let has = |letters: &str| skeleton.iter().any(|(c, _)| letters.contains(*c));
    let (has_date, has_time) = (has("GyMdE"), has("aBhHms"));

    if has_date && has_time {
        if date_differs {
            return fallback(px, py);
        }
        let Some((date, time_at)) = split_date_time(&px[..zx], &py[..zy], glue) else {
            return fallback(px, py);
        };
        let time_skeleton: Vec<_> = skeleton
            .iter()
            .copied()
            .filter(|(c, _)| "aBhHms".contains(*c))
            .collect();
        let time = interval(
            (&chain, hour_cycle.as_deref()),
            &time_skeleton,
            &Endpoint {
                parts: &px[time_at..zx],
                local: lx,
            },
            &Endpoint {
                parts: &py[time_at..zy],
                local: ly,
            },
        )
        .map(|mut time| {
            append_tagged(&mut time, zone, "shared");
            time
        })
        .unwrap_or_else(|| fill_fallback(fallback_pattern, &px[time_at..], &py[time_at..]));
        return merge_literals(fill_glue(glue, &date, time));
    }
    if has_time && date_differs {
        let with_date = |end: &Endpoint, all: &[Part]| {
            let (y, m, d, ..) = end.local;
            let date = icu_component_parts(
                &locale,
                (y, m, d),
                (0, 0, 0),
                [Some("numeric"), Some("numeric"), Some("numeric"), None],
                [None; 3],
                None,
                None,
            )?;
            let glued = fill_glue(glue, &date, tagged(all.iter().cloned(), "shared"));
            Some(
                glued
                    .into_iter()
                    .map(|(ty, v, _)| (ty, v))
                    .collect::<Vec<_>>(),
            )
        };
        return match (with_date(&start, px), with_date(&end, py)) {
            (Some(a), Some(b)) => fallback(&a, &b),
            _ => fallback(px, py),
        };
    }
    let core = (
        Endpoint {
            parts: &px[..zx],
            local: lx,
        },
        Endpoint {
            parts: &py[..zy],
            local: ly,
        },
    );
    match interval((&chain, hour_cycle.as_deref()), &skeleton, &core.0, &core.1) {
        Some(mut out) => {
            append_tagged(&mut out, zone, "shared");
            merge_literals(out)
        }
        None => fallback(px, py),
    }
}

/// `parts` with a zone literal that also carries the pattern's trailing text
/// (`literal= Uhr ;timeZoneName=UTC`) split back into that text and the zone's
/// own `separator`, so the interval pattern's `Uhr` is not written twice.
fn split_zone_literal(parts: &[Part], separator: Option<&str>) -> Vec<Part> {
    let mut out = parts.to_vec();
    if let (Some(sep), [.., (lit, text), (zone, _)]) = (separator, parts)
        && *lit == "literal"
        && *zone == "timeZoneName"
        && text.len() > sep.len()
        && let Some(head) = text.strip_suffix(sep)
    {
        let at = out.len() - 2;
        out.splice(
            at..=at,
            [("literal", head.to_string()), ("literal", sep.to_string())],
        );
    }
    out
}

/// Index of a trailing `literal` + `timeZoneName` pair, else `parts.len()`.
fn zone_start(parts: &[Part]) -> usize {
    match parts {
        [.., (lit, _), (zone, _)] if *lit == "literal" && *zone == "timeZoneName" => {
            parts.len() - 2
        }
        _ => parts.len(),
    }
}

/// The ICU-normalized skeleton of the formatted fields: numeric month, day and
/// time fields have width 1, a short weekday is `E`, and the year keeps a
/// two-digit width. `None` for a field CLDR intervals do not cover.
fn skeleton_of(obj: *const ObjectHeader, parts: &[Part]) -> Option<Vec<(char, usize)>> {
    let date_style = get_string_field(obj, KEY_DATE_STYLE);
    let long_style = matches!(date_style.as_deref(), Some("long" | "full"));
    let text_width = |key: &str, fallback: usize| match get_string_field(obj, key).as_deref() {
        Some("long") => 4,
        Some("narrow") => 5,
        Some("short") => 3,
        _ => fallback,
    };
    let has_period = parts.iter().any(|part| part.0 == "dayPeriod");
    let mut out = Vec::new();
    for (ty, value) in parts {
        let field = match *ty {
            "literal" => continue,
            "era" => ('G', text_width(KEY_ERA, 1)),
            "year" => (
                'y',
                if digit_values(value).is_some_and(|d| d.len() == 2) {
                    2
                } else {
                    1
                },
            ),
            "month" if digit_values(value).is_some() => ('M', 1),
            "month" => ('M', text_width(KEY_MONTH, if long_style { 4 } else { 3 })),
            "day" => ('d', 1),
            "weekday" => {
                let width = text_width(
                    KEY_WEEKDAY,
                    if date_style.as_deref() == Some("full") {
                        4
                    } else {
                        1
                    },
                );
                ('E', if width == 3 { 1 } else { width })
            }
            "dayPeriod" if get_string_field(obj, KEY_DAY_PERIOD).is_some() => ('B', 1),
            // CLDR interval skeletons leave `a` implied by `h`.
            "dayPeriod" => continue,
            "hour" => (if has_period { 'h' } else { 'H' }, 1),
            "minute" => ('m', 1),
            "second" => ('s', 1),
            _ => return None,
        };
        if !out.iter().any(|(c, _)| *c == field.0) {
            out.push(field);
        }
    }
    Some(out)
}

/// Split matching date-and-time endpoints into the shared date parts (with the
/// part of the joining literal that belongs to the date, as in Korean
/// `1970. 1. 1. 오전`) and the index where the time parts start. The time must
/// follow the date, as the `{1}…{0}` glue writes it.
fn split_date_time(px: &[Part], py: &[Part], glue: &str) -> Option<(Vec<Part>, usize)> {
    let types = |parts: &[Part]| parts.iter().map(|part| part.0).collect::<Vec<_>>();
    if types(px) != types(py) {
        return None;
    }
    let is_time = |ty: &str| matches!(ty, "hour" | "minute" | "second" | "dayPeriod");
    let time_at = px.iter().position(|part| is_time(part.0))?;
    let last_date = px[..time_at].iter().rposition(|part| part.0 != "literal")?;
    if px[time_at..]
        .iter()
        .any(|part| part.0 != "literal" && !is_time(part.0))
    {
        return None;
    }
    let joiner: String = px[last_date + 1..time_at]
        .iter()
        .map(|part| part.1.as_str())
        .collect();
    let middle = glue.strip_prefix("{1}")?.strip_suffix("{0}")?;
    let mut date = px[..=last_date].to_vec();
    if let Some(own) = joiner.strip_suffix(middle).filter(|own| !own.is_empty()) {
        date.push(("literal", own.to_string()));
    }
    Some((date, time_at))
}

/// The CLDR interval of `start`..`end` over `skeleton`, or `None` when no
/// interval pattern covers the skeleton and its greatest difference.
fn interval(
    (chain, hour_cycle): (&[String], Option<&str>),
    skeleton: &[(char, usize)],
    start: &Endpoint,
    end: &Endpoint,
) -> Option<Vec<RangePart>> {
    let key = greatest_difference(skeleton, start, end)?;
    let (candidate, items) = best_candidate(chain, skeleton)?;
    let mut previous = None;
    let pattern = items.split(RS).find_map(|item| {
        let (field, pattern) = match item.split_once(US) {
            Some((field, pattern)) => (field, pattern),
            None => (item, previous?),
        };
        previous = Some(pattern);
        (field.chars().eq([key])).then_some(pattern)
    })?;
    let mut tokens = tokenize(pattern);
    adjust_widths(&mut tokens, &candidate, skeleton);
    apply_hour_cycle(&mut tokens, hour_cycle);
    let split = first_repeat(&tokens)?;
    let (first, second) = tokens.split_at(split);
    let common: Vec<char> = first
        .iter()
        .filter_map(Token::letter)
        .filter(|c| {
            second
                .iter()
                .filter_map(Token::letter)
                .any(|d| same_field(*c, d))
        })
        .collect();
    let mut out = Vec::new();
    render_half(&mut out, first, &common, start, "startRange")?;
    render_half(&mut out, second, &common, end, "endRange")?;
    Some(out)
}

/// The skeleton letter whose interval pattern applies: the largest field that
/// differs between the endpoints, `None` when it is not formatted.
fn greatest_difference(
    skeleton: &[(char, usize)],
    start: &Endpoint,
    end: &Endpoint,
) -> Option<char> {
    let has = |c: char| skeleton.iter().any(|(d, _)| *d == c);
    let shown = |ty: &str| start.value(ty) != end.value(ty);
    let (a, b) = (start.local, end.local);
    let hour_letter = if has('h') { 'h' } else { 'H' };
    let checks = [
        ('G', has('G') && shown("era")),
        ('y', if has('y') { shown("year") } else { a.0 != b.0 }),
        ('M', if has('M') { shown("month") } else { a.1 != b.1 }),
        ('d', if has('d') { shown("day") } else { a.2 != b.2 }),
        ('B', has('B') && shown("dayPeriod")),
        (if has('h') { 'a' } else { 'H' }, (a.3 < 12) != (b.3 < 12)),
        (hour_letter, a.3 != b.3),
        ('m', a.4 != b.4),
    ];
    let (letter, _) = checks.into_iter().find(|(_, differs)| *differs)?;
    (has(letter) || letter == 'a').then_some(letter)
}

/// The interval skeleton with the same fields as `skeleton` and the smallest
/// width distance, from the most specific locale that defines one.
fn best_candidate(
    chain: &[String],
    skeleton: &[(char, usize)],
) -> Option<(Vec<(char, usize)>, &'static str)> {
    let mut best: Option<(usize, Vec<(char, usize)>, &'static str)> = None;
    let mut seen = Vec::new();
    for locale in chain {
        for (key, value) in INTERVALS.entries(locale) {
            if key == "fallback" || key.starts_with("glue/") || seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let candidate = parse_skeleton(key);
            if candidate.len() != skeleton.len() {
                continue;
            }
            let mut distance = 0;
            for (c, width) in skeleton {
                let Some((_, cw)) = candidate.iter().find(|(d, _)| d == c) else {
                    distance = usize::MAX;
                    break;
                };
                if *c == 'M' && (*width >= 3) != (*cw >= 3) {
                    distance += 0x100;
                }
                distance += width.abs_diff(*cw);
            }
            if distance != usize::MAX && best.as_ref().is_none_or(|(d, ..)| distance < *d) {
                best = Some((distance, candidate, value));
            }
        }
    }
    best.map(|(_, candidate, value)| (candidate, value))
}

fn parse_skeleton(key: &str) -> Vec<(char, usize)> {
    let mut out: Vec<(char, usize)> = Vec::new();
    for c in key.chars() {
        let c = if c == 'L' { 'M' } else { c };
        match out.last_mut() {
            Some((d, n)) if *d == c => *n += 1,
            _ => out.push((c, 1)),
        }
    }
    out
}

#[derive(Clone, PartialEq, Debug)]
enum Token {
    Field(char, usize),
    Literal(String),
}

impl Token {
    fn letter(&self) -> Option<char> {
        match self {
            Token::Field(c, _) => Some(*c),
            Token::Literal(_) => None,
        }
    }
}

fn tokenize(pattern: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut literal = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                literal.push('\'');
                continue;
            }
            while let Some(q) = chars.next() {
                if q == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                        literal.push('\'');
                        continue;
                    }
                    break;
                }
                literal.push(q);
            }
        } else if c.is_ascii_alphabetic() {
            if !literal.is_empty() {
                out.push(Token::Literal(std::mem::take(&mut literal)));
            }
            let mut count = 1;
            while chars.peek() == Some(&c) {
                chars.next();
                count += 1;
            }
            out.push(Token::Field(c, count));
        } else {
            // ICU's narrow and no-break spaces print as the space Perry's
            // single-date formats use.
            literal.push(if matches!(c, '\u{202f}' | '\u{a0}') {
                ' '
            } else {
                c
            });
        }
    }
    if !literal.is_empty() {
        out.push(Token::Literal(literal));
    }
    out
}

/// ICU `adjustFieldWidth`: a pattern field written at the candidate
/// skeleton's width takes the requested, longer width of the same kind.
fn adjust_widths(tokens: &mut [Token], candidate: &[(char, usize)], skeleton: &[(char, usize)]) {
    for token in tokens {
        let Token::Field(c, count) = token else {
            continue;
        };
        let key = match *c {
            'L' => 'M',
            'c' => 'E',
            other => other,
        };
        let (Some((_, cw)), Some((_, want))) = (
            candidate.iter().find(|(d, _)| *d == key),
            skeleton.iter().find(|(d, _)| *d == key),
        ) else {
            continue;
        };
        let text = |n: usize| key != 'M' || n >= 3;
        if *count == *cw && *want > *cw && text(*cw) == text(*want) {
            *count = *want;
        }
    }
}

/// `hourCycle: "h11"` and `"h24"` turn the pattern's `h` into `K` and its `H`
/// into `k`; ICU leaves a locale's `K` under `"h12"` (ja `午前0時`).
fn apply_hour_cycle(tokens: &mut [Token], hour_cycle: Option<&str>) {
    for token in tokens {
        if let Token::Field(c, _) = token {
            *c = match (*c, hour_cycle) {
                ('h', Some("h11")) => 'K',
                ('H', Some("h24")) => 'k',
                (other, _) => other,
            };
        }
    }
}

fn same_field(a: char, b: char) -> bool {
    let class = |c: char| match c {
        'L' => 'M',
        'c' | 'e' => 'E',
        'H' | 'K' | 'k' => 'h',
        other => other,
    };
    class(a) == class(b)
}

/// Index of the first field that repeats a field before it: where the end
/// date's half of the pattern begins.
fn first_repeat(tokens: &[Token]) -> Option<usize> {
    let mut seen = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if let Token::Field(c, _) = token {
            if seen.iter().any(|d| same_field(*c, *d)) {
                return Some(i);
            }
            seen.push(*c);
        }
    }
    None
}

/// Render one half of a pattern: the span from the first to the last field
/// the halves share takes `source`; what lies outside it is shared.
fn render_half(
    out: &mut Vec<RangePart>,
    half: &[Token],
    common: &[char],
    end: &Endpoint,
    source: &'static str,
) -> Option<()> {
    let in_common = |t: &Token| {
        t.letter()
            .is_some_and(|c| common.iter().any(|d| same_field(c, *d)))
    };
    let first = half.iter().position(in_common);
    let last = half.iter().rposition(in_common);
    for (i, token) in half.iter().enumerate() {
        let tag = match (first, last) {
            (Some(f), Some(l)) if (f..=l).contains(&i) => source,
            _ => "shared",
        };
        let part = match token {
            Token::Literal(text) => ("literal", text.clone()),
            Token::Field(c, count) => render_field(*c, *count, end)?,
        };
        out.push((part.0, part.1, tag));
    }
    Some(())
}

fn render_field(letter: char, count: usize, end: &Endpoint) -> Option<Part> {
    let numeric = |ty: &'static str, value: Option<u32>| -> Option<Part> {
        let shown = end.value(ty)?;
        let (zero, digits) = zero_and_digits(shown)?;
        let n = match value {
            Some(n) => n,
            None => digits.iter().fold(0u32, |acc, d| acc * 10 + d),
        };
        Some((ty, pad(n, count, zero)))
    };
    let text = |ty: &'static str| end.value(ty).map(|v| (ty, v.to_string()));
    let (.., hour, minute, second) = end.local;
    match letter {
        'G' => text("era"),
        'y' if count == 2 => {
            let shown = end.value("year")?;
            let (zero, digits) = zero_and_digits(shown)?;
            Some((
                "year",
                pad(digits.iter().fold(0, |acc, d| acc * 10 + d) % 100, 2, zero),
            ))
        }
        'y' => text("year"),
        'M' | 'L' if count >= 3 => end
            .value("month")
            .filter(|v| digit_values(v).is_none())
            .map(|v| ("month", v.to_string())),
        'M' | 'L' => numeric("month", None),
        'd' => numeric("day", None),
        'E' | 'c' => text("weekday"),
        'a' | 'b' | 'B' => text("dayPeriod"),
        'h' => numeric("hour", Some((hour + 11) % 12 + 1)),
        'K' => numeric("hour", Some(hour % 12)),
        'H' => numeric("hour", Some(hour)),
        'k' => numeric("hour", Some(if hour == 0 { 24 } else { hour })),
        'm' => numeric("minute", Some(minute)),
        's' => numeric("second", Some(second)),
        _ => None,
    }
}

/// Decimal zero digits of the numbering systems Intl formats with.
const ZEROS: [u32; 20] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xe50, 0xed0, 0xf20, 0x1040, 0x17e0, 0x1810, 0xff10,
];

fn digit_values(value: &str) -> Option<Vec<u32>> {
    zero_and_digits(value).map(|(_, digits)| digits)
}

/// The zero digit and digit values of an all-digit `value`.
fn zero_and_digits(value: &str) -> Option<(u32, Vec<u32>)> {
    let first = value.chars().next()? as u32;
    let zero = *ZEROS.iter().find(|z| (**z..*z + 10).contains(&first))?;
    let digits = value
        .chars()
        .map(|c| (c as u32).checked_sub(zero).filter(|d| *d < 10))
        .collect::<Option<Vec<_>>>()?;
    Some((zero, digits))
}

fn pad(n: u32, width: usize, zero: u32) -> String {
    format!("{n:0width$}")
        .chars()
        .map(|c| char::from_u32(zero + c.to_digit(10).unwrap()).unwrap())
        .collect()
}

/// `{0}`/`{1}` of an `intervalFormatFallback` pattern filled with the whole
/// endpoints, its literal text shared.
fn fill_fallback(pattern: &str, start: &[Part], end: &[Part]) -> Vec<RangePart> {
    let mut out = Vec::new();
    for (i, piece) in pattern.split('{').enumerate() {
        let rest = match (i, piece.as_bytes()) {
            (0, _) => piece,
            (_, [b'0', b'}', ..]) => {
                append_tagged(&mut out, start, "startRange");
                &piece[2..]
            }
            (_, [b'1', b'}', ..]) => {
                append_tagged(&mut out, end, "endRange");
                &piece[2..]
            }
            _ => piece,
        };
        if !rest.is_empty() {
            out.push(("literal", rest.to_string(), "shared"));
        }
    }
    out
}

/// A `dateTimeFormats` glue with `{1}` the shared date and `{0}` the time.
fn fill_glue(glue: &str, date: &[Part], time: Vec<RangePart>) -> Vec<RangePart> {
    let mut out = Vec::new();
    let mut time = Some(time);
    for (i, piece) in glue.split('{').enumerate() {
        let rest = match (i, piece.as_bytes()) {
            (0, _) => piece,
            (_, [b'1', b'}', ..]) => {
                append_tagged(&mut out, date, "shared");
                &piece[2..]
            }
            (_, [b'0', b'}', ..]) => {
                out.extend(time.take().unwrap_or_default());
                &piece[2..]
            }
            _ => piece,
        };
        if !rest.is_empty() {
            out.push(("literal", rest.to_string(), "shared"));
        }
    }
    out
}

/// Join adjacent literals of one source, as ICU writes a pattern's literal run.
fn merge_literals(parts: Vec<RangePart>) -> Vec<RangePart> {
    let mut out: Vec<RangePart> = Vec::with_capacity(parts.len());
    for part in parts {
        match out.last_mut() {
            Some(last) if last.0 == "literal" && part.0 == "literal" && last.2 == part.2 => {
                last.1.push_str(&part.1);
            }
            _ => out.push(part),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_reads_quotes_and_splits_at_the_first_repeat() {
        let tokens = tokenize("HH:mm–HH:mm 'Uhr' ''");
        assert_eq!(tokens.last(), Some(&Token::Literal(" Uhr '".to_string())));
        assert_eq!(first_repeat(&tokens), Some(4));
        assert_eq!(first_repeat(&tokenize("aK時mm分～K時mm分")), Some(5));
    }

    #[test]
    fn numerals_keep_their_digit_set() {
        assert_eq!(zero_and_digits("۱۰"), Some((0x6f0, vec![1, 0])));
        assert_eq!(pad(1, 2, 0x6f0), "۰۱");
        assert_eq!(zero_and_digits("Jan"), None);
    }
}
