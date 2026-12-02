//! CLDR number patterns for `Intl.NumberFormat` (`intl-full-data`), following
//! ICU4C's number pipeline as V8 drives it:
//!
//! * the *inner* body is the rounded digits (grouping from the pattern and the
//!   locale's minimumGroupingDigits, digits in the numbering system);
//! * the *middle* modifier is the locale pattern's prefix/suffix — decimal,
//!   percent, currency or accounting, or the compact pattern for the value's
//!   magnitude — with ICU's sign rules (explicit negative subpatterns, `+`
//!   replacing `-`, approximately) and currency spacing;
//! * the *outer* modifier is the CLDR long name of a unit or currency
//!   (`{0} Kilobyte`, `{0} {1}`), chosen by the plural form of the formatted
//!   number, including `x-per-y` composition.
//!
//! The three layers stay separate so `formatRange` can collapse them like ICU.

use super::cldr::{self, NUMBERS, UNITS};
use super::number_format::{
    compact_round, decimal_msd_exponent, grouping_enabled, push_grouped_integer,
    round_fraction_or_increment, round_to_significant, set_round_ctx, DecimalGrouping, NfResolved,
};

pub(crate) type Part = (&'static str, String);

/// One formatted number, split into ICU's modifier layers.
pub(crate) struct Layers {
    pub(crate) outer_prefix: Vec<Part>,
    pub(crate) middle_prefix: Vec<Part>,
    pub(crate) inner: Vec<Part>,
    pub(crate) middle_suffix: Vec<Part>,
    pub(crate) outer_suffix: Vec<Part>,
    /// Identity of the middle modifier (pattern, sign, currency) for range collapsing.
    pub(crate) middle_key: String,
    /// Identity of the outer long-name handler (unit/currency + width), if any.
    pub(crate) outer_key: Option<String>,
    /// The rounded magnitude as a plain decimal string (plural operands) and its compact exponent.
    pub(crate) digits: String,
    pub(crate) exponent: u8,
    /// The long name has no `{0}` (ar `ساعة` for 1): `format` shows only the
    /// name, while a range still shows the number.
    pub(crate) number_hidden: bool,
}

impl Layers {
    pub(crate) fn parts(self) -> Vec<Part> {
        let mut out = self.outer_prefix;
        if !self.number_hidden {
            out.extend(self.middle_prefix);
            out.extend(self.inner);
            out.extend(self.middle_suffix);
        }
        out.extend(self.outer_suffix);
        merge(out)
    }
}

/// Merge runs of adjacent parts that ICU reports as one field.
pub(crate) fn merge(parts: Vec<Part>) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::with_capacity(parts.len());
    for (kind, value) in parts {
        if value.is_empty() {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.0 == kind && matches!(kind, "literal" | "compact" | "unit" | "currency") {
                last.1.push_str(&value);
                continue;
            }
        }
        out.push((kind, value));
    }
    out
}

// ------------------------------------------------------------------ locale data

pub(crate) struct NumberData {
    pub(crate) chain: Vec<String>,
    pub(crate) ns: String,
}

impl NumberData {
    pub(crate) fn new(locale: &str, ns: &str) -> Self {
        NumberData {
            chain: cldr::chain(locale),
            ns: ns.to_string(),
        }
    }

    /// `<ns>/<key>`, falling back to the `latn` data (ICU's numbering-system fallback).
    pub(crate) fn get(&self, key: &str) -> Option<&'static str> {
        NUMBERS
            .get(&self.chain, &format!("{}/{key}", self.ns))
            .or_else(|| {
                (self.ns != "latn")
                    .then(|| NUMBERS.get(&self.chain, &format!("latn/{key}")))
                    .flatten()
            })
    }

    pub(crate) fn symbol(&self, name: &str) -> &'static str {
        self.get(&format!("sym/{name}")).unwrap_or(match name {
            "decimal" => ".",
            "group" => ",",
            "percentSign" => "%",
            "plusSign" => "+",
            "minusSign" => "-",
            "approximatelySign" => "~",
            "exponential" => "E",
            "infinity" => "∞",
            "nan" => "NaN",
            "perMille" => "‰",
            "timeSeparator" => ":",
            _ => "",
        })
    }

    fn min_grouping(&self) -> usize {
        NUMBERS
            .get(&self.chain, "mingroup")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1)
    }
}

/// The locale's default numbering system (`ar-EG` → `arab`).
pub(crate) fn default_numbering_system(locale: &str) -> Option<&'static str> {
    NUMBERS.get(&cldr::chain(locale), "nu")
}

