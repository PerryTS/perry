//! The float-rendered numeric text of the built-in currency path and its split
//! into typed parts (moved out of `intl.rs` for the file-size limit).

use super::*;

pub(super) fn format_number_parts(
    value: f64,
    locale: &str,
    fixed_fraction_digits: Option<usize>,
    max_fraction_digits: Option<usize>,
) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }

    let negative = value.is_sign_negative() && value != 0.0;
    let abs = value.abs();
    let raw = if let Some(digits) = fixed_fraction_digits {
        format!("{:.*}", digits, abs)
    } else {
        let digits = max_fraction_digits.unwrap_or(3);
        let mut s = format!("{:.*}", digits, abs);
        if let Some(dot) = s.find('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.len() == dot + 1 {
                s.pop();
            }
        }
        s
    };

    let (int_part, frac_part) = raw.split_once('.').unwrap_or((&raw, ""));
    let de_style = locale.eq_ignore_ascii_case("de") || locale.starts_with("de-");
    let group_sep = if de_style { '.' } else { ',' };
    let decimal_sep = if de_style { ',' } else { '.' };
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&number_format::group_integer_digits_for_locale(
        int_part, group_sep, locale,
    ));
    if !frac_part.is_empty() {
        out.push(decimal_sep);
        out.push_str(frac_part);
    }
    out
}

/// Split an already-formatted numeric string (e.g. `-1,234.50`, `Infinity`,
/// `NaN`) into typed `formatToParts` segments under `locale`. The concatenation
/// of the segment values reproduces the input string exactly, so `format()` and
/// `formatToParts()` stay byte-consistent (the invariant the spec's own
/// `formatToParts` main test asserts: `format(x) === parts.map(p=>p.value).join('')`).
pub(super) fn split_numeric_parts(s: &str, locale: &str, parts: &mut Vec<(&'static str, String)>) {
    let de_style = locale.eq_ignore_ascii_case("de") || locale.starts_with("de-");
    let group_sep = if de_style { '.' } else { ',' };
    let decimal_sep = if de_style { ',' } else { '.' };

    let mut rest = s;
    if let Some(stripped) = rest.strip_prefix('-') {
        parts.push(("minusSign", "-".to_string()));
        rest = stripped;
    }
    if rest == "Infinity" {
        parts.push(("infinity", rest.to_string()));
        return;
    }
    if rest == "NaN" {
        parts.push(("nan", rest.to_string()));
        return;
    }

    let (int_part, frac_part) = match rest.split_once(decimal_sep) {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut cur = String::new();
    for ch in int_part.chars() {
        if ch == group_sep {
            if !cur.is_empty() {
                parts.push(("integer", std::mem::take(&mut cur)));
            }
            parts.push(("group", ch.to_string()));
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        parts.push(("integer", cur));
    }
    if let Some(frac) = frac_part {
        parts.push(("decimal", decimal_sep.to_string()));
        parts.push(("fraction", frac.to_string()));
    }
}
