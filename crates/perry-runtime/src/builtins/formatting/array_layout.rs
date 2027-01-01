//! Node's `util.inspect` layout of an array body and of a string value:
//! `groupArrayElements`, the array arm of `reduceToSingleString` with
//! `isBelowBreakLength`, and the long-string split of `formatPrimitive`
//! (node `lib/internal/util/inspect.js`, with `compact` 3).
//!
//! Perry's formatters build a nested value's text with its continuation
//! lines indented relative to the value itself and let each enclosing
//! container add two spaces per level. Node's text carries the absolute
//! indentation. Where node measures a length, the relative text is measured
//! with the indentation it will be printed with added back (`node_len`), so
//! the decisions are node's.

use super::colors::{styled, uncoloured};
use super::settings::is_too_wide;
use crate::object_value_doors::object_door;
use std::borrow::Cow;

/// node `inspectDefaultOptions.breakLength`.
pub(crate) const BREAK_LENGTH: f64 = 80.0;
/// node `inspectDefaultOptions.compact`.
const COMPACT: usize = 3;
/// node `kMinLineLength`: shorter strings are never split.
const MIN_LINE_LENGTH: usize = 16;
/// One space and one comma between two entries.
const SEPARATOR_SPACE: usize = 2;

/// node `ctx.indentationLvl` of a value at nesting `depth`: every array
/// element and object property adds two.
pub(crate) fn indentation_for_depth(depth: usize) -> usize {
    depth * 2
}

pub(super) fn utf16_len(s: &str) -> usize {
    if s.is_ascii() {
        return s.len();
    }
    s.chars().map(char::len_utf16).sum()
}

/// node `getStringWidth(str)` for uncoloured text: C0 controls take no
/// column, every other character one. (Node's ICU east-asian width is not
/// modelled: a full-width character counts as one column here.)
fn string_width(s: &str) -> usize {
    s.chars().filter(|c| (*c as u32) >= 32).count()
}

/// The `.length` node sees for an entry whose continuation lines will be
/// printed `child_indent` columns further right than they are in `text`.
fn node_len(text: &str, child_indent: usize) -> usize {
    utf16_len(&uncoloured(text)) + text.matches('\n').count() * child_indent
}

fn node_width(text: &str, child_indent: usize) -> usize {
    string_width(&uncoloured(text)) + text.matches('\n').count() * child_indent
}

/// node `isBelowBreakLength` with `base === ''`.
fn is_below_break_length(output: &[String], start: usize, child_indent: usize) -> bool {
    let mut total = output.len() + start;
    if is_too_wide(total + output.len()) {
        return false;
    }
    for text in output {
        total += node_len(text, child_indent);
        if is_too_wide(total) {
            return false;
        }
    }
    true
}

