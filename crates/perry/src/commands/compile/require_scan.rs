//! `require` scans over a module's text.
//!
//! Every pattern here contains the callee's name, and most modules do not hold
//! it, or hold it a few times in megabytes. So a scan finds the name by
//! substring search and tests the rest of the pattern around each hit. The
//! answers are those of the regular expressions in the tests, match for match.

use std::sync::OnceLock;

use memchr::memmem;
use perry_perex::tooling::Regex;

/// `callee("specifier")`, whitespace allowed around the parentheses.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LiteralCall<'t> {
    pub(crate) start: usize,
    /// Past the closing parenthesis.
    pub(crate) end: usize,
    pub(crate) spec: &'t str,
}

/// The calls of the identifier or member path `callee` with one string literal,
/// where it is not the tail of a longer name or path.
pub(crate) fn literal_calls<'t>(source: &'t str, callee: &str) -> Vec<LiteralCall<'t>> {
    scan(source, callee, false, |at, taken| {
        // The character before belongs to the match: two calls that touch
        // (`)` and the next callee) are one match.
        let Some(before) = source[..at].chars().next_back() else {
            return true;
        };
        before == '\n'
            || at - before.len_utf8() >= taken
                && !(before.is_ascii_alphanumeric() || matches!(before, '_' | '$' | '.'))
    })
}

/// Every `require("specifier")`, also one with a trailing comma, and also where
/// `require` ends a longer name.
pub(crate) fn require_text_calls(source: &str) -> Vec<LiteralCall<'_>> {
    scan(source, "require", true, |_, _| true)
}

/// Calls in source order, none inside another. `starts(at, taken)` accepts a hit
/// at `at` when the match before ended at `taken`.
fn scan<'t>(
    source: &'t str,
    callee: &str,
    trailing_comma: bool,
    starts: impl Fn(usize, usize) -> bool,
) -> Vec<LiteralCall<'t>> {
    let mut calls = Vec::new();
    let Some(first) = callee.chars().next() else {
        return calls;
    };
    let finder = memmem::Finder::new(callee);
    let (mut from, mut taken) = (0, 0);
    while let Some(found) = finder.find(&source.as_bytes()[from..]) {
        let at = from + found;
        from = at + first.len_utf8();
        if !starts(at, taken) {
            continue;
        }
        if let Some((spec, end)) = literal_argument(source, at + callee.len(), trailing_comma) {
            calls.push(LiteralCall {
                start: at,
                end,
                spec,
            });
            (from, taken) = (end, end);
        }
    }
    calls
}

/// The specifier of `("specifier")` at `at`, and the offset past it. Either
/// quote ends the text, as either starts it: a specifier holds none.
fn literal_argument(source: &str, at: usize, trailing_comma: bool) -> Option<(&str, usize)> {
    let quotes = ['\'', '"'];
    let rest = source[at..].trim_start().strip_prefix('(')?;
    let rest = rest.trim_start().strip_prefix(quotes)?;
    let (spec, rest) = rest.split_at(rest.find(quotes)?);
    if spec.is_empty() {
        return None;
    }
    let mut rest = rest[1..].trim_start();
    if trailing_comma {
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    }
    let rest = rest.strip_prefix(')')?;
    Some((spec, source.len() - rest.len()))
}

/// Does a line start with a declaration of `require`: `function require(`, or
/// `const`, `let` or `var` with the name as its first binding?
pub(crate) fn declares_require(source: &str) -> bool {
    memmem::find_iter(source.as_bytes(), "require").any(|at| {
        let before = source[..at].trim_end();
        if before.len() == at {
            return false;
        }
        let after = &source[at + "require".len()..];
        let (keyword, ends) = if let Some(head) = before.strip_suffix("function") {
            (head, after.trim_start().starts_with('('))
        } else if let Some(head) = ["const", "let", "var"]
            .iter()
            .find_map(|keyword| before.strip_suffix(keyword))
        {
            (head, !after.chars().next().is_some_and(is_word))
        } else {
            return false;
        };
        let line = keyword.trim_end_matches(|c: char| c != '\n' && c.is_whitespace());
        ends && (line.is_empty() || line.ends_with('\n'))
    })
}

/// A word character of a regular expression's `\b`.
fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    static WORD: OnceLock<Regex> = OnceLock::new();
    WORD.get_or_init(|| Regex::new(r"^\w").expect("word character regex"))
        .is_match(c.encode_utf8(&mut [0; 4]))
}

#[cfg(test)]
#[path = "require_scan_tests.rs"]
mod tests;
