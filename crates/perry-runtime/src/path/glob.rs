//! `path.matchesGlob`: minimatch 10.2.6 (bundled with Node 26) as Node's
//! `lib/internal/fs/glob.js` configures it (nonegate, nocomment, windowsPathsNoEscape,
//! optimizationLevel 2), matching case-sensitively. Node also sets `nocase` on macOS and
//! Windows hosts; Perry does not, so a wildcard segment matches as Node on Linux does
//! (`*.ts` does not match `README.TS`). Brace expansion follows the bundled
//! brace-expansion, limits included; a segment compiles to a regular expression the way
//! minimatch's AST does; the globstar walk is minimatch's.
//!
//! Segment patterns are compiled by the caller (`compile`), so this module holds no
//! regular-expression engine and no heap value.

use std::collections::HashSet;

/// One pattern segment.
enum Part<P> {
    Literal(String),
    Pattern(P),
    Globstar,
}

/// Why `matches` stopped without an answer.
pub(crate) enum GlobError<E> {
    /// The caller's `compile` or `test` failed.
    Engine(E),
    /// minimatch's `assertValidPattern`: a pattern longer than 65536 UTF-16 units.
    PatternTooLong,
    /// A segment's regular expression grew past `MAX_SOURCE` (each negative extglob
    /// repeats its continuation; Node fails such patterns with a SyntaxError from V8), or
    /// brace or extglob groups nest past `MAX_NESTING` (Node overflows its stack on them).
    TooLarge,
}

const MAX_PATTERN_LENGTH: usize = 65536;
const MAX_SOURCE: usize = 1 << 20;
// Brace expansion and extglob parsing recurse once per nesting level, so the depth
// bounds their stack.
const MAX_NESTING: usize = 1000;
// brace-expansion's limits: at most 100000 expansions, 4000000 UTF-16 units in all.
const EXPANSION_MAX: usize = 100_000;
const EXPANSION_MAX_LENGTH: usize = 4_000_000;
// Literal `{` / `}` and NUL around brace expansion: NUL is escaped first, so a marker
// can never be confused with the pattern's own text.
const ESC_OPEN: &str = "\0o";
const ESC_CLOSE: &str = "\0c";
const ESC_NUL: &str = "\0z";

fn unescape_braces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\0' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('o') => out.push('{'),
            Some('c') => out.push('}'),
            Some('z') => out.push('\0'),
            other => {
                out.push('\0');
                out.extend(other);
            }
        }
    }
    out
}

