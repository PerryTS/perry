use super::super::{validate_effects, RealmEffect, RealmFormatArgs};
use super::tests::load_one;

#[test]
fn util_format_requires_a_single_rest_position() {
    let file = "valid-util-format.json";
    let text = include_str!("../tests/host_surface/valid-util-format.json");
    for rest in [0, 1, 255] {
        let input = text.replace(r#"{"rest": 0}"#, &format!(r#"{{"rest": {rest}}}"#));
        let manifest = load_one((file, &input)).unwrap();
        let effects = &manifest[0].objects[0].members[0].effects;
        assert_eq!(
            effects[0],
            RealmEffect::UtilFormat(RealmFormatArgs::Rest(rest))
        );
        // A runtime declaration may format too (console.log, R-HELD F1).
        assert!(validate_effects(file, effects, &|_| true).is_ok());
    }
    for invalid in [
        r#"{}"#,
        r#"{"arg": 0}"#,
        r#"{"rest": 0, "extra": 1}"#,
        r#"{"rest": -1}"#,
        r#"{"rest": 256}"#,
        r#"{"rest": "1"}"#,
        r#"{"rest": 0.5}"#,
        "[0]",
    ] {
        let input = text.replace(r#"{"rest": 0}"#, invalid);
        assert!(load_one((file, &input)).is_err(), "{invalid}");
    }
}
