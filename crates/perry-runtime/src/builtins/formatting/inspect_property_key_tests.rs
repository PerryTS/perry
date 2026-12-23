use super::format_inspect_property_key;

#[test]
fn keeps_node_style_ascii_identifiers_bare() {
    assert_eq!(format_inspect_property_key("alpha_2"), "alpha_2");
    assert_eq!(format_inspect_property_key("_header"), "_header");
    assert_eq!(format_inspect_property_key("__proto__"), "['__proto__']");
}

#[test]
fn quotes_non_identifier_property_names() {
    assert_eq!(
        format_inspect_property_key("Transfer-Encoding"),
        "'Transfer-Encoding'"
    );
    assert_eq!(format_inspect_property_key("1"), "'1'");
    assert_eq!(format_inspect_property_key("$value"), "'$value'");
    assert_eq!(format_inspect_property_key("x'y"), "\"x'y\"");
    assert_eq!(format_inspect_property_key("line\nbreak"), "'line\\nbreak'");
}

#[test]
fn a_double_quoted_key_escapes_control_characters() {
    // Node 26.12.1: `util.inspect({ ["a'\x01"]: 1 })` is `{ "a'\x01": 1 }`.
    assert_eq!(format_inspect_property_key("a'\u{1}"), "\"a'\\x01\"");
    assert_eq!(
        format_inspect_property_key("'\u{8}\u{c}\u{7f}\u{9f}\u{a0}"),
        "\"'\\b\\f\\x7F\\x9F\u{a0}\""
    );
    assert_eq!(format_inspect_property_key("'\u{1b}[31m"), "\"'\\x1B[31m\"");
}

#[test]
fn a_key_with_both_quotes_takes_backticks() {
    // Node 26.12.1: `util.inspect({ ["a'\"b"]: 1 })` is ``{ `a'"b`: 1 }``.
    assert_eq!(format_inspect_property_key("a'\"b"), "`a'\"b`");
}