/// Whether `path` matches `pattern`. `compile` turns a segment's regular-expression
/// source (anchored; Unicode mode when its flag is set, UTF-16 code units otherwise, as
/// minimatch builds it) into a program and `test` runs it on a segment.
pub(crate) fn matches<P, E>(
    path: &str,
    pattern: &str,
    win32: bool,
    compile: &mut dyn FnMut(&str, bool) -> Result<P, E>,
    test: &mut dyn FnMut(&P, &str) -> Result<bool, E>,
) -> Result<bool, GlobError<E>> {
    if pattern.encode_utf16().count() > MAX_PATTERN_LENGTH {
        return Err(GlobError::PatternTooLong);
    }
    if pattern.is_empty() {
        return Ok(path.is_empty());
    }
    // minimatch folds the split path in place while matching the first pattern, so a
    // later pattern sees (and aligns its drive root against) the folded path.
    let mut file = split(
        &if win32 {
            path.replace('\\', "/")
        } else {
            path.to_string()
        },
        win32,
    );
    let slashed = pattern.replace('\\', "/");
    if nesting(&slashed, b'{', b'}') > MAX_NESTING || nesting(&slashed, b'(', b')') > MAX_NESTING {
        return Err(GlobError::TooLarge);
    }
    let expanded: Vec<String> = if has_brace_group(&slashed) {
        let escaped = slashed.replace('\0', ESC_NUL);
        let source = match escaped.strip_prefix("{}") {
            Some(rest) => format!("{ESC_OPEN}{ESC_CLOSE}{rest}"),
            None => escaped,
        };
        expand_braces(&source, true)
            .iter()
            .map(|s| unescape_braces(s))
            .collect()
    } else {
        vec![slashed]
    };
    let mut seen = HashSet::new();
    let unique: Vec<String> = expanded
        .into_iter()
        .filter(|e| seen.insert(e.clone()))
        .collect();
    let patterns = preprocess(unique.iter().map(|p| split(p, win32)).collect(), win32);
    for parts in patterns {
        let mut compiled = Vec::with_capacity(parts.len());
        for s in &parts {
            compiled.push(if s == "**" {
                Part::Globstar
            } else {
                let segment: Vec<char> = s.chars().collect();
                let source = glob_source(&segment, Place::SEGMENT, Tail::END, 0, None)
                    .ok_or(GlobError::TooLarge)?;
                match source.literal {
                    Some(literal) => Part::Literal(literal),
                    None => Part::Pattern(
                        compile(&format!("^{}$", source.src), source.unicode)
                            .map_err(GlobError::Engine)?,
                    ),
                }
            });
        }
        let (file_start, pattern_start) = if win32 {
            align_win32_roots(&file, &parts, &mut compiled)
        } else {
            (0, 0)
        };
        fold_segments(&mut file, win32, false);
        let rest = &file[file_start.min(file.len())..];
        if match_parts(rest, &compiled[pattern_start..], test).map_err(GlobError::Engine)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// minimatch's win32 roots: `//?/C:` is the drive `C:`, and a drive matches its other
/// spelling without case. Answers where matching starts in the file and the pattern.
fn align_win32_roots<P>(
    raw: &[String],
    parts: &[String],
    compiled: &mut [Part<P>],
) -> (usize, usize) {
    fn literal<P>(p: &[Part<P>], i: usize) -> Option<&str> {
        match p.get(i) {
            Some(Part::Literal(l)) => Some(l),
            _ => None,
        }
    }
    if parts.len() > 3
        && parts[0].is_empty()
        && parts[1].is_empty()
        && parts[2] == "?"
        && literal(compiled, 3).is_some_and(is_drive)
    {
        compiled[2] = Part::Literal("?".into());
    }
    let file_unc = raw.len() > 3
        && raw[0].is_empty()
        && raw[1].is_empty()
        && raw[2] == "?"
        && is_drive(&raw[3]);
    let fdi = if is_drive(&raw[0]) {
        Some(0)
    } else if file_unc {
        Some(3)
    } else {
        None
    };
    let pattern_unc = literal(compiled, 0) == Some("")
        && literal(compiled, 1) == Some("")
        && literal(compiled, 2) == Some("?")
        && literal(compiled, 3).is_some_and(is_drive);
    let pdi = if literal(compiled, 0).is_some_and(is_drive) {
        Some(0)
    } else if pattern_unc {
        Some(3)
    } else {
        None
    };
    if let (Some(fdi), Some(pdi)) = (fdi, pdi)
        && literal(compiled, pdi).is_some_and(|l| l.eq_ignore_ascii_case(&raw[fdi]))
    {
        compiled[pdi] = Part::Literal(raw[fdi].clone());
        return (fdi, pdi);
    }
    (0, 0)
}

fn is_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

fn split(p: &str, win32: bool) -> Vec<String> {
    // `split(/\/+/)`: a run of slashes is one separator.
    let mut out = vec![String::new()];
    let mut prev_slash = false;
    for c in p.chars() {
        if c == '/' {
            if !prev_slash {
                out.push(String::new());
            }
            prev_slash = true;
        } else {
            out.last_mut().unwrap().push(c);
            prev_slash = false;
        }
    }
    if win32 && p.starts_with("//") && p[2..].chars().next().is_some_and(|c| c != '/') {
        out.insert(0, String::new());
    }
    out
}

/// `/\{(?:(?!\{).)*\}/`: a `{` followed, before any other `{` or newline, by `}`.
fn has_brace_group(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    (0..chars.len()).any(|i| {
        chars[i] == '{'
            && chars[i + 1..]
                .iter()
                .take_while(|&&c| c != '{' && !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
                .any(|&c| c == '}')
    })
}

struct Balanced<'a> {
    pre: &'a str,
    body: &'a str,
    post: &'a str,
}

/// balanced-match's `range('{', '}', str)`.
fn balanced_braces(s: &str) -> Option<Balanced<'_>> {
    let find = |c: char, from: usize| s.get(from..).and_then(|t| t.find(c)).map(|i| i + from);
    let mut ai = Some(s.find('{')?);
    let mut bi = Some(find('}', ai? + 1)?);
    let mut begs: Vec<usize> = Vec::new();
    let (mut left, mut right) = (s.len(), None);
    let mut result = None;
    let mut i = ai;
    while let (Some(at), None) = (i, result) {
        if Some(at) == ai {
            begs.push(at);
            ai = find('{', at + 1);
        } else if begs.len() == 1 {
            result = begs.pop().zip(bi);
        } else {
            if let Some(beg) = begs.pop()
                && beg < left
            {
                left = beg;
                right = bi;
            }
            bi = find('}', at + 1);
        }
        i = match (ai, bi) {
            (Some(a), Some(b)) if a < b => Some(a),
            (_, b) => b,
        };
    }
    if !begs.is_empty()
        && let Some(r) = right
    {
        result = Some((left, r));
    }
    result.map(|(a, b)| Balanced {
        pre: &s[..a],
        body: &s[a + 1..b],
        post: &s[b + 1..],
    })
}

fn comma_parts(s: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let push_split = |parts: &mut Vec<String>, text: &str| {
        let mut pieces = text.split(',');
        parts
            .last_mut()
            .unwrap()
            .push_str(pieces.next().unwrap_or(""));
        parts.extend(pieces.map(str::to_string));
    };
    let mut rest = s;
    while let Some(m) = balanced_braces(rest) {
        push_split(&mut parts, m.pre);
        parts
            .last_mut()
            .unwrap()
            .push_str(&format!("{{{}}}", m.body));
        rest = m.post;
    }
    push_split(&mut parts, rest);
    parts
}

/// brace-expansion's sequence `x..y[..step]`, computed in JavaScript numbers as it is.
fn brace_sequence(body: &str, alpha: bool) -> Vec<String> {
    let n: Vec<&str> = body.split("..").collect();
    let num = |s: &str| -> f64 {
        if alpha && !s.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
            f64::from(s.encode_utf16().next().unwrap_or(0))
        } else {
            s.parse::<f64>().unwrap_or(0.0)
        }
    };
    let (x, y) = (num(n[0]), num(n[1]));
    let width = n[0].len().max(n[1].len());
    let mut step = if n.len() == 3 {
        num(n[2]).abs().max(1.0)
    } else {
        1.0
    };
    if y < x {
        step = -step;
    }
    let padded = |s: &str| {
        let t = s.strip_prefix('-').unwrap_or(s);
        t.len() >= 2 && t.starts_with('0') && t.as_bytes()[1].is_ascii_digit()
    };
    let pad = n.iter().any(|s| padded(s));
    let mut out = Vec::new();
    let mut length = 0;
    let mut i = x;
    // A step too small to change `i` repeats it until the count limit, as in Node.
    while (if step > 0.0 { i <= y } else { i >= y }) && out.len() < EXPANSION_MAX {
        let c = if alpha {
            match char::from_u32(u32::from(i as u16)) {
                Some('\\') | None => String::new(),
                Some(c) => c.to_string(),
            }
        } else {
            let mut c = js_integer_string(i);
            if pad && width > c.len() {
                let z = "0".repeat(width - c.len());
                c = if i < 0.0 {
                    format!("-{z}{}", &c[1..])
                } else {
                    format!("{z}{c}")
                };
            }
            c
        };
        let units = expansion_units(&c);
        if length + units > EXPANSION_MAX_LENGTH {
            break;
        }
        length += units;
        out.push(c);
        i += step;
    }
    out
}

