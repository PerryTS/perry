//! `util.inspect` / `console.log` for a `URLSearchParams`, a
//! `class X extends URLSearchParams` instance, and a URLSearchParams iterator
//! (#16261). Node renders each through its own `[util.inspect.custom]` in
//! `lib/internal/url.js`; the list lives in private state, so the generic
//! object formatter printed `{}` (or only a subclass's own fields).
//!
//! The two Node forms reproduced here:
//! - params: `Name { 'k' => 'v', … }`, `Name {}` when empty, and
//!   `Name {\n  'k' => 'v',\n  … }` once the joined entries are longer than
//!   `breakLength` (80). `Name` is `this.constructor.name`; a subclass's own
//!   fields are not printed.
//! - iterator: `URLSearchParams Iterator { … }` over the pairs not yet
//!   yielded, one per line when the same items inspected as an array would
//!   break; `URLSearchParams Iterator {  }` when nothing is left.

use super::array_layout::{STRING_PIECE_SEPARATOR, inspect_string_pieces, inspect_wtf8_value};
use super::colors::styled;
use super::inspect_settings;
use super::value_repr::{ArrayEntry, array_body, hidden_length_entry};
use crate::object::ObjectHeader;
use crate::url::search_params_iter::{
    KIND_ENTRIES, KIND_KEYS, URL_SEARCH_PARAMS_ITERATOR_CLASS_ID, remaining_pairs,
};

/// Node's rendering of `obj` when it is a URLSearchParams, a subclass
/// instance or a URLSearchParams iterator; `None` for any other object. With
/// `customInspect` off Node's generic form applies, which names the
/// `Symbol.toStringTag` beside the constructor and shows no entries.
///
/// # Safety
/// `obj` is a live ordinary object (callers gate on the GC object type).
pub(super) unsafe fn format_url_search_params(
    obj: *const ObjectHeader,
    depth: usize,
) -> Option<String> {
    let class_id = (*obj).class_id;
    let custom = inspect_settings().custom_inspect;
    if class_id == URL_SEARCH_PARAMS_ITERATOR_CLASS_ID {
        if !custom {
            return Some("Object [URLSearchParams Iterator] {}".to_string());
        }
        let (kind, pairs) = remaining_pairs(obj as *mut ObjectHeader);
        return Some(format_iterator(kind, &pairs, depth));
    }
    // A native params object is its own list; a subclass instance holds the
    // list in an internal own key, so its own fields stay out of the
    // rendering, as in Node.
    let params = if crate::url_hooks::shape_is_url_search_params(obj as *mut ObjectHeader) {
        obj as *mut ObjectHeader
    } else {
        crate::url_hooks::url_search_params_backing_of(crate::value::js_nanbox_pointer(obj as i64))?
    };
    // The pairs are copied out before the name lookup, which can allocate.
    let pairs = crate::url_hooks::try_read_as_search_params(params)?;
    // Node prints `this.constructor.name`, read through the chain without
    // running an accessor.
    let name = crate::object::property_ops::put_value::inherited_constructor_name(
        crate::value::js_nanbox_pointer(obj as i64),
    )
    .unwrap_or_else(|| "URLSearchParams".to_string());
    if !custom {
        // shortcut: a subclass's own fields are not listed here, as Node's
        // generic form would; add them if a program relies on that output.
        return Some(if name == "URLSearchParams" {
            "URLSearchParams {}".to_string()
        } else {
            format!("{name} [URLSearchParams] {{}}")
        });
    }
    Some(format_params(&name, &pairs))
}

fn format_params(name: &str, pairs: &[(String, String)]) -> String {
    custom_inspect_params(
        || name.to_string(),
        pairs,
        super::settings::break_length(),
        |quoted| styled(quoted, "string"),
    )
}