// ------------------------------------------------------------------ pattern strings

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Token {
    Literal(char),
    Minus,
    Plus,
    Percent,
    PerMille,
    Approx,
    Currency(usize),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Sub {
    prefix: Vec<Token>,
    suffix: Vec<Token>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Pattern {
    pos: Sub,
    neg: Option<Sub>,
    grouping: (usize, usize),
    /// False for a digit-less compact pattern (fr `mille`): the number is not shown.
    has_body: bool,
}

fn tokenize(raw: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut chars = raw.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if c == '\'' {
            if chars.peek() == Some(&'\'') {
                chars.next();
                out.push(Token::Literal('\''));
            } else {
                quoted = !quoted;
            }
            continue;
        }
        if quoted {
            out.push(Token::Literal(c));
            continue;
        }
        out.push(match c {
            '-' => Token::Minus,
            '+' => Token::Plus,
            '%' => Token::Percent,
            '‰' => Token::PerMille,
            '~' => Token::Approx,
            '¤' => {
                let mut n = 1;
                while chars.peek() == Some(&'¤') {
                    chars.next();
                    n += 1;
                }
                Token::Currency(n)
            }
            c => Token::Literal(c),
        });
    }
    out
}

fn is_body_char(c: char) -> bool {
    matches!(c, '#' | '0'..='9' | '@' | ',' | '.')
}

/// Split one subpattern into raw prefix / number body / raw suffix (quotes kept).
fn split_sub(sub: &str) -> (String, String, String) {
    let mut prefix = String::new();
    let mut body = String::new();
    let mut suffix = String::new();
    let mut state = 0; // 0 prefix, 1 body, 2 suffix
    let mut quoted = false;
    let mut chars = sub.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\'' {
            quoted = !quoted;
        }
        if state == 0 && !quoted && c != '\'' && is_body_char(c) {
            state = 1;
        }
        if state == 1 {
            let exp = c == 'E' && !quoted;
            if is_body_char(c) || exp || (c == '+' && body.ends_with('E')) {
                body.push(c);
                continue;
            }
            state = 2;
        }
        if c == '*' && !quoted {
            // Padding: `*x` — the pad character is not part of the affix.
            chars.next();
            continue;
        }
        if state == 0 {
            prefix.push(c);
        } else {
            suffix.push(c);
        }
    }
    (prefix, body, suffix)
}

fn grouping_of(body: &str) -> (usize, usize) {
    let int = body.split(['.', 'E']).next().unwrap_or("");
    let groups: Vec<&str> = int.split(',').collect();
    match groups.len() {
        0 | 1 => (0, 0),
        2 => {
            let p = groups[1].len();
            (p, p)
        }
        n => (groups[n - 1].len(), groups[n - 2].len()),
    }
}