/// `String(v)` for an integral JavaScript number.
fn js_integer_string(v: f64) -> String {
    if v == 0.0 {
        "0".into()
    } else if v.is_infinite() {
        if v > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if v.abs() < 1e21 {
        // Display prints the shortest round-trip digits, as JavaScript does.
        format!("{v}")
    } else {
        let e = format!("{v:e}");
        match e.split_once('e') {
            Some((mantissa, exp)) if !exp.starts_with('-') => format!("{mantissa}e+{exp}"),
            _ => e,
        }
    }
}

/// A brace expansion's length as brace-expansion measures it: UTF-16 units, an escaped
/// NUL counting as the one unit it stands for.
fn expansion_units(s: &str) -> usize {
    s.encode_utf16().count() - s.matches(ESC_NUL).count()
}

fn combine(acc: &[String], pre: &str, values: &[String], drop_empties: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut length = 0;
    for a in acc {
        for v in values {
            if out.len() >= EXPANSION_MAX {
                return out;
            }
            let expansion = format!("{a}{pre}{v}");
            if drop_empties && expansion.is_empty() {
                continue;
            }
            let units = expansion_units(&expansion);
            if length + units > EXPANSION_MAX_LENGTH {
                return out;
            }
            length += units;
            out.push(expansion);
        }
    }
    out
}

fn is_numeric_sequence(body: &str) -> bool {
    let int = |s: &str| {
        let t = s.strip_prefix('-').unwrap_or(s);
        !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
    };
    let n: Vec<&str> = body.split("..").collect();
    (n.len() == 2 || n.len() == 3) && n.iter().all(|s| int(s))
}

fn is_alpha_sequence(body: &str) -> bool {
    let n: Vec<&str> = body.split("..").collect();
    let letter = |s: &str| s.len() == 1 && s.as_bytes()[0].is_ascii_alphabetic();
    let int = |s: &str| {
        let t = s.strip_prefix('-').unwrap_or(s);
        !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
    };
    (n.len() == 2 || n.len() == 3) && letter(n[0]) && letter(n[1]) && (n.len() == 2 || int(n[2]))
}

/// brace-expansion's `expand_`.
/// How deeply the balanced `open`/`close` pairs of `s` nest; an unmatched one adds
/// nothing.
fn nesting(s: &str, open_byte: u8, close_byte: u8) -> usize {
    let b = s.as_bytes();
    let (mut matched, mut open) = (vec![false; b.len()], Vec::new());
    for (i, &c) in b.iter().enumerate() {
        if c == open_byte {
            open.push(i);
        } else if c == close_byte {
            if let Some(j) = open.pop() {
                matched[i] = true;
                matched[j] = true;
            }
        }
    }
    let (mut depth, mut max) = (0usize, 0);
    for (i, &c) in b.iter().enumerate() {
        if matched[i] {
            if c == open_byte {
                depth += 1;
                max = max.max(depth);
            } else {
                depth -= 1;
            }
        }
    }
    max
}

fn expand_braces(input: &str, mut is_top: bool) -> Vec<String> {
    let mut s = input.to_string();
    let mut acc = vec![String::new()];
    let (mut drop_empties, mut first_group) = (false, true);
    loop {
        let Some(m) = balanced_braces(&s) else {
            return combine(&acc, &s, &[String::new()], drop_empties);
        };
        let (pre, body, post) = (m.pre.to_string(), m.body.to_string(), m.post.to_string());
        if pre.ends_with('$') {
            acc = combine(
                &acc,
                &format!("{pre}{{{body}}}"),
                &[String::new()],
                drop_empties && post.is_empty(),
            );
            first_group = false;
            if post.is_empty() {
                break;
            }
            s = post;
            continue;
        }
        let (numeric, alpha) = (is_numeric_sequence(&body), is_alpha_sequence(&body));
        if !numeric && !alpha && !body.contains(',') {
            if post_has_later_comma_group(&post) {
                s = format!("{pre}{{{body}{ESC_CLOSE}{post}");
                is_top = true;
                continue;
            }
            return combine(
                &acc,
                &format!("{pre}{{{body}}}{post}"),
                &[String::new()],
                drop_empties,
            );
        }
        if first_group {
            drop_empties = is_top && !numeric && !alpha;
            first_group = false;
        }
        let values: Vec<String> = if numeric || alpha {
            brace_sequence(&body, alpha)
        } else {
            let mut n = comma_parts(&body);
            if n.len() == 1 {
                n = expand_braces(&n[0], false)
                    .into_iter()
                    .map(|s| format!("{{{s}}}"))
                    .collect();
                if n.len() == 1 {
                    acc = combine(
                        &acc,
                        &format!("{pre}{}", n[0]),
                        &[String::new()],
                        drop_empties && post.is_empty(),
                    );
                    if post.is_empty() {
                        break;
                    }
                    s = post;
                    continue;
                }
            }
            let drops = drop_empties
                && post.is_empty()
                && pre.is_empty()
                && !acc.iter().any(|a| !a.is_empty());
            let mut values = Vec::new();
            let mut length = 0;
            'outer: for part in &n {
                for v in expand_braces(part, false) {
                    if drops && v.is_empty() {
                        continue;
                    }
                    let units = expansion_units(&v);
                    if values.len() >= EXPANSION_MAX || length + units > EXPANSION_MAX_LENGTH {
                        break 'outer;
                    }
                    length += units;
                    values.push(v);
                }
            }
            values
        };
        acc = combine(&acc, &pre, &values, drop_empties && post.is_empty());
        if post.is_empty() {
            break;
        }
        s = post;
    }
    acc
}

