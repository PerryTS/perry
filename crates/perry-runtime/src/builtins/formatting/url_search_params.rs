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

use super::array_layout::{inspect_string_value, BREAK_LENGTH};
use super::value_repr::{array_body, hidden_length_entry, ArrayEntry};
use super::{inspect_compact_enabled, inspect_depth_limit, inspect_show_hidden};
use crate::object::ObjectHeader;
use crate::url::search_params_iter::{
    remaining_pairs, KIND_ENTRIES, KIND_KEYS, URL_SEARCH_PARAMS_ITERATOR_CLASS_ID,
};

/// Node's rendering of `obj` when it is a URLSearchParams, a subclass
/// instance or a URLSearchParams iterator; `None` for any other object.
///
/// # Safety
/// `obj` is a live ordinary object (callers gate on the GC object type).
pub(super) unsafe fn format_url_search_params(
    obj: *const ObjectHeader,
    depth: usize,
) -> Option<String> {
    let class_id = (*obj).class_id;
    if class_id == URL_SEARCH_PARAMS_ITERATOR_CLASS_ID {
        let (kind, pairs) = remaining_pairs(obj as *mut ObjectHeader);
        return Some(format_iterator(kind, &pairs, depth));
    }
    // A native params object is its own list; a subclass instance holds the
    // list in an internal own key, so its own fields stay out of the
    // rendering, as in Node.
    let list_of = |obj: *mut ObjectHeader| {
        if crate::url_hooks::shape_is_url_search_params(obj) {
            Some(obj)
        } else {
            crate::url_hooks::url_search_params_backing_of(crate::value::js_nanbox_pointer(
                obj as i64,
            ))
        }
    };
    list_of(obj as *mut ObjectHeader)?;
    // Node prints `this.constructor.name`, read here through the chain
    // without running an accessor. The lookup can allocate, so the object is
    // reloaded from a root afterwards.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    let name =
        crate::object::property_ops::put_value::inherited_constructor_name(value.get_nanbox_f64())
            .unwrap_or_else(|| "URLSearchParams".to_string());
    let params = list_of(crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as *mut _)?;
    let pairs = crate::url_hooks::try_read_as_search_params(params)?;
    Some(format_params(&name, &pairs))
}

/// `inspect(string)` with a fresh context, as Node's `innerInspect` does.
fn quote(s: &str) -> String {
    inspect_string_value(s, 0)
}

fn format_params(name: &str, pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return format!("{name} {{}}");
    }
    let output: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{} => {}", quote(k), quote(v)))
        .collect();
    // Node sums each entry's `.length` plus a ", " between entries.
    let length: usize = output
        .iter()
        .map(|entry| entry.encode_utf16().count() + 2)
        .sum::<usize>()
        - 2;
    if length > BREAK_LENGTH {
        format!("{name} {{\n  {} }}", output.join(",\n  "))
    } else {
        format!("{name} {{ {} }}", output.join(", "))
    }
}

/// An array of already-rendered items, laid out as `inspect` would at the top
/// level (with `showHidden`'s `[length]` tail, as under `%o`).
fn array_of(items: Vec<String>) -> String {
    let length = items.len();
    let mut parts: Vec<ArrayEntry> = items
        .into_iter()
        .map(|text| ArrayEntry::new(text, false))
        .collect();
    if inspect_show_hidden() {
        parts.push(hidden_length_entry(length));
    }
    array_body(parts, 0, inspect_compact_enabled())
}

fn string_of(value: f64) -> String {
    super::jsvalue_string_content(value).unwrap_or_default()
}

fn format_iterator(kind: i32, pairs: &[(f64, f64)], depth: usize) -> String {
    let items: Vec<String> = pairs
        .iter()
        .map(|&(name, value)| match kind {
            KIND_KEYS => quote(&string_of(name)),
            KIND_ENTRIES if depth + 1 > inspect_depth_limit() => "[Array]".to_string(),
            KIND_ENTRIES => array_of(vec![quote(&string_of(name)), quote(&string_of(value))]),
            _ => quote(&string_of(value)),
        })
        .collect();
    // Node breaks the items when `inspect(items)` (as an array) would.
    let break_lines = array_of(items.clone()).contains('\n');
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