pub(crate) fn parse_pattern(pattern: &str) -> Pattern {
    let mut subs = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in pattern.chars() {
        if c == '\'' {
            quoted = !quoted;
        }
        if c == ';' && !quoted {
            subs.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    subs.push(current);
    let (p, body, s) = split_sub(&subs[0]);
    let pos = Sub {
        prefix: tokenize(&p),
        suffix: tokenize(&s),
    };
    let neg = subs.get(1).map(|n| {
        let (p, _, s) = split_sub(n);
        Sub {
            prefix: tokenize(&p),
            suffix: tokenize(&s),
        }
    });
    Pattern {
        pos,
        neg,
        grouping: grouping_of(&body),
        has_body: !body.is_empty(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SignType {
    None,
    Neg,
    Pos,
}

/// ICU PatternStringUtils::patternInfoToStringBuilder: the affix tokens to render.
fn affix(pattern: &Pattern, prefix: bool, sign: SignType, approx: bool) -> Vec<Token> {
    let has = |sub: &Sub, t: &Token| sub.prefix.contains(t) || sub.suffix.contains(t);
    let plus_replaces_minus = sign == SignType::Pos && !has(&pattern.pos, &Token::Plus);
    let use_neg = pattern.neg.as_ref().is_some_and(|neg| {
        sign == SignType::Neg || (has(neg, &Token::Minus) && (plus_replaces_minus || approx))
    });
    let sub = if use_neg {
        pattern.neg.as_ref().unwrap()
    } else {
        &pattern.pos
    };
    let raw = if prefix { &sub.prefix } else { &sub.suffix };
    let prepend = prefix && !use_neg && (sign == SignType::Neg || plus_replaces_minus || approx);
    let sign_tokens: Vec<Token> = if approx {
        if plus_replaces_minus {
            vec![Token::Approx, Token::Plus]
        } else if sign == SignType::Neg {
            vec![Token::Approx, Token::Minus]
        } else {
            vec![Token::Approx]
        }
    } else if plus_replaces_minus {
        vec![Token::Plus]
    } else {
        vec![Token::Minus]
    };
    let mut out = Vec::new();
    if prepend {
        out.extend(sign_tokens.iter().cloned());
    }
    for t in raw {
        if *t == Token::Minus && (plus_replaces_minus || approx) {
            out.extend(sign_tokens.iter().cloned());
        } else {
            out.push(t.clone());
        }
    }
    out
}

fn is_bidi_mark(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{61c}')
}

/// A symbol whose bidi marks V8 reports as literal parts (`؜-` → literal + minusSign).
fn push_symbol(out: &mut Vec<Part>, kind: &'static str, symbol: &str) {
    let mut run = String::new();
    let mut run_kind = "";
    for c in symbol.chars() {
        let k = if is_bidi_mark(c) { "literal" } else { kind };
        if k != run_kind && !run.is_empty() {
            out.push((run_kind, std::mem::take(&mut run)));
        }
        run_kind = k;
        run.push(c);
    }
    if !run.is_empty() {
        out.push((run_kind, run));
    }
}

/// Affix text that ICU tags with `field` (compact, unit): white space (and
/// bidi marks) at either end are literal parts, the text between them — inner
/// spaces included (`kilometers per hour`) — is the field.
pub(crate) fn push_field_text(out: &mut Vec<Part>, field: &'static str, text: &str) {
    let edge = |c: char| c.is_whitespace() || is_bidi_mark(c);
    let core = text.trim_matches(edge);
    if core.is_empty() {
        out.push(("literal", text.to_string()));
        return;
    }
    let start = text.find(core).unwrap_or(0);
    out.push(("literal", text[..start].to_string()));
    out.push((field, core.to_string()));
    out.push(("literal", text[start + core.len()..].to_string()));
}

pub(crate) struct Ctx<'a> {
    pub(crate) data: &'a NumberData,
    pub(crate) currency: Option<&'a str>,
    /// Literal text field: "literal" for decimal/currency patterns, "compact" for compact ones.
    pub(crate) literal_field: &'static str,
}

fn render(tokens: &[Token], ctx: &Ctx<'_>) -> Vec<Part> {
    let mut out = Vec::new();
    let mut run = String::new();
    let flush = |out: &mut Vec<Part>, run: &mut String| {
        if run.is_empty() {
            return;
        }
        if ctx.literal_field == "literal" {
            out.push(("literal", std::mem::take(run)));
        } else {
            push_field_text(out, ctx.literal_field, run);
            run.clear();
        }
    };
    for t in tokens {
        if let Token::Literal(c) = t {
            run.push(*c);
            continue;
        }
        flush(&mut out, &mut run);
        match t {
            Token::Literal(_) => {}
            Token::Minus => push_symbol(&mut out, "minusSign", ctx.data.symbol("minusSign")),
            Token::Plus => push_symbol(&mut out, "plusSign", ctx.data.symbol("plusSign")),
            Token::Percent => push_symbol(&mut out, "percentSign", ctx.data.symbol("percentSign")),
            Token::PerMille => push_symbol(&mut out, "permille", ctx.data.symbol("perMille")),
            Token::Approx => push_symbol(
                &mut out,
                "approximatelySign",
                ctx.data.symbol("approximatelySign"),
            ),
            Token::Currency(n) => {
                let text = match (n, ctx.currency) {
                    (_, None) => String::new(),
                    (2, Some(code)) => code.to_string(),
                    (_, Some(symbol)) => symbol.to_string(),
                };
                out.push(("currency", text));
            }
        }
    }
    flush(&mut out, &mut run);
    out
}

/// `[[:^S:]&[:^Z:]]` — not a symbol, not a separator (CLDR currencyMatch).
fn currency_match(c: char) -> bool {
    use icu_properties::props::{GeneralCategory, GeneralCategoryGroup};
    let gc = icu_properties::CodePointMapData::<GeneralCategory>::new().get(c);
    !GeneralCategoryGroup::Symbol.contains(gc) && !GeneralCategoryGroup::Separator.contains(gc)
}

/// ICU CurrencySpacingEnabledModifier: insert the locale's `insertBetween`
/// between a letter-ending currency affix and a digit.
fn apply_currency_spacing(
    data: &NumberData,
    prefix: &mut Vec<Part>,
    inner: &[Part],
    suffix: &mut Vec<Part>,
) {
    let insert = data
        .get("spacing")
        .and_then(|v| v.split(cldr::RS).nth(2))
        .unwrap_or("\u{a0}");
    let first_digit = inner
        .first()
        .and_then(|(_, v)| v.chars().next())
        .is_some_and(|c| c.is_numeric());
    let last_digit = inner
        .last()
        .and_then(|(_, v)| v.chars().last())
        .is_some_and(|c| c.is_numeric());
    if let Some((kind, value)) = prefix.last() {
        if *kind == "currency" && first_digit && value.chars().last().is_some_and(currency_match) {
            prefix.push(("literal", insert.to_string()));
        }
    }
    if let Some((kind, value)) = suffix.first() {
        if *kind == "currency" && last_digit && value.chars().next().is_some_and(currency_match) {
            suffix.insert(0, ("literal", insert.to_string()));
        }
    }
}

/// The middle layer: prefix and suffix of `pattern` around `inner`.
pub(crate) fn middle(
    pattern: &Pattern,
    ctx: &Ctx<'_>,
    sign: SignType,
    approx: bool,
    inner: &[Part],
) -> (Vec<Part>, Vec<Part>) {
    let mut prefix = render(&affix(pattern, true, sign, approx), ctx);
    let mut suffix = render(&affix(pattern, false, sign, approx), ctx);
    if ctx.currency.is_some() {
        apply_currency_spacing(ctx.data, &mut prefix, inner, &mut suffix);
    }
    (prefix, suffix)
}

// ------------------------------------------------------------------ digits

/// The inner body for already-rounded `(int, frac)` digits.
pub(crate) fn body(
    r: &NfResolved,
    data: &NumberData,
    grouping: DecimalGrouping,
    int: &str,
    frac: &str,
) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut i_out = int.to_string();
    while (i_out.len() as u32) < r.min_int {
        i_out.insert(0, '0');
    }
    let group = data.symbol("group");
    let enabled = grouping_enabled(&r.use_grouping, i_out.len(), grouping);
    let mut grouped = Vec::new();
    push_grouped_integer(&mut grouped, &i_out, '\u{0}', enabled, grouping);
    for (kind, value) in grouped {
        parts.push((
            kind,
            if kind == "group" {
                group.to_string()
            } else {
                value
            },
        ));
    }
    if !frac.is_empty() {
        parts.push(("decimal", data.symbol("decimal").to_string()));
        parts.push(("fraction", frac.to_string()));
    }
    parts
}

/// Shift the decimal point of `(int, frac)` by `k` places (negative = left).
fn shift(int: &str, frac: &str, k: i32) -> (String, String) {
    let digits = format!("{int}{frac}");
    let point = int.len() as i32 + k;
    let (i, f) = if point <= 0 {
        (
            "0".to_string(),
            format!("{}{}", "0".repeat((-point) as usize), digits),
        )
    } else if point as usize >= digits.len() {
        (
            format!("{digits}{}", "0".repeat(point as usize - digits.len())),
            String::new(),
        )
    } else {
        (
            digits[..point as usize].to_string(),
            digits[point as usize..].to_string(),
        )
    };
    let i = i.trim_start_matches('0');
    let i = if i.is_empty() { "0" } else { i };
    (i.to_string(), f.trim_end_matches('0').to_string())
}

pub(crate) fn decimal_string(int: &str, frac: &str) -> String {
    if frac.is_empty() {
        int.to_string()
    } else {
        format!("{int}.{frac}")
    }
}

/// CLDR compact patterns (`<exp>/<count>[/alpha]` pairs) of one style.
pub(crate) struct Compact {
    entries: Vec<(u8, &'static str, &'static str)>,
    largest: u8,
}

impl Compact {
    pub(crate) fn load(data: &NumberData, key: &str) -> Option<Self> {
        let value = data.get(key)?;
        let mut entries = Vec::new();
        let mut largest = 0;
        for (k, pattern) in cldr::pairs(value) {
            let mut it = k.split('/');
            let (Some(exp), Some(count)) = (it.next(), it.next()) else {
                continue;
            };
            if it.next().is_some() {
                continue; // alphaNextToNumber variants: ICU 78 does not select them.
            }
            let Ok(exp) = exp.parse::<u8>() else { continue };
            largest = largest.max(exp);
            entries.push((exp, count, pattern));
        }
        Some(Compact { entries, largest })
    }

    fn pattern(&self, exp: u8, count: &str) -> Option<&'static str> {
        self.entries
            .iter()
            .find(|(e, c, _)| *e == exp && *c == count)
            .map(|(_, _, p)| *p)
    }

    /// ICU CompactData::getMultiplier: `-(magnitude - zeros + 1)`, 0 for "0".
    fn multiplier(&self, magnitude: i32) -> i32 {
        if magnitude < 0 {
            return 0;
        }
        let exp = (magnitude as u8).min(self.largest);
        let Some(pattern) = self.pattern(exp, "other") else {
            return 0;
        };
        if pattern == "0" {
            return 0;
        }
        let zeros = pattern.chars().filter(|c| *c == '0').count() as i32;
        zeros - exp as i32 - 1
    }

    /// ICU CompactData::getPattern (explicit 0/1, then the plural, then other).
    fn select(
        &self,
        magnitude: i32,
        locale: &str,
        digits: &str,
        exponent: u8,
    ) -> Option<&'static str> {
        if magnitude < 0 {
            return None;
        }
        let exp = (magnitude as u8).min(self.largest);
        let integer = !digits.contains('.');
        let mut found = None;
        if integer && digits == "0" {
            found = self.pattern(exp, "0");
        } else if integer && digits == "1" {
            found = self.pattern(exp, "1");
        }
        if found.is_none() {
            let plural =
                super::plural_data::select(locale, false, digits, exponent).unwrap_or("other");
            found = self
                .pattern(exp, plural)
                .or_else(|| self.pattern(exp, "other"));
        }
        found.filter(|p| *p != "0")
    }
}

/// Round `(int, frac)` the way the instance's digit options say.
fn round(r: &NfResolved, int: &str, frac: &str) -> (String, String) {
    if r.notation == "compact" {
        compact_round(int, frac, r)
    } else if r.use_sig {
        round_to_significant(int, frac, r.min_sig, r.max_sig)
    } else {
        round_fraction_or_increment(int, frac, r)
    }
}

fn is_zero(int: &str, frac: &str) -> bool {
    int.bytes().chain(frac.bytes()).all(|b| b == b'0')
}

/// ICU RoundingImpl::chooseMultiplierAndApply + CompactHandler: the rounded
/// scaled digits, the compact pattern (if any) and the multiplier.
pub(crate) fn compact_digits(
    r: &NfResolved,
    compact: &Compact,
    int: &str,
    frac: &str,
) -> (String, String, Option<&'static str>, i32) {
    if is_zero(int, frac) {
        let (i, f) = round(r, int, frac);
        let pattern = compact.select(0, &r.locale, &decimal_string(&i, &f), 0);
        return (i, f, pattern, 0);
    }
    let magnitude = decimal_msd_exponent(int, frac);
    let mut multiplier = compact.multiplier(magnitude);
    let (si, sf) = shift(int, frac, multiplier);
    let (mut i, mut f) = round(r, &si, &sf);
    if !is_zero(&i, &f) && decimal_msd_exponent(&i, &f) != magnitude + multiplier {
        let next = compact.multiplier(magnitude + 1);
        if next != multiplier {
            let (si, sf) = shift(int, frac, next);
            let rounded = round(r, &si, &sf);
            i = rounded.0;
            f = rounded.1;
            multiplier = next;
        }
    }
    let mag = if is_zero(&i, &f) {
        0
    } else {
        decimal_msd_exponent(&i, &f) - multiplier
    };
    // ICU picks the compact form by the plural of the scaled number (`1 Million`).
    let pattern = compact.select(mag, &r.locale, &decimal_string(&i, &f), 0);
    (i, f, pattern, multiplier)
}

/// Scientific / engineering mantissa and exponent (the decimal pattern's
/// affixes go around it). Returns the parts and the mantissa digits.
fn scientific_body(
    r: &NfResolved,
    int_part: &str,
    frac_part: &str,
    data: &NumberData,
) -> (Vec<Part>, String) {
    use super::number_format::trim_fraction;
    let msd = decimal_msd_exponent(int_part, frac_part);
    let engineering = r.notation == "engineering";
    let band = |m: i32| {
        if engineering {
            (m as f64 / 3.0).floor() as i32 * 3
        } else {
            m
        }
    };
    let mut exp = band(msd);
    let combined = format!("{int_part}{frac_part}");
    let sig = combined.trim_start_matches('0');
    let sig = if sig.is_empty() { "0" } else { sig };
    let int_digits = (msd - exp + 1).max(1) as usize;
    let (m_int, m_frac) = if sig.len() >= int_digits {
        (&sig[..int_digits], &sig[int_digits..])
    } else {
        (sig, "")
    };
    let (mut i_out, mut f_out) = if r.use_sig {
        round_to_significant(m_int, m_frac, r.min_sig, r.max_sig)
    } else {
        round_fraction_or_increment(m_int, m_frac, r)
    };
    if i_out.len() > int_digits {
        let new_msd = msd + 1;
        exp = band(new_msd);
        let new_int_digits = (new_msd - exp + 1).max(1) as usize;
        let digits = format!("{i_out}{f_out}");
        let digits = format!("{:0<width$}", digits, width = new_int_digits);
        i_out = digits[..new_int_digits].to_string();
        f_out = digits[new_int_digits..].to_string();
        if !r.use_sig {
            f_out = trim_fraction(&f_out, r.min_frac as usize);
        }
    }
    while (i_out.len() as u32) < r.min_int {
        i_out.insert(0, '0');
    }
    let mut parts = vec![("integer", i_out.clone())];
    if !f_out.is_empty() {
        parts.push(("decimal", data.symbol("decimal").to_string()));
        parts.push(("fraction", f_out.clone()));
    }
    parts.push(("exponentSeparator", data.symbol("exponential").to_string()));
    if exp < 0 {
        push_symbol(&mut parts, "exponentMinusSign", data.symbol("minusSign"));
    }
    parts.push(("exponentInteger", exp.abs().to_string()));
    (parts, decimal_string(&i_out, &f_out))
}

// ------------------------------------------------------------------ long names

/// Plural patterns of one unit in one width (`one` → `{0} Kilobyte`).
fn unit_patterns(chain: &[String], width: &str, unit: &str) -> Option<&'static str> {
    UNITS.get(chain, &format!("{width}/{unit}"))
}