/// `/,(?!,).*\}/`: a comma not followed by a comma, and a `}` later on the line.
fn post_has_later_comma_group(post: &str) -> bool {
    let chars: Vec<char> = post.chars().collect();
    (0..chars.len()).any(|i| {
        chars[i] == ','
            && chars.get(i + 1) != Some(&',')
            && chars[i + 1..]
                .iter()
                .take_while(|&&c| !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
                .any(|&c| c == '}')
    })
}

/// A regular-expression literal for `c`, valid with or without Unicode mode.
fn push_escaped(out: &mut String, c: char) {
    if "^$\\.*+?()[]{}|/".contains(c) {
        out.push('\\');
    }
    out.push(c);
}

fn is_extglob(segment: &[char], i: usize) -> bool {
    segment.get(i).is_some_and(|c| "@+*?!".contains(*c)) && segment.get(i + 1) == Some(&'(')
}

/// The depth at which minimatch parses an extglob of type `c` met at `depth` inside one
/// of type `outer` (`None` at the segment level), or `None` when it is left literal:
/// three levels deep, and deeper only where the outer type adopts the inner one (its
/// adoptionAnyMap), which costs no level.
fn extglob_depth(outer: Option<char>, depth: usize, c: char) -> Option<usize> {
    if adopts(outer, c) {
        Some(depth)
    } else if depth <= 2 {
        Some(depth + 1)
    } else {
        None
    }
}

/// minimatch's adoptionAnyMap: whether flatten merges an extglob of type `c` that is the
/// whole arm of one of type `outer` into that outer group.
fn adopts(outer: Option<char>, c: char) -> bool {
    match outer {
        Some('!' | '?' | '@') => "?@".contains(c),
        Some('*') => "*+?@".contains(c),
        Some('+') => "+@?*".contains(c),
        _ => false,
    }
}

struct Group<'a> {
    arms: Vec<&'a [char]>,
    close: usize,
}

/// The arms of the extglob of type `kind` whose `(` is at `open`, as minimatch's parser
/// finds them: a `|` or `)` inside a `[...]` class or a nested extglob does not end an
/// arm, and a bare `(` is a literal. `None` when the group is not closed.
fn extglob_arms(segment: &[char], open: usize, depth: usize, kind: char) -> Option<Group<'_>> {
    let mut arms = Vec::new();
    let (mut start, mut in_class, mut class_start, mut class_neg) = (open + 1, false, 0, false);
    let mut i = open + 1;
    while i < segment.len() {
        let c = segment[i];
        i += 1;
        if in_class {
            if i == class_start + 1 {
                if c == '^' || c == '!' {
                    class_neg = true;
                }
            } else if c == ']' && !(i == class_start + 2 && class_neg) {
                in_class = false;
            }
            continue;
        }
        if c == '[' {
            in_class = true;
            class_start = i;
            class_neg = false;
        } else if is_extglob(segment, i - 1) && extglob_depth(Some(kind), depth, c).is_some() {
            let inner = extglob_depth(Some(kind), depth, c).unwrap();
            i = extglob_arms(segment, i, inner, c)?.close + 1;
        } else if c == '|' || c == ')' {
            arms.push(&segment[start..i - 1]);
            start = i;
            if c == ')' {
                return Some(Group { arms, close: i - 1 });
            }
        }
    }
    None
}

/// minimatch's emptyExt: a negative extglob whose last arm ends empty or with a nested
/// extglob matches any non-empty text, whatever its arms say. A lone arm that flattens to
/// a negative extglob is usurped instead, and the group reads as `@`.
fn empty_ext(arms: &[&[char]], depth: usize) -> bool {
    let last = arms.last().map_or(&[][..], |a| *a);
    (last.is_empty() || last.last() == Some(&')'))
        && !(arms.len() == 1 && flattens_to_negative(last, depth))
}

/// Whether `arm` is one extglob that minimatch's flatten turns into a negative one: a
/// `!(...)`, or an `@(...)` with one arm that does.
fn flattens_to_negative(arm: &[char], depth: usize) -> bool {
    let Some(&kind @ ('!' | '@')) = arm.first() else {
        return false;
    };
    let Some(g) = is_extglob(arm, 0)
        .then(|| extglob_arms(arm, 1, depth, kind))
        .flatten()
        .filter(|g| g.close == arm.len() - 1)
    else {
        return false;
    };
    kind == '!' || (g.arms.len() == 1 && flattens_to_negative(g.arms[0], depth))
}

struct Source {
    src: String,
    literal: Option<String>,
    unicode: bool,
}

/// What follows a pattern up to the end of the segment, which a negative extglob inside it
/// must also exclude (minimatch's fillNegs). `plain` is the same source with each
/// all-`*` run made non-empty, present only when the continuation holds no extglob.
#[derive(Clone, Copy)]
struct Tail<'a> {
    src: &'a str,
    plain: Option<&'a str>,
}

impl Tail<'_> {
    const END: Tail<'static> = Tail {
        src: "",
        plain: Some(""),
    };
}

/// Whether minimatch parses an extglob somewhere in `segment`, finished or not.
fn has_extglob(segment: &[char], depth: usize, outer: Option<char>) -> bool {
    let mut i = 0;
    while i < segment.len() {
        if segment[i] == '[' {
            match glob_class(segment, i) {
                Some((.., consumed, _)) => i += consumed,
                None => return false,
            }
            continue;
        }
        if is_extglob(segment, i) && extglob_depth(outer, depth, segment[i]).is_some() {
            return true;
        }
        i += 1;
    }
    false
}

/// minimatch's starNoEmpty: an all-`*` string part of a negative extglob that starts the
/// segment and holds no extglob must match at least one character.
fn non_empty(segment: &[char], src: String) -> String {
    if !segment.is_empty() && segment.iter().all(|&c| c == '*') {
        "[^/]+?".to_string()
    } else {
        src
    }
}

