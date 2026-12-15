//! A page object held by a `--target web-runtime` program (`JS_HANDLE_TAG`) in
//! `JSON.stringify`. Only the page can read it, so the page serializes it.

use super::{js_json_parse, TAG_UNDEFINED};
use crate::value::{JS_HANDLE_TAG, TAG_MASK};
use std::sync::OnceLock;

/// The page's `JSON.stringify(value, null, indent)`.
type PageJson = fn(f64, &str) -> Option<String>;

static PAGE_JSON: OnceLock<PageJson> = OnceLock::new();

#[cfg_attr(not(all(target_os = "wasi", target_env = "p1")), allow(dead_code))]
pub(crate) fn install(json: PageJson) {
    let _ = PAGE_JSON.set(json);
}

/// Constant `false` where no page exists, so native walks pay nothing for it.
#[inline(always)]
pub(super) fn is_page(bits: u64) -> bool {
    cfg!(any(test, all(target_os = "wasi", target_env = "p1"))) && bits & TAG_MASK == JS_HANDLE_TAG
}

/// A page value with no JSON text, such as a function: an object member is left out.
pub(super) fn is_omitted(bits: u64) -> bool {
    is_page(bits)
        && PAGE_JSON
            .get()
            .is_some_and(|json| json(f64::from_bits(bits), "").is_none())
}

/// Append the JSON of a page value whose line sits `depth` indents deep.
#[cold]
pub(super) fn write(buf: &mut String, value: f64, indent: &str, depth: usize) {
    let text = PAGE_JSON.get().and_then(|json| json(value, indent));
    // JSON escapes a newline inside a string, so each one here starts a line.
    match text {
        Some(text) if depth > 0 && !indent.is_empty() => {
            buf.push_str(&text.replace('\n', &format!("\n{}", indent.repeat(depth))));
        }
        Some(text) => buf.push_str(&text),
        None => buf.push_str("null"),
    }
}

/// The program's copy of a page value, which a replacer can walk.
#[cold]
pub(super) unsafe fn copy(value: f64) -> f64 {
    let Some(json) = PAGE_JSON.get() else {
        return value;
    };
    let Some(text) = json(value, "") else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    let text = crate::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(js_json_parse(text).bits())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::array::{js_array_alloc, js_array_push_f64};
    use crate::json::js_json_stringify_full;
    use crate::value::{js_nanbox_pointer, TAG_NULL};

    const OBJECT: f64 = f64::from_bits(JS_HANDLE_TAG | 1);
    const FUNCTION: f64 = f64::from_bits(JS_HANDLE_TAG | 2);

    fn page_json(value: f64, indent: &str) -> Option<String> {
        match (value.to_bits() == OBJECT.to_bits(), indent) {
            (false, _) => None,
            (true, "") => Some(r#"{"x":7}"#.into()),
            (true, _) => Some(format!("{{\n{indent}\"x\": 7\n}}")),
        }
    }

    fn object(members: &[(&str, f64)]) -> f64 {
        let object = crate::object::js_object_alloc(0, members.len() as u32);
        for (name, value) in members {
            let key = crate::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            crate::object::js_object_set_field_by_name(object, key, *value);
        }
        js_nanbox_pointer(object as i64)
    }

    fn array(items: &[f64]) -> f64 {
        let array = items.iter().fold(js_array_alloc(0), |array, item| {
            js_array_push_f64(array, *item)
        });
        js_nanbox_pointer(array as i64)
    }

    fn json(value: f64, spacer: f64) -> Option<String> {
        let null = f64::from_bits(TAG_NULL);
        let bits = unsafe { js_json_stringify_full(value, null, spacer) } as u64;
        let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
        let (data, len) =
            crate::string::str_bytes_from_jsvalue(f64::from_bits(bits), &mut scratch)?;
        let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
        Some(String::from_utf8(bytes.to_vec()).unwrap())
    }

    #[test]
    fn every_walk_takes_a_page_value_from_the_page() {
        install(page_json);
        crate::gc::gc_suppress();
        let compact = |value| json(value, f64::from_bits(TAG_NULL));
        assert_eq!(compact(OBJECT).unwrap(), r#"{"x":7}"#);
        assert_eq!(compact(FUNCTION), None);
        assert_eq!(
            compact(array(&[1.0, OBJECT, FUNCTION])).unwrap(),
            r#"[1,{"x":7},null]"#
        );
        let member = || object(&[("a", 1.0), ("h", OBJECT), ("f", FUNCTION)]);
        assert_eq!(compact(member()).unwrap(), r#"{"a":1,"h":{"x":7}}"#);
        // The first element is the template the other two are written from.
        let plain = || object(&[("a", 1.0), ("h", 2.0), ("f", 3.0)]);
        assert_eq!(
            compact(array(&[plain(), member(), member()])).unwrap(),
            r#"[{"a":1,"h":2,"f":3},{"a":1,"h":{"x":7}},{"a":1,"h":{"x":7}}]"#
        );
        assert_eq!(
            json(member(), 1.0).unwrap(),
            "{\n \"a\": 1,\n \"h\": {\n  \"x\": 7\n }\n}"
        );
        crate::gc::gc_unsuppress();
    }
}