fn plural_pick(value: &'static str, plural: &str) -> Option<&'static str> {
    cldr::pair(value, plural).or_else(|| cldr::pair(value, "other"))
}

/// ICU LongNameHandler::forMeasureUnit: the unit pattern for `plural`, with
/// `x-per-y` composed from the denominator's perUnitPattern or the locale's
/// compound pattern. `None` for a unit without data (ICU then fails too).
pub(crate) fn unit_pattern(
    chain: &[String],
    width: &str,
    unit: &str,
    plural: &str,
) -> Option<String> {
    if let Some(patterns) = unit_patterns(chain, width, unit) {
        return plural_pick(patterns, plural).map(str::to_string);
    }
    let (num, den) = unit.split_once("-per-")?;
    let primary = plural_pick(unit_patterns(chain, width, num)?, plural)?;
    let den_patterns = unit_patterns(chain, width, den)?;
    let per = match cldr::pair(den_patterns, "per") {
        Some(per) => per.to_string(),
        None => {
            let singular = plural_pick(den_patterns, "one")?;
            let name = singular.replace("{0}", "");
            let name = name.trim();
            let compound = UNITS.get(chain, &format!("{width}/-per"))?;
            compound.replace("{1}", name)
        }
    };
    Some(per.replacen("{0}", primary, 1))
}

/// Split a `{0}` pattern into outer prefix / suffix parts (text tagged `field`).
pub(crate) fn wrap(pattern: &str, field: &'static str) -> (Vec<Part>, Vec<Part>) {
    let (before, after) = pattern.split_once("{0}").unwrap_or((pattern, ""));
    let mut prefix = Vec::new();
    let mut suffix = Vec::new();
    push_field_text(&mut prefix, field, before);
    push_field_text(&mut suffix, field, after);
    (prefix, suffix)
}

// ------------------------------------------------------------------ the pipeline

#[derive(Clone, Copy, PartialEq, Eq)]
enum Width {
    Short,
    Narrow,
    Long,
    Code,
}

/// Format `value` (already coerced) into ICU's three layers.
pub(crate) fn layers(r: &NfResolved, value: f64, approx: bool) -> Layers {
    layers_exact(r, value, None, approx)
}

/// [`layers`] with the magnitude given as exact integer digits (a BigInt);
/// `value` then only carries the sign (and zero-ness).
pub(crate) fn layers_exact(
    r: &NfResolved,
    value: f64,
    exact: Option<&str>,
    approx: bool,
) -> Layers {
    let data = NumberData::new(&r.locale, &r.numbering_system);
    let is_currency = r.style == "currency";
    let unit = if r.style == "unit" {
        r.unit.clone()
    } else if r.style == "percent" {
        Some("percent".to_string())
    } else {
        None
    };
    let is_percent = unit
        .as_deref()
        .is_some_and(|u| u == "percent" || u.starts_with("percent-per-"));
    let width = if is_currency {
        match r.currency_display.as_str() {
            "name" => Width::Long,
            "code" => Width::Code,
            "narrowSymbol" => Width::Narrow,
            _ => Width::Short,
        }
    } else {
        match r.unit_display.as_str() {
            "long" if r.style == "unit" => Width::Long,
            "narrow" if r.style == "unit" => Width::Narrow,
            _ => Width::Short,
        }
    };
    let compact = r.notation == "compact";
    let is_cldr_unit = unit.is_some() && (width == Width::Long || !is_percent || compact);
    let accounting = is_currency && r.currency_sign == "accounting";
    let main_key = if is_cldr_unit {
        "decimal"
    } else if is_percent {
        "percent"
    } else if !is_currency || width == Width::Long {
        "decimal"
    } else if accounting {
        "accounting"
    } else {
        "standard"
    };
    let main = parse_pattern(data.get(main_key).unwrap_or("#,##0.###"));
    let grouping = DecimalGrouping::new(main.grouping.0, main.grouping.1, data.min_grouping());

    let code = r.currency.clone().unwrap_or_default();
    let symbol = if is_currency {
        Some(match width {
            Width::Code | Width::Long => code.clone(),
            Width::Narrow => super::currency_data::symbol(&r.locale, &code, true),
            Width::Short => super::currency_data::symbol(&r.locale, &code, false),
        })
    } else {
        None
    };

    let negative = !value.is_nan() && (value < 0.0 || (value == 0.0 && value.is_sign_negative()));
    set_round_ctx(&r.rounding_mode, negative);
    let mut abs = value.abs();
    if r.style == "percent" {
        abs *= 100.0;
    }

    let mut inner: Vec<Part> = Vec::new();
    let digits: String;
    // Long names follow the plural of the displayed (scaled) number, without the compact exponent.
    let exponent = 0u8;
    let mut compact_pattern: Option<&'static str> = None;
    let mut rounded_zero = false;
    if value.is_nan() {
        inner.push(("nan", data.symbol("nan").to_string()));
        digits = "0".into();
    } else if abs.is_infinite() {
        inner.push(("infinity", data.symbol("infinity").to_string()));
        digits = "0".into();
    } else {
        let shortest = exact
            .map(str::to_string)
            .unwrap_or_else(|| format!("{abs}"));
        let (int_part, frac_part) = shortest.split_once('.').unwrap_or((&shortest, ""));
        match r.notation.as_str() {
            "scientific" | "engineering" => {
                let (mut body_parts, d) = scientific_body(r, int_part, frac_part, &data);
                rounded_zero = is_zero(&d, "");
                digits = d;
                inner.append(&mut body_parts);
            }
            "compact" => {
                let key = if is_currency && width != Width::Long {
                    "compact-currency"
                } else if r.compact_display == "long" {
                    "compact-long"
                } else {
                    "compact-short"
                };
                let (i, f, pattern, multiplier) = match Compact::load(&data, key) {
                    Some(c) => compact_digits(r, &c, int_part, frac_part),
                    None => {
                        let (i, f) = round(r, int_part, frac_part);
                        (i, f, None, 0)
                    }
                };
                compact_pattern = pattern;
                let _ = multiplier;
                rounded_zero = is_zero(&i, &f);
                digits = decimal_string(&i, &f);
                inner = body(r, &data, grouping, &i, &f);
            }
            _ => {
                let (i, f) = round(r, int_part, frac_part);
                rounded_zero = is_zero(&i, &f);
                digits = decimal_string(&i, &f);
                inner = body(r, &data, grouping, &i, &f);
            }
        }
    }
    if value.is_nan() {
        rounded_zero = true;
    }

    // ECMA-402 / ICU sign display, decided on the rounded value.
    let sign = match r.sign_display.as_str() {
        "never" => SignType::None,
        "always" if negative => SignType::Neg,
        "always" => SignType::Pos,
        "exceptZero" if rounded_zero || value.is_nan() => SignType::None,
        "exceptZero" if negative => SignType::Neg,
        "exceptZero" => SignType::Pos,
        "negative" if negative && !rounded_zero => SignType::Neg,
        "negative" => SignType::None,
        _ if negative => SignType::Neg,
        _ => SignType::None,
    };

    let (middle_pattern, literal_field) = match compact_pattern {
        Some(p) => (parse_pattern(p), "compact"),
        None => (main, "literal"),
    };
    let ctx = Ctx {
        data: &data,
        currency: symbol.as_deref(),
        literal_field,
    };
    let mut number_hidden = false;
    let (middle_prefix, middle_suffix) = middle(&middle_pattern, &ctx, sign, approx, &inner);
    if !middle_pattern.has_body {
        inner.clear();
    }
    let middle_key = format!(
        "{}|{:?}|{:?}|{approx}",
        compact_pattern.unwrap_or(main_key),
        sign,
        symbol
    );

    let plural = super::plural_data::select(&r.locale, false, &digits, exponent).unwrap_or("other");
    let mut outer_prefix = Vec::new();
    let mut outer_suffix = Vec::new();
    let mut outer_key = None;
    if is_cldr_unit {
        let unit = unit.as_deref().unwrap_or_default();
        let w = match width {
            Width::Long => "long",
            Width::Narrow => "narrow",
            _ => "short",
        };
        if let Some(p) = unit_pattern(&data.chain, w, unit, plural) {
            // A count-specific name without the number (ar `ساعة` for 1).
            number_hidden = !p.contains("{0}");
            let (a, b) = wrap(&p, "unit");
            outer_prefix = a;
            outer_suffix = b;
            outer_key = Some(format!("unit|{w}|{unit}"));
        }
    } else if is_currency && width == Width::Long {
        let pattern = data
            .get("currency-unit")
            .and_then(|v| plural_pick(v, plural))
            .unwrap_or("{0} {1}");
        let name = super::currency_data::plural_name(&r.locale, &code, &digits, exponent)
            .unwrap_or_else(|| code.clone());
        let (before, after) = pattern.split_once("{0}").unwrap_or((pattern, ""));
        for (text, out) in [(before, &mut outer_prefix), (after, &mut outer_suffix)] {
            let mut rest = text;
            while let Some(at) = rest.find("{1}") {
                out.push(("literal", rest[..at].to_string()));
                out.push(("currency", name.clone()));
                rest = &rest[at + 3..];
            }
            out.push(("literal", rest.to_string()));
        }
        outer_key = Some(format!("currency|{code}"));
    }

    let mut out = Layers {
        outer_prefix,
        middle_prefix,
        inner,
        middle_suffix,
        outer_suffix,
        middle_key,
        outer_key,
        digits,
        exponent,
        number_hidden,
    };
    super::number_format::transliterate_parts_digits(&mut out.inner, &r.numbering_system);
    out
}

/// `format` / `formatToParts` parts.
pub(crate) fn format_parts(r: &NfResolved, value: f64) -> Vec<Part> {
    layers(r, value, false).parts()
}

/// ICU NumberRangeFormatterImpl (collapse "auto", identity fallback "approximately").
pub(crate) fn range_parts(
    r: &NfResolved,
    x: f64,
    y: f64,
) -> Vec<(&'static str, String, &'static str)> {
    let a = layers(r, x, false);
    let b = layers(r, y, false);
    let text = |l: &Layers| -> String {
        l.outer_prefix
            .iter()
            .chain(&l.middle_prefix)
            .chain(&l.inner)
            .chain(&l.middle_suffix)
            .chain(&l.outer_suffix)
            .map(|(_, v)| v.as_str())
            .collect()
    };
    let visible = |l: &Layers| -> String {
        if l.number_hidden {
            l.outer_prefix
                .iter()
                .chain(&l.outer_suffix)
                .map(|(_, v)| v.as_str())
                .collect()
        } else {
            text(l)
        }
    };
    if visible(&a) == visible(&b) {
        let approx = layers(r, x, true);
        return approx
            .parts()
            .into_iter()
            .map(|(k, v)| (k, v, "shared"))
            .collect();
    }
    let data = NumberData::new(&r.locale, &r.numbering_system);
    let range = data.get("range").unwrap_or("{0}–{1}");
    let count = |p: &[Part]| p.iter().map(|(_, v)| v.chars().count()).sum::<usize>();
    // Two absent long-name handlers are the same (empty) modifier.
    let collapse_outer = a.outer_key == b.outer_key;
    let mut collapse_middle = collapse_outer
        && a.middle_key == b.middle_key
        && texts_equal(&a.middle_prefix, &b.middle_prefix)
        && texts_equal(&a.middle_suffix, &b.middle_suffix);
    if count(&a.middle_prefix) + count(&a.middle_suffix) <= 1 {
        collapse_middle = false;
    }
    let collapse_outer_ok = collapse_outer;
    let repeat_middle = !collapse_middle && count(&a.middle_prefix) + count(&a.middle_suffix) > 0;
    let repeat_outer = !collapse_outer_ok && count(&a.outer_prefix) + count(&a.outer_suffix) > 0;
    let (before, rest) = range.split_once("{0}").unwrap_or(("", range));
    let (infix, after) = rest.split_once("{1}").unwrap_or((rest, ""));
    let mut infix = infix.to_string();
    if repeat_middle || repeat_outer {
        if !infix.starts_with(char::is_whitespace) {
            infix.insert(0, ' ');
        }
        if !infix.ends_with(char::is_whitespace) {
            infix.push(' ');
        }
    }
    let mut out: Vec<(&'static str, String, &'static str)> = Vec::new();
    let push = |out: &mut Vec<(&'static str, String, &'static str)>,
                parts: Vec<Part>,
                src: &'static str| {
        for (k, v) in parts {
            out.push((k, v, src));
        }
    };
    let (outer_plural_prefix, outer_plural_suffix) = if collapse_outer_ok && a.outer_key.is_some() {
        // The collapsed long name takes the plural of the range (CLDR pluralRanges).
        let plural = super::plural_data::select_range(&r.locale, false, &a.digits, &b.digits)
            .unwrap_or("other");
        let key = a.outer_key.clone().unwrap_or_default();
        range_outer(r, &data, &key, plural, &b)
    } else {
        (Vec::new(), Vec::new())
    };
    push(&mut out, vec![("literal", before.to_string())], "shared");
    if collapse_outer_ok {
        push(&mut out, outer_plural_prefix, "shared");
    }
    if collapse_middle {
        push(&mut out, a.middle_prefix.clone(), "shared");
    }
    let (a_outer_prefix, a_outer_suffix, a_mp, a_ms) = (
        a.outer_prefix,
        a.outer_suffix,
        a.middle_prefix,
        a.middle_suffix,
    );
    if !collapse_outer_ok {
        push(&mut out, a_outer_prefix, "startRange");
    }
    if !collapse_middle {
        push(&mut out, a_mp, "startRange");
    }
    push(&mut out, a.inner, "startRange");
    if !collapse_middle {
        push(&mut out, a_ms.clone(), "startRange");
    }
    if !collapse_outer_ok {
        push(&mut out, a_outer_suffix, "startRange");
    }
    push(&mut out, vec![("literal", infix)], "shared");
    if !collapse_outer_ok {
        push(&mut out, b.outer_prefix, "endRange");
    }
    if !collapse_middle {
        push(&mut out, b.middle_prefix, "endRange");
    }
    push(&mut out, b.inner, "endRange");
    if !collapse_middle {
        push(&mut out, b.middle_suffix, "endRange");
    }
    if !collapse_outer_ok {
        push(&mut out, b.outer_suffix, "endRange");
    }
    if collapse_middle {
        push(&mut out, a_ms, "shared");
    }
    if collapse_outer_ok {
        push(&mut out, outer_plural_suffix, "shared");
    }
    push(&mut out, vec![("literal", after.to_string())], "shared");
    // Merge adjacent literal runs of the same source, drop empties.
    let mut merged: Vec<(&'static str, String, &'static str)> = Vec::new();
    for (k, v, s) in out {
        if v.is_empty() {
            continue;
        }
        if let Some(last) = merged.last_mut() {
            if last.0 == k
                && last.2 == s
                && matches!(k, "literal" | "unit" | "currency" | "compact")
            {
                last.1.push_str(&v);
                continue;
            }
        }
        merged.push((k, v, s));
    }
    merged
}

fn texts_equal(a: &[Part], b: &[Part]) -> bool {
    a.iter().map(|(_, v)| v.as_str()).collect::<String>()
        == b.iter().map(|(_, v)| v.as_str()).collect::<String>()
}

/// The collapsed outer modifier of a range in the range's plural form.
fn range_outer(
    r: &NfResolved,
    data: &NumberData,
    key: &str,
    plural: &str,
    end: &Layers,
) -> (Vec<Part>, Vec<Part>) {
    let mut it = key.split('|');
    match (it.next(), it.next(), it.next()) {
        (Some("unit"), Some(width), Some(unit)) => {
            match unit_pattern(&data.chain, width, unit, plural) {
                Some(p) => wrap(&p, "unit"),
                None => (end.outer_prefix.clone(), end.outer_suffix.clone()),
            }
        }
        (Some("currency"), Some(code), _) => {
            let _ = (r, code);
            (end.outer_prefix.clone(), end.outer_suffix.clone())
        }
        _ => (end.outer_prefix.clone(), end.outer_suffix.clone()),
    }
}