/// Where a pattern sits in its segment, as minimatch's AST sees it. `start` is isStart:
/// nothing but negative extglobs precedes it. `end` is isEnd: nothing follows it.
/// `nodot` is the absence of allowDot: a negative extglob at the start guards a leading
/// `.`, which a repeated extglob's later iterations do not. `lone` is the only arm of a
/// `!` or `@` group, whose flatten usurps a negative extglob spanning the arm. `copy` is
/// fillNegs's clone of a continuation. Neither keeps a negative extglob's emptyExt.
#[derive(Clone, Copy)]
struct Place {
    start: bool,
    end: bool,
    nodot: bool,
    lone: bool,
    copy: bool,
}

impl Place {
    const SEGMENT: Place = Place {
        start: true,
        end: true,
        nodot: true,
        lone: false,
        copy: false,
    };
}

/// A segment pattern. `None` when the source would exceed `MAX_SOURCE`.
fn glob_source(
    segment: &[char],
    place: Place,
    tail: Tail,
    depth: usize,
    outer: Option<char>,
) -> Option<Source> {
    let (mut src, mut literal) = (String::new(), String::new());
    let (mut magic, mut unicode, mut in_open_class) = (false, false, false);
    // A negative extglob's arms are guarded by the group itself (`neg_guard`, `non_empty`).
    let own_start = place.start && outer != Some('!');
    let no_empty =
        own_start && place.end && !segment.is_empty() && segment.iter().all(|&c| c == '*');
    let mut lead = place.start;
    // A `[` with no `]` after it is a literal, found without scanning the rest.
    let last_close = segment.iter().rposition(|&c| c == ']');
    let mut i = 0;
    while i < segment.len() {
        if src.len() > MAX_SOURCE {
            return None;
        }
        let c = segment[i];
        let inner = if !in_open_class && is_extglob(segment, i) {
            extglob_depth(outer, depth, c)
        } else {
            None
        };
        let group = inner.and_then(|d| extglob_arms(segment, i + 1, d, c));
        // A whole-segment extglob with an empty body is the literal text (`@()`).
        let empty_whole = group.as_ref().is_some_and(|g| {
            outer.is_none()
                && i == 0
                && g.close == segment.len() - 1
                && c != '!'
                && g.arms.iter().all(|a| a.is_empty())
        });
        if let (Some(g), false) = (&group, empty_whole) {
            let rest = &segment[g.close + 1..];
            // Only a negative extglob reads the continuation.
            let needs_tail =
                c == '!' || g.arms.iter().any(|a| a.windows(2).any(|w| w == ['!', '(']));
            let (rest_tail, rest_plain) = if needs_tail {
                let rest_place = Place {
                    start: false,
                    lone: false,
                    copy: true,
                    ..place
                };
                let r = glob_source(rest, rest_place, tail, depth, outer)?.src;
                let plain = tail
                    .plain
                    .filter(|_| !has_extglob(rest, depth, outer))
                    .map(|t| format!("{}{t}", non_empty(rest, r.clone())));
                (format!("{r}{}", tail.src), plain)
            } else {
                (String::new(), None)
            };
            let arm_tail = if c == '!' && !rest_tail.is_empty() {
                Tail {
                    src: "",
                    plain: None,
                }
            } else {
                Tail {
                    src: &rest_tail,
                    plain: rest_plain.as_deref(),
                }
            };
            let neg_plain = rest_plain.as_deref().filter(|_| c == '!' && lead);
            let whole = lead && place.end && g.close == segment.len() - 1;
            let arm_place = Place {
                start: lead,
                end: c == '!' || whole,
                nodot: place.nodot,
                lone: (c == '!' || c == '@') && g.arms.len() == 1,
                copy: place.copy,
            };
            // A repeated extglob at the start matches its later iterations with allowDot.
            let dot_iterations = (c == '+' || c == '*') && lead && place.nodot;
            let mut parts = Vec::with_capacity(g.arms.len());
            let mut open_parts = Vec::new();
            let mut negs = Vec::with_capacity(g.arms.len());
            for arm in &g.arms {
                let part = glob_source(arm, arm_place, arm_tail, inner?, Some(c))?;
                unicode |= part.unicode;
                // A whole-segment extglob drops its empty arms.
                if whole && c != '!' && part.src.is_empty() {
                    continue;
                }
                if dot_iterations {
                    let dot_place = Place {
                        nodot: false,
                        ..arm_place
                    };
                    open_parts.push(glob_source(arm, dot_place, arm_tail, inner?, Some(c))?.src);
                }
                negs.push(match neg_plain {
                    Some(t) if !has_extglob(arm, inner?, Some(c)) => {
                        format!("{}{t}", non_empty(arm, part.src.clone()))
                    }
                    _ => format!("{}{rest_tail}", part.src),
                });
                parts.push(part.src);
            }
            // An outer group that adopts this whole arm takes its arms, so with every arm
            // dropped the arm is empty and the outer group drops it in turn.
            if whole && c != '!' && i == 0 && parts.is_empty() && adopts(outer, c) {
                magic = true;
                i = g.close + 1;
                continue;
            }
            let neg_guard = c == '!' && lead && place.nodot;
            lead &= c == '!';
            if !dot_iterations {
                open_parts = parts.clone();
            }
            let open = open_parts.join("|");
            let first = parts.join("|");
            // adoptionWithSpace: the outer group takes these arms and an empty one, which it
            // drops as a whole-segment group.
            let adopted_with_space =
                whole && i == 0 && matches!((outer, c), (Some('@'), '?') | (Some('+'), '?' | '*'));
            if c == '!' {
                let guard = if neg_guard { "(?!\\.)" } else { "" };
                let usurped = place.lone && i == 0 && g.close == segment.len() - 1;
                if !place.copy && !usurped && empty_ext(&g.arms, inner?) {
                    src.push_str(&format!("{guard}[^/]+?"));
                } else {
                    let negs = negs.join("|");
                    src.push_str(&format!("(?:(?!(?:{negs})$){guard}[^/]*?)"));
                }
            } else if adopted_with_space {
                src.push_str(&format!("(?:{first})"));
            } else if (c == '+' || c == '*') && first != open {
                let opt = if c == '*' { "?" } else { "" };
                src.push_str(&format!("(?:(?:{first})(?:{open})*?){opt}"));
            } else {
                let q = if c == '@' {
                    String::new()
                } else {
                    c.to_string()
                };
                src.push_str(&format!("(?:{first}){q}"));
            }
            magic = true;
            i = g.close + 1;
            continue;
        }
        lead = false;
        let starts_group = move |j: usize| {
            !in_open_class
                && is_extglob(segment, j)
                && extglob_depth(outer, depth, segment[j])
                    .and_then(|d| extglob_arms(segment, j + 1, d, segment[j]))
                    .is_some()
        };
        match c {
            '*' => {
                while segment.get(i + 1) == Some(&'*') && !starts_group(i + 1) {
                    i += 1;
                }
                src.push_str(if no_empty { "[^/]+?" } else { "[^/]*?" });
                magic = true;
            }
            '?' => {
                src.push_str("[^/]");
                magic = true;
            }
            '[' => match last_close
                .filter(|&close| close > i)
                .and_then(|_| glob_class(segment, i))
            {
                Some((class_src, class_literal, consumed, needs_unicode)) => {
                    src.push_str(&class_src);
                    match class_literal {
                        Some(l) => literal.push(l),
                        None => magic = true,
                    }
                    unicode |= needs_unicode;
                    i += consumed;
                    continue;
                }
                None => {
                    // An unclosed class: a literal `[`, and no extglob after it here.
                    push_escaped(&mut src, c);
                    literal.push(c);
                    in_open_class = true;
                }
            },
            _ => {
                push_escaped(&mut src, c);
                literal.push(c);
            }
        }
        i += 1;
    }
    let dots = segment == ['.'] || segment == ['.', '.'];
    if own_start && !dots {
        src = format!("{}{src}", start_guard(&src, place.nodot));
    }
    if src.len() > MAX_SOURCE {
        return None;
    }
    Some(Source {
        src,
        literal: (!magic).then_some(literal),
        unicode,
    })
}

