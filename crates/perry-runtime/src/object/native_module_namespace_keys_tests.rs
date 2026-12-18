//! #17145: a property a program adds to a native namespace is an own
//! enumerable key, and a null-prototype namespace (`os.constants.priority`)
//! prints its members and has no `toString` to convert it with.

use super::*;

fn namespace(module: &str) -> f64 {
    js_create_native_module_namespace(module.as_ptr(), module.len())
}

fn keys_of(value: f64) -> Vec<String> {
    let keys = js_object_keys_value(value);
    let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    (0..crate::array::js_array_length(keys))
        .filter_map(|i| unsafe {
            crate::string::js_string_key_bytes(crate::array::js_array_get(keys, i), &mut buf)
                .map(|b| String::from_utf8_lossy(b).into_owned())
        })
        .collect()
}

#[test]
fn an_added_namespace_property_is_listed_once_after_the_exports() {
    let ns = namespace("path");
    let before = keys_of(ns);
    let obj = crate::value::js_nanbox_get_pointer(ns) as *mut ObjectHeader;
    for name in ["extra", "join", "extra"] {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        js_object_set_field_by_name(obj, key, 1.0);
    }
    let after = keys_of(ns);
    assert_eq!(after[..before.len()], before[..]);
    assert_eq!(after[before.len()..], ["extra".to_string()]);
    // `for…in` re-checks each key with `in` as it visits it.
    let extra = crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        b"extra".as_ptr(),
        5,
    ) as i64);
    assert_eq!(
        js_object_has_property(ns, extra).to_bits(),
        crate::value::JSValue::bool(true).bits()
    );
}

#[test]
fn a_null_prototype_namespace_prints_its_members_and_has_no_string_form() {
    let ns = namespace("os.constants.priority");
    let text = crate::builtins::format_jsvalue(ns, 0);
    assert!(
        text.starts_with("[Object: null prototype] {") && text.contains("PRIORITY_LOW: 19"),
        "{text}"
    );
    assert!(!text.contains("__module__"), "{text}");
    assert!(crate::exception::catch_js_throw(|| crate::value::js_jsvalue_to_string(ns)).is_err());
}