/// node `groupArrayElements`: lay more than six short entries out in
/// columns. `pad_start` is node's `order`: right-align when every value is a
/// number or bigint, left-align otherwise. `None` when node keeps the
/// entries as they are.
fn group_array_elements(
    output: &[String],
    indentation: usize,
    pad_start: bool,
) -> Option<Vec<String>> {
    let break_length = super::settings::break_length();
    if break_length.is_nan() {
        return None;
    }
    let child_indent = indentation + 2;
    // The entry past `maxArrayLength`, "... n more items", keeps its own line.
    let (output, more, entry_count) = match output.split_last() {
        Some((more, shown)) if super::settings::max_array_length() < output.len() as f64 => {
            (shown, Some(more), output.len())
        }
        _ => (output, None, output.len()),
    };
    let data_len: Vec<usize> = output.iter().map(|t| node_width(t, child_indent)).collect();
    let total_length: usize = data_len.iter().map(|len| len + SEPARATOR_SPACE).sum();
    let max_length = data_len.iter().copied().max().unwrap_or(0);
    let actual_max = max_length + SEPARATOR_SPACE;
    // At least three entries fit next to each other, and no entry is longer
    // than a fifth of all of them together.
    if !(((actual_max * 3 + indentation) as f64) < break_length
        && (total_length as f64 / actual_max as f64 > 5.0 || max_length <= 6))
    {
        return None;
    }
    let approx_char_heights = 2.5_f64;
    let average_bias = (actual_max as f64 - total_length as f64 / entry_count as f64).sqrt();
    let biased_max = (actual_max as f64 - 3.0 - average_bias).max(1.0);
    let columns = [
        ((approx_char_heights * biased_max * output.len() as f64).sqrt() / biased_max).round()
            as usize,
        (break_length as usize - indentation) / actual_max,
        COMPACT * 4,
        15,
    ]
    .into_iter()
    .min()
    .unwrap_or(1);
    if columns <= 1 {
        return None;
    }
    let max_line_length: Vec<usize> = (0..columns)
        .map(|column| {
            data_len
                .iter()
                .skip(column)
                .step_by(columns)
                .copied()
                .max()
                .unwrap_or(0)
                + SEPARATOR_SPACE
        })
        .collect();
    let pad = |text: &str, target: usize| -> String {
        let fill = " ".repeat(target.saturating_sub(utf16_len(text)));
        if pad_start {
            format!("{fill}{text}")
        } else {
            format!("{text}{fill}")
        }
    };
    let mut rows = Vec::with_capacity(output.len().div_ceil(columns));
    for row_start in (0..output.len()).step_by(columns) {
        let row_end = (row_start + columns).min(output.len());
        let mut row = String::new();
        for j in row_start..row_end - 1 {
            // node pads to a `.length`; the width/length difference of
            // non-ASCII text is added back the way node adds colour codes.
            let target = max_line_length[j - row_start] + utf16_len(&output[j]) - data_len[j];
            row.push_str(&pad(&format!("{}, ", output[j]), target));
        }
        let last = row_end - 1;
        if pad_start {
            let target = max_line_length[last - row_start] + utf16_len(&output[last])
                - data_len[last]
                - SEPARATOR_SPACE;
            row.push_str(&pad(&output[last], target));
        } else {
            row.push_str(&output[last]);
        }
        rows.push(row);
    }
    rows.extend(more.cloned());
    Some(rows)
}

/// Each entry on its own line; continuation lines move two columns right
/// with the entry.
fn one_entry_per_line(output: &[String]) -> String {
    let body = output
        .iter()
        .map(|text| format!("  {}", text.replace('\n', "\n  ")))
        .collect::<Vec<_>>()
        .join(",\n");
    format!("[\n{body}\n]")
}

/// node `reduceToSingleString` for an array (braces `[`/`]`, no base) at
/// nesting `depth`. `pad_start`: every element is a number or bigint.
/// `compact` false is node's `compact: false`: one entry per line.
///
/// node also keeps a body off one line when the value nests `compact` (3)
/// or more objects below it (`ctx.currentDepth - recurseTimes`); with the
/// default depth of 2 that cannot happen, and Perry's formatters do not track
/// it.
#[cfg(test)]
fn reduce_array_entries(
    entries: Vec<String>,
    depth: usize,
    pad_start: bool,
    compact: bool,
) -> String {
    array_body(entries, depth, pad_start, compact, 0)
}