/// minimatch's POSIX classes: (name, class body, negated, needs Unicode mode).
const POSIX_CLASSES: &[(&str, &str, bool, bool)] = &[
    ("[:alnum:]", "\\p{L}\\p{Nl}\\p{Nd}", false, true),
    ("[:alpha:]", "\\p{L}\\p{Nl}", false, true),
    ("[:ascii:]", "\\x00-\\x7f", false, false),
    ("[:blank:]", "\\p{Zs}\\t", false, true),
    ("[:cntrl:]", "\\p{Cc}", false, true),
    ("[:digit:]", "\\p{Nd}", false, true),
    ("[:graph:]", "\\p{Z}\\p{C}", true, true),
    ("[:lower:]", "\\p{Ll}", false, true),
    ("[:print:]", "\\p{C}", false, true),
    ("[:punct:]", "\\p{P}", false, true),
    ("[:space:]", "\\p{Z}\\t\\r\\n\\v\\f", false, true),
    ("[:upper:]", "\\p{Lu}", false, true),
    ("[:word:]", "\\p{L}\\p{Nl}\\p{Nd}\\p{Pc}", false, true),
    ("[:xdigit:]", "A-Fa-f0-9", false, false),
];

/// A `[...]` class at `pos`, read by UTF-16 unit as minimatch reads it: (source, literal
/// when it is one plain character, chars consumed, needs Unicode mode). `None` when the
/// class is not closed.
fn glob_class(glob: &[char], pos: usize) -> Option<(String, Option<char>, usize, bool)> {
    // Units are encoded as the scan reaches them, at most the longest POSIX class name
    // ahead, so a run of classes costs linear time.
    let (mut units, mut next) = (Vec::<u32>::new(), pos);
    let mut fill = |units: &mut Vec<u32>, upto: usize| {
        while units.len() < upto && next < glob.len() {
            let mut b = [0u16; 2];
            units.extend(
                glob[next]
                    .encode_utf16(&mut b)
                    .iter()
                    .map(|&u| u32::from(u)),
            );
            next += 1;
        }
    };
    // A surrogate half of an astral member is written as an escape, which a Unicode-mode
    // expression pairs back into the code point.
    let esc = |u: u32| -> String {
        match char::from_u32(u) {
            Some(c @ ('[' | ']' | '\\' | '-')) => format!("\\{c}"),
            Some(c) => c.to_string(),
            None => format!("\\u{u:04X}"),
        }
    };
    let (mut ranges, mut negs): (Vec<String>, Vec<&str>) = (Vec::new(), Vec::new());
    let (mut i, mut saw_start, mut negate, mut end_pos) = (1, false, false, 0);
    let mut range_start: Option<u32> = None;
    let mut unicode = false;
    let at = |units: &[u32], i: usize, c: char| units.get(i) == Some(&(c as u32));
    'scan: while {
        fill(&mut units, i + 11);
        i < units.len()
    } {
        let c = units[i];
        if (at(&units, i, '!') || at(&units, i, '^')) && i == 1 {
            negate = true;
            i += 1;
            continue;
        }
        if at(&units, i, ']') && saw_start {
            end_pos = i + 1;
            break;
        }
        saw_start = true;
        if at(&units, i, '[') {
            for &(name, source, negated, needs_unicode) in POSIX_CLASSES {
                if name.chars().enumerate().all(|(k, n)| at(&units, i + k, n)) {
                    if range_start.is_some() {
                        return Some(("$.".into(), None, glob.len() - pos, false));
                    }
                    i += name.len();
                    unicode |= needs_unicode;
                    if negated {
                        negs.push(source);
                    } else {
                        ranges.push(source.to_string());
                    }
                    continue 'scan;
                }
            }
        }
        if let Some(start) = range_start.take() {
            if c > start {
                ranges.push(format!("{}-{}", esc(start), esc(c)));
            } else if c == start {
                ranges.push(esc(c));
            }
            i += 1;
        } else if at(&units, i + 1, '-') && at(&units, i + 2, ']') {
            ranges.push(format!("{}\\-", esc(c)));
            i += 2;
        } else if at(&units, i + 1, '-') {
            range_start = Some(c);
            i += 2;
        } else {
            ranges.push(esc(c));
            i += 1;
        }
    }
    if end_pos < i {
        return None;
    }
    // `]` is one unit, so the class ends on a char boundary.
    let (mut consumed, mut seen) = (0, 0);
    while seen < end_pos {
        seen += glob[pos + consumed].len_utf16();
        consumed += 1;
    }
    if ranges.is_empty() && negs.is_empty() {
        return Some(("$.".into(), None, glob.len() - pos, false));
    }
    if negs.is_empty() && ranges.len() == 1 && !negate {
        let r = &ranges[0];
        let plain = r.chars().count() == 1 || (r.chars().count() == 2 && r.starts_with('\\'));
        if plain {
            let c = r.chars().last().unwrap();
            let mut source = String::new();
            push_escaped(&mut source, c);
            if c == '-' {
                source = "-".into();
            }
            return Some((source, Some(c), consumed, false));
        }
    }
    let sranges = format!("[{}{}]", if negate { "^" } else { "" }, ranges.concat());
    let snegs = format!("[{}{}]", if negate { "" } else { "^" }, negs.concat());
    let source = if !ranges.is_empty() && !negs.is_empty() {
        format!("({sranges}|{snegs})")
    } else if !ranges.is_empty() {
        sranges
    } else {
        snegs
    };
    Some((source, None, consumed, unicode))
}