/// The params rendering of Node's `URLSearchParams.prototype[util.inspect.custom]`
/// after its receiver and depth checks: `stylize` styles each quoted name and
/// value, and the entries break onto their own lines once their joined,
/// uncoloured length exceeds `break_length` (NaN: never). `stylize` and `name`
/// can run user code, so the name is read last, as in Node.
pub(crate) fn custom_inspect_params(
    name: impl FnOnce() -> String,
    pairs: &[(String, String)],
    break_length: f64,
    mut stylize: impl FnMut(String) -> String,
) -> String {
    if pairs.is_empty() {
        return format!("{} {{}}", name());
    }
    // An absent `breakLength` is `inspect`'s default for the strings.
    let string_break = if break_length.is_nan() {
        128.0
    } else {
        break_length
    };
    let mut string = |s: &str| {
        inspect_string_pieces(s, 0, string_break)
            .into_iter()
            .map(&mut stylize)
            .collect::<Vec<_>>()
            .join(STRING_PIECE_SEPARATOR)
    };
    let output: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{} => {}", string(k), string(v)))
        .collect();
    // Node sums each entry's `removeColors(entry).length` plus a ", " between
    // entries.
    let length: usize = output
        .iter()
        .map(|entry| {
            let plain = super::strip_vt::strip_vt_control_sequences(entry.as_bytes());
            String::from_utf8_lossy(&plain).encode_utf16().count() + 2
        })
        .sum::<usize>()
        - 2;
    let name = name();
    if length as f64 > break_length {
        format!("{name} {{\n  {} }}", output.join(",\n  "))
    } else {
        format!("{name} {{ {} }}", output.join(", "))
    }
}

/// An array of already-rendered items, laid out as `inspect` would at the top
/// level (with `showHidden`'s `[length]` tail, as under `%o`).
fn array_of(items: &[String]) -> String {
    let length = items.len();
    let mut parts: Vec<ArrayEntry> = items
        .iter()
        .map(|text| ArrayEntry::new(text.clone(), false))
        .collect();
    if inspect_settings().show_hidden {
        parts.push(hidden_length_entry(length));
    }
    array_body(parts, 0, inspect_settings().compact, 0)
}

fn format_iterator(kind: i32, pairs: &[(f64, f64)], depth: usize) -> String {
    // Each item is `inspect(item)` with a fresh context, as Node's
    // `innerInspect` does.
    let string = |text: &[u8]| inspect_wtf8_value(text, 0);
    // Styling a string can run the program, which may delete the entries still
    // to come, and nothing else holds their strings: all are read before.
    let text = |value: f64| super::jsvalue_string_wtf8(value).unwrap_or_default();
    let texts: Vec<_> = pairs
        .iter()
        .map(|&(name, value)| (text(name), text(value)))
        .collect();
    let items: Vec<String> = texts
        .iter()
        .map(|(name, value)| match kind {
            KIND_KEYS => string(name),
            KIND_ENTRIES if super::past_depth(depth + 1) => "[Array]".to_string(),
            KIND_ENTRIES => array_of(&[string(name), string(value)]),
            _ => string(value),
        })
        .collect();
    // Node breaks the items when `inspect(items)` (as an array) would.
    let break_lines = array_of(&items).contains('\n');
    let body = if break_lines {
        format!("\n  {}", items.join(",\n  "))
    } else {
        format!(" {}", items.join(", "))
    };
    format!("URLSearchParams Iterator {{{body} }}")
}

#[cfg(test)]
mod tests {
    use super::format_params;

    fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn empty_params_print_name_and_empty_braces() {
        assert_eq!(format_params("URLSearchParams", &[]), "URLSearchParams {}");
    }

    #[test]
    fn entries_break_only_past_eighty_columns() {
        // Three 20-column entries, a 10-column one and three ", " are 76.
        let ten = "x".repeat(10);
        let with_last = |last: &str| {
            let mut items = vec![
                ("k0", ten.as_str()),
                ("k1", ten.as_str()),
                ("k2", ten.as_str()),
            ];
            items.push(("k3", last));
            format_params("P", &pairs(&items))
        };
        assert!(
            !with_last("xxxx").contains('\n'),
            "80 columns stay on one line"
        );
        assert_eq!(
            with_last("xxxxx"),
            "P {\n  'k0' => 'xxxxxxxxxx',\n  'k1' => 'xxxxxxxxxx',\n  \
             'k2' => 'xxxxxxxxxx',\n  'k3' => 'xxxxx' }"
        );
    }

    #[test]
    fn values_follow_inspect_quoting() {
        assert_eq!(
            format_params("A", &pairs(&[("q", "it's"), ("s", "a'b\"c")])),
            "A { 'q' => \"it's\", 's' => `a'b\"c` }"
        );
    }
}