/// The text of a view whose first elements are `shown`. Not part of
/// `format_view`, of which there is one per element kind.
///
/// # Safety
/// `owner` is the live view.
#[inline(never)]
unsafe fn view_text(
    owner: usize,
    name: &str,
    len: usize,
    depth: usize,
    shown: Vec<String>,
) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let view = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(owner as i64));
    let addr = || crate::value::js_nanbox_get_pointer(view.get_nanbox_f64()) as usize;
    let size = format!("({len})");
    let mut prefix =
        super::tag::builtin_name(&view, name, &size).unwrap_or_else(|| format!("{name}{size}"));
    prefix.push(' ');
    if super::past_depth(depth)
        && (len > 0
            || !crate::buffer::buffer_own_prop_names(addr()).is_empty()
            || super::boxed_primitives::has_shown_symbol(&view))
    {
        return super::special(super::tag::name_past_depth(&view, name));
    }
    let flavour = if name.starts_with("Big") {
        "bigint"
    } else {
        "number"
    };
    let mut entries: Vec<_> = shown
        .into_iter()
        .map(|text| styled(text, flavour))
        .collect();
    let (_, rest) = super::settings::shown_items(len);
    entries.extend(super::value_repr::more_items_label(rest));
    let names = crate::typedarray_props::named_keys(addr());
    let names = crate::value::js_nanbox_pointer(names as i64);
    entries.extend(super::own_entries_named(&view, names, depth));
    // As Node, which aligns the columns by the value at each entry's index.
    let pad_start = entries.len() <= len;
    let compact = super::inspect_settings().compact;
    let body = array_body(entries, depth, pad_start, compact, utf16_len(&prefix));
    prefix + &body
}

pub(crate) fn format_view(
    owner: usize,
    name: &str,
    len: usize,
    depth: usize,
    element: impl Fn(usize) -> String,
) -> String {
    let count = if super::past_depth(depth) {
        0
    } else {
        super::settings::shown_items(len).0
    };
    // SAFETY: the caller passes a live view, and reading an element collects nothing.
    unsafe { view_text(owner, name, len, depth, (0..count).map(element).collect()) }
}

pub(super) fn array_body(
    entries: Vec<String>,
    depth: usize,
    pad_start: bool,
    compact: bool,
    prefix: usize,
) -> String {
    if entries.is_empty() {
        return "[]".to_string();
    }
    let indentation = indentation_for_depth(depth);
    let entry_count = entries.len();
    let mut output = entries;
    if super::inspect_settings().is_compact_true {
        // Beside a bare bracket a single entry stays, however wide.
        let is_beside_bracket = output.len() == 1 && prefix == 0;
        let fits = (is_beside_bracket || is_below_break_length(&output, 0, indentation + 2))
            && !output.iter().any(|entry| entry.contains('\n'));
        return if fits {
            format!("[ {} ]", output.join(", "))
        } else {
            one_entry_per_line(&output)
        };
    }
    if compact
        && entry_count > 6
        && let Some(grouped) = group_array_elements(&output, indentation, pad_start)
    {
        output = grouped;
    }
    let grouped = output.len() < entry_count;
    if compact && !grouped {
        // `[`.length + 10, node's allowance for what else shares the line.
        let start = output.len() + indentation + prefix + 1 + 10;
        if is_below_break_length(&output, start, indentation + 2) {
            let joined = output.join(", ");
            if !joined.contains('\n') {
                return format!("[ {joined} ]");
            }
        }
    }
    one_entry_per_line(&output)
}

/// node `strEscape` + `addQuotes`: single quotes unless the text holds one;
/// then double quotes, or backticks when it also holds a double quote.
pub(crate) fn quote_inspect_string(s: &str) -> String {
    quote_inspect(s.as_bytes(), s.chars().map(u32::from))
}

/// [`quote_inspect_string`] over a WTF-8 payload: a lone surrogate is
/// escaped as `\udXXX`, as node's `strEscape` does (#17149).
pub(crate) fn quote_inspect_wtf8(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => quote_inspect_string(text),
        Err(_) => quote_inspect(
            bytes,
            crate::string::wtf8::Wtf8Str::from_wtf8_bytes(bytes).code_points(),
        ),
    }
}