/// minimatch's guard at the start of a pattern: a wildcard does not match a leading `.`
/// unless dots are allowed, and a pattern starting with `.` and a wildcard, or a wildcard
/// where dots are allowed, does not match `.` or `..`. The traversal guard only acts at
/// the segment start, so a later iteration of a repeated extglob passes it.
fn start_guard(src: &str, nodot: bool) -> &'static str {
    let b = src.as_bytes();
    let wild = |i: usize| b.get(i).is_some_and(|&c| c == b'[' || c == b'.');
    if (!nodot && wild(0))
        || (src.starts_with("\\.") && wild(2))
        || (src.starts_with("\\.\\.") && wild(4))
    {
        "(?!(?:^|\\/)\\.\\.?(?:$|\\/))"
    } else if nodot && wild(0) {
        "(?!\\.)"
    } else {
        ""
    }
}

/// minimatch's optimizationLevel 2 on a split path or pattern, in place: drop `.` and
/// empty inner segments and fold `x/..`. Answers whether anything changed.
fn fold_segments(parts: &mut Vec<String>, win32: bool, is_pattern: bool) -> bool {
    let mut changed = false;
    loop {
        let mut again = false;
        let mut i = 1;
        while i + 1 < parts.len() {
            if i == 1 && parts[1].is_empty() && parts[0].is_empty() {
                i += 1;
                continue;
            }
            if parts[i] == "." || parts[i].is_empty() {
                parts.remove(i);
                again = true;
            } else {
                i += 1;
            }
        }
        if parts.len() == 2 && parts[0] == "." && (parts[1] == "." || parts[1].is_empty()) {
            parts.pop();
            again = true;
        }
        for dd in 1..parts.len() {
            let p = &parts[dd - 1];
            if parts[dd] == ".."
                && !p.is_empty()
                && p != "."
                && p != ".."
                && p != "**"
                && (is_pattern || !(win32 && is_drive(p)))
            {
                let keep_dot =
                    is_pattern && dd == 1 && parts.get(dd + 1).is_some_and(|n| n == "**");
                parts.drain(dd - 1..=dd);
                if keep_dot {
                    parts.insert(dd - 1, ".".into());
                }
                again = true;
                break;
            }
        }
        changed |= again;
        if !again {
            break;
        }
    }
    if parts.is_empty() {
        parts.push(String::new());
    }
    changed
}

/// minimatch's preprocessing at optimizationLevel 2: collapse `**/**`, split `**/../a/b`
/// into `../a/b` and `**/a/b`, then merge alternatives (its second phase).
fn preprocess(mut patterns: Vec<Vec<String>>, win32: bool) -> Vec<Vec<String>> {
    let named = |s: Option<&String>| s.is_some_and(|s| !s.is_empty() && s != "." && s != "..");
    let mut changed = true;
    while changed {
        changed = false;
        let mut k = 0;
        while k < patterns.len() {
            let mut gs = 0usize;
            while let Some(found) = patterns[k][gs..]
                .iter()
                .position(|s| s == "**")
                .map(|p| p + gs)
            {
                let parts = &mut patterns[k];
                let mut gss = found;
                while parts.get(gss + 1).is_some_and(|s| s == "**") {
                    gss += 1;
                }
                if gss > found {
                    parts.drain(found + 1..=gss);
                }
                if parts.get(found + 1).is_some_and(|s| s == "..")
                    && named(parts.get(found + 2))
                    && named(parts.get(found + 3))
                {
                    changed = true;
                    parts.remove(found);
                    let mut other = parts.clone();
                    other[found] = "**".into();
                    patterns.push(other);
                    gs = found;
                } else {
                    gs = found + 1;
                }
            }
            changed = fold_segments(&mut patterns[k], win32, true) || changed;
            k += 1;
        }
    }
    // The second phase: a pattern that `parts_match` merges into a later one is dropped,
    // and the later one becomes the merge. Without a `*` or `**` segment, only equal
    // patterns merge, so dropping duplicates answers the same in linear time.
    if patterns.iter().flatten().all(|s| s != "*" && s != "**") {
        let mut seen = HashSet::new();
        let mut unique: Vec<_> = patterns
            .into_iter()
            .rev()
            .filter(|p| seen.insert(p.clone()))
            .collect();
        unique.reverse();
        return unique;
    }
    for i in 0..patterns.len().saturating_sub(1) {
        for j in i + 1..patterns.len() {
            if let Some(merged) = parts_match(&patterns[i], &patterns[j]) {
                patterns[i].clear();
                patterns[j] = merged;
                break;
            }
        }
    }
    patterns.retain(|p| !p.is_empty());
    patterns
}

