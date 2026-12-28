//! Lowering, analysis and codegen must agree on optimization switches.
//! Each caller decides whether to cache a read for the process.

/// Only the exact values `0`, `off` and `false` disable a default-on switch.
pub fn switch_on(name: &str) -> bool {
    enabled_value(std::env::var(name).as_deref().ok())
}

pub fn enabled_value(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "off" | "false"))
}

pub fn array_method_tiers() -> bool {
    switch_on("PERRY_ARRAY_METHOD_TIERS")
}

pub fn push_method_tiers() -> bool {
    switch_on("PERRY_PUSH_METHOD_TIERS")
}

pub const UNBOXED_CLASS_FIELDS: &str = "PERRY_UNBOXED_CLASS_FIELDS";

pub fn unboxed_class_fields() -> bool {
    switch_on(UNBOXED_CLASS_FIELDS)
}

pub fn array_method_sites() -> bool {
    switch_on("PERRY_FACTS_ARRAY_METHOD_SITES")
}

pub fn canonical_numbers() -> bool {
    switch_on("PERRY_FACTS_CANONICAL_NUMBERS")
}

pub fn held_lengths() -> bool {
    switch_on("PERRY_FACTS_HELD_LENGTHS")
}

pub fn key_sign() -> bool {
    switch_on("PERRY_FACTS_KEY_SIGN")
}

pub fn named_lengths() -> bool {
    switch_on("PERRY_FACTS_NAMED_LENGTHS")
}

pub fn quiet_sites() -> bool {
    switch_on("PERRY_FACTS_QUIET_SITES")
}

pub fn typed_array_sites() -> bool {
    switch_on("PERRY_FACTS_TYPED_ARRAY_SITES")
}

pub fn wide_keys() -> bool {
    switch_on("PERRY_FACTS_WIDE_KEYS")
}

#[test]
fn only_explicit_lowercase_opt_outs_disable_a_fact() {
    for value in ["0", "off", "false"] {
        assert!(!enabled_value(Some(value)), "{value}");
    }
    assert!(enabled_value(None));
    for value in ["", "1", "False", "OFF", "no", " 0", "sabotage"] {
        assert!(enabled_value(Some(value)), "{value}");
    }
}