fn quote_inspect(bytes: &[u8], codes: impl Iterator<Item = u32>) -> String {
    let mut quote = '\'';
    if bytes.contains(&b'\'') {
        if !bytes.contains(&b'"') {
            quote = '"';
        } else if !bytes.contains(&b'`') && !bytes.windows(2).any(|w| w == b"${") {
            quote = '`';
        }
    }
    let mut out = String::with_capacity(bytes.len() + 2);
    out.push(quote);
    for code in codes {
        let Some(c) = char::from_u32(code) else {
            out.push_str(&format!("\\u{code:x}"));
            continue;
        };
        match c {
            '\'' if quote == '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            _ if code < 0x20 || (0x7f..0xa0).contains(&code) => {
                out.push_str(&format!("\\x{code:02X}"));
            }
            _ => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// A string as an inspected value at nesting `depth` (node `formatPrimitive`):
/// a string longer than 16 that does not fit the line is printed as one
/// quoted piece per source line, joined with ` +`.
pub(crate) fn inspect_wtf8_value(bytes: &[u8], depth: usize) -> String {
    inspect_wtf8_with(bytes, depth, super::settings::break_length(), |piece| {
        styled(piece, "string")
    })
}

/// [`inspect_wtf8_value`] with the settings of its caller.
pub(super) fn inspect_wtf8_with(
    bytes: &[u8],
    depth: usize,
    break_length: f64,
    style: impl Fn(String) -> String,
) -> String {
    let (bytes, more) = shown_text(bytes);
    let pieces = inspect_wtf8_pieces(&bytes, depth, break_length);
    let styled: Vec<String> = pieces.into_iter().map(style).collect();
    styled.join(STRING_PIECE_SEPARATOR) + &more
}

/// `util.inspect(text)`.
pub(crate) fn inspect_text(bytes: &[u8]) -> String {
    // The defaults are an object of the program: without objects nothing made it.
    let _defaults = object_door!(
        BEGIN_DEFAULT_LENGTHS,
        super::settings::begin_default_lengths
    )
    .and_then(|begin| begin());
    inspect_wtf8_value(bytes, 0)
}

/// The part of a string that `maxStringLength` lets through, and Node's words
/// for the rest. The limit counts UTF-16 units and may split a pair.
pub(super) fn shown_text(bytes: &[u8]) -> (Cow<'_, [u8]>, String) {
    let limit = super::settings::max_string_length();
    // Never more units than bytes; no length is above NaN.
    if limit.is_nan() || bytes.len() as f64 <= limit {
        return (Cow::Borrowed(bytes), String::new());
    }
    let units = crate::punycode::decode_wtf8_to_utf16_units(bytes);
    let len = units.len() as f64;
    if len <= limit {
        return (Cow::Borrowed(bytes), String::new());
    }
    // As `slice(0, limit)`: a negative limit counts from the end.
    let end = if limit < 0.0 {
        len + limit.trunc()
    } else {
        limit
    };
    let mut shown = Vec::new();
    crate::string::wtf8::push_wtf8(&mut shown, &units[..end.max(0.0) as usize]);
    let rest = len - limit;
    let characters = if rest > 1.0 {
        "characters"
    } else {
        "character"
    };
    let rest = super::value_repr::count_text(rest);
    (Cow::Owned(shown), format!("... {rest} more {characters}"))
}

pub(super) const STRING_PIECE_SEPARATOR: &str = " +\n  ";

/// The quoted pieces of [`inspect_wtf8_value`] under a given `breakLength`;
/// node styles each one on its own.
pub(super) fn inspect_string_pieces(s: &str, depth: usize, break_length: f64) -> Vec<String> {
    inspect_wtf8_pieces(s.as_bytes(), depth, break_length)
}

fn inspect_wtf8_pieces(bytes: &[u8], depth: usize, break_length: f64) -> Vec<String> {
    // A lone surrogate is one UTF-16 unit, as the U+FFFD in its place is.
    let len = utf16_len(&crate::util_usv::printable_text(bytes));
    let indentation = indentation_for_depth(depth);
    if len > MIN_LINE_LENGTH && (len + indentation + 4) as f64 > break_length {
        return bytes
            .split_inclusive(|b| *b == b'\n')
            .map(quote_inspect_wtf8)
            .collect();
    }
    vec![quote_inspect_wtf8(bytes)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn short_numbers_group_into_right_aligned_columns() {
        let numbers: Vec<String> = (0..30).map(|i| (i * 1000).to_string()).collect();
        let body = reduce_array_entries(numbers, 0, true, true);
        assert!(
            body.starts_with("[\n      0,  1000,  2000,  3000,  4000,\n   5000,"),
            "{body}"
        );
        assert!(
            body.ends_with("\n  25000, 26000, 27000, 28000, 29000\n]"),
            "{body}"
        );
    }

    #[test]
    fn long_strings_print_one_per_line() {
        let entries = texts(&[
            "'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'",
            "'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbb'",
            "'c'",
            "'d'",
            "'e'",
            "'f'",
            "'g'",
        ]);
        let body = reduce_array_entries(entries, 0, false, true);
        assert_eq!(body.lines().count(), 9, "{body}");
    }

    #[test]
    fn six_entries_never_group_and_fit_on_one_line() {
        let entries = texts(&["1", "2", "3", "4", "5", "6"]);
        assert_eq!(
            reduce_array_entries(entries, 0, true, true),
            "[ 1, 2, 3, 4, 5, 6 ]"
        );
        assert_eq!(reduce_array_entries(Vec::new(), 0, true, true), "[]");
    }

    #[test]
    fn mixed_short_entries_group_left_aligned() {
        let entries = texts(&["1", "'a'", "true", "null", "2", "'bb'", "3", "'c'"]);
        let body = reduce_array_entries(entries, 0, false, true);
        assert_eq!(
            body,
            "[\n  1,    'a', true,\n  null, 2,   'bb',\n  3,    'c'\n]"
        );
    }

    #[test]
    fn compact_false_is_one_entry_per_line() {
        let entries = texts(&["1", "2"]);
        assert_eq!(
            reduce_array_entries(entries, 0, true, false),
            "[\n  1,\n  2\n]"
        );
    }

    /// The limit counts UTF-16 units, not bytes, and may split a pair.
    #[test]
    fn a_string_shows_as_much_as_the_limit_lets_through() {
        use crate::builtins::formatting::{InspectSettings, InspectSettingsGuard};
        let shown = |text: &str, limit| {
            let _settings = InspectSettingsGuard::new(InspectSettings {
                max_string_length: Some(limit),
                ..InspectSettings::DEFAULT
            });
            inspect_wtf8_value(text.as_bytes(), 0)
        };
        assert_eq!(shown("éé", 2.0), "'éé'");
        assert_eq!(shown("ééé", 2.0), "'éé'... 1 more character");
        assert_eq!(shown("a😀b", 2.0), "'a\\ud83d'... 2 more characters");
        assert_eq!(shown("abcd", -1.0), "'abc'... 5 more characters");
        assert_eq!(shown("abcd", f64::NAN), "'abcd'");
    }

    #[test]
    fn quotes_follow_node() {
        assert_eq!(quote_inspect_string("a"), "'a'");
        assert_eq!(quote_inspect_string("it's"), "\"it's\"");
        assert_eq!(quote_inspect_string("it's \"x\""), "`it's \"x\"`");
        assert_eq!(quote_inspect_string("a\nb\u{1}"), "'a\\nb\\x01'");
        assert_eq!(quote_inspect_wtf8(b"\xED\xA0\x80a"), "'\\ud800a'");
        assert_eq!(quote_inspect_wtf8(b"x\xED\xB0\x80'"), "\"x\\udc00'\"");
    }

    #[test]
    fn long_multi_line_strings_split_after_each_newline() {
        let s = format!("{}\n{}", "x".repeat(50), "y".repeat(40));
        assert_eq!(
            inspect_wtf8_value(s.as_bytes(), 1),
            format!("'{}\\n' +\n  '{}'", "x".repeat(50), "y".repeat(40))
        );
        assert_eq!(inspect_wtf8_value(b"short\nline", 1), "'short\\nline'");
    }
}