/// minimatch's partsMatch with empty-globstar matching: the one pattern that matches
/// everything `a` and `b` do, when they differ only by `*` against a name or by a `**`
/// that may match nothing.
fn parts_match(a: &[String], b: &[String]) -> Option<Vec<String>> {
    let (mut ai, mut bi, mut which) = (0, 0, None);
    let mut result = Vec::new();
    let star_takes = |s: &String| !s.is_empty() && !s.starts_with('.') && s != "**";
    while ai < a.len() && bi < b.len() {
        if a[ai] == b[bi] {
            result.push(a[ai].clone());
            ai += 1;
            bi += 1;
        } else if a[ai] == "**" && a.get(ai + 1) == Some(&b[bi]) {
            result.push(a[ai].clone());
            ai += 1;
        } else if b[bi] == "**" && b.get(bi + 1) == Some(&a[ai]) {
            result.push(b[bi].clone());
            bi += 1;
        } else if a[ai] == "*" && star_takes(&b[bi]) && which != Some('b') {
            which = Some('a');
            result.push(a[ai].clone());
            ai += 1;
            bi += 1;
        } else if b[bi] == "*" && star_takes(&a[ai]) && which != Some('a') {
            which = Some('b');
            result.push(b[bi].clone());
            ai += 1;
            bi += 1;
        } else {
            return None;
        }
    }
    (a.len() == b.len()).then_some(result)
}

fn hidden(segment: Option<&String>) -> bool {
    segment.is_some_and(|s| s.starts_with('.'))
}

fn match_segments<P, E>(
    file: &[String],
    pattern: &[Part<P>],
    mut fi: usize,
    test: &mut dyn FnMut(&P, &str) -> Result<bool, E>,
) -> Result<bool, E> {
    let mut pi = 0;
    while fi < file.len() && pi < pattern.len() {
        let hit = match &pattern[pi] {
            Part::Literal(l) => file[fi] == *l,
            Part::Pattern(p) => test(p, &file[fi])?,
            Part::Globstar => false,
        };
        if !hit {
            return Ok(false);
        }
        fi += 1;
        pi += 1;
    }
    if pi < pattern.len() {
        return Ok(false);
    }
    Ok(fi == file.len() || (fi + 1 == file.len() && file[fi].is_empty()))
}

/// minimatch's globstar walk: a head before the first `**`, a tail after the last, and
/// the sections between them placed left to right.
fn match_parts<P, E>(
    file: &[String],
    pattern: &[Part<P>],
    test: &mut dyn FnMut(&P, &str) -> Result<bool, E>,
) -> Result<bool, E> {
    let globstar = |p: &Part<P>| matches!(p, Part::Globstar);
    let Some(first) = pattern.iter().position(globstar) else {
        return match_segments(file, pattern, 0, test);
    };
    let last = pattern.iter().rposition(globstar).unwrap();
    let (head, tail) = (&pattern[..first], &pattern[last + 1..]);
    let fi = head.len();
    if fi > 0 && !match_segments(&file[..fi.min(file.len())], head, 0, test)? {
        return Ok(false);
    }
    let mut tail_match = 0;
    if !tail.is_empty() {
        if tail.len() + fi > file.len() {
            return Ok(false);
        }
        if match_segments(file, tail, file.len() - tail.len(), test)? {
            tail_match = tail.len();
        } else {
            if !file.last().is_some_and(|s| s.is_empty())
                || fi + tail.len() == file.len()
                || !match_segments(file, tail, file.len() - tail.len() - 1, test)?
            {
                return Ok(false);
            }
            tail_match = tail.len() + 1;
        }
    }
    let end = file.len() - tail_match;
    if first == last {
        if (fi..end).any(|i| hidden(file.get(i))) {
            return Ok(false);
        }
        return Ok(tail_match > 0 || fi < end);
    }
    let mut sections: Vec<&[Part<P>]> = Vec::new();
    let mut start = first + 1;
    for i in first + 1..=last {
        if globstar(&pattern[i]) {
            sections.push(&pattern[start..i]);
            start = i + 1;
        }
    }
    // minimatch bounds section `k` by the lengths of the sections *before* section
    // `n - 1 - k`, its prefix sums read in reverse, not by the sections after it.
    let mut before = vec![0isize];
    for s in &sections[..sections.len() - 1] {
        before.push(before.last().unwrap() + s.len() as isize);
    }
    let bounds: Vec<isize> = sections
        .iter()
        .zip(before.iter().rev())
        .map(|(s, b)| end as isize - b - s.len() as isize)
        .collect();
    Ok(match_sections(file, &sections, &bounds, fi, 0, tail_match > 0, test)? == Some(true))
}

/// `Some(answer)` when the walk is decided, `None` when this placement cannot match.
fn match_sections<P, E>(
    file: &[String],
    sections: &[&[Part<P>]],
    bounds: &[isize],
    mut fi: usize,
    si: usize,
    mut saw_tail: bool,
    test: &mut dyn FnMut(&P, &str) -> Result<bool, E>,
) -> Result<Option<bool>, E> {
    let Some(body) = sections.get(si) else {
        while fi < file.len() {
            saw_tail = true;
            if hidden(file.get(fi)) {
                return Ok(Some(false));
            }
            fi += 1;
        }
        return Ok(Some(saw_tail));
    };
    while fi as isize <= bounds[si] {
        let upto = (fi + body.len()).min(file.len());
        if match_segments(&file[..upto], body, fi, test)? && si < 200 {
            match match_sections(
                file,
                sections,
                bounds,
                fi + body.len(),
                si + 1,
                saw_tail,
                test,
            )? {
                Some(false) => {}
                decided => return Ok(decided),
            }
        }
        if hidden(file.get(fi)) {
            return Ok(Some(false));
        }
        fi += 1;
    }
    Ok(None)
}
