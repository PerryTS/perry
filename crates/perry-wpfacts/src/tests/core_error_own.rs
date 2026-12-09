//! R-CEOWN: the own properties of the core error (`runtime:Error`, the one
//! token of every error `exception::throw_core` throws) are its fields: the
//! strings and primitives `Model::runtime_error` gives it and each value a
//! runtime producer declares (realm table `CORE_ERROR_OWN`, read from
//! perry-runtime's `CoreError::with_own_string_array` calls). A copy of them
//! (`Object.values(e)`, React's `OwnValues`) reads those, no ⊤ (d_react_ssr
//! 4685:40). Node v26.12.1: a failed require of a `createRequire` throws
//! MODULE_NOT_FOUND with an enumerable own `requireStack`, an Array of
//! strings, and `Object.values(e)` holds that Array.

use super::*;

const FIXTURE: &str = r#"
import { createRequire } from "node:module";
const load = createRequire(process.argv[1]);
try {
  load("./reactssr2-missing-for-error-shape.cjs");
} catch (e: any) {
  for (const v of Object.values(e)) console.log((v as any).at(0));
  console.log(e.requireStack.slice(0));
}
"#;

const STACK: &str = "runtime:Error.requireStack";

fn has(rs: &[String], name: &str) -> bool {
    rs.iter()
        .any(|r| r.ends_with(&format!(":{name}")) || r == name)
}

#[test]
fn the_realm_table_declares_the_require_stack_of_a_failed_require() {
    let rows: Vec<_> = perry_realm_table::CORE_ERROR_OWN
        .iter()
        .map(|r| (r.key, r.value, r.source))
        .collect();
    assert!(
        rows.iter().any(|&(k, v, s)| k == "requireStack"
            && v == perry_realm_table::CoreErrorOwnValue::StringArray
            && s.ends_with("module_require.rs")),
        "{rows:?}"
    );
}

/// Red on the base (the copy of an unmodelled object's own values is ⊤) and
/// under sabotage `ceown` (no declared value: the Array is missing).
#[test]
fn own_values_of_a_core_error_are_its_declared_properties() {
    let pf = facts(FIXTURE);
    let dump = pf.dump_text();
    let v = site(&pf, "at");
    assert!(!v.top, "Object.values(e) element is ⊤:\n{dump}");
    assert!(
        has(&v.receivers, STACK),
        "no requireStack in {:?}:\n{dump}",
        v.receivers
    );
    let s = site(&pf, "slice");
    assert!(
        !s.top && has(&s.receivers, STACK),
        "e.requireStack: {:?} top={}\n{dump}",
        s.receivers,
        s.top
    );
}

#[test]
fn sabotage_drops_the_declared_property() {
    let pf = facts_with(
        FIXTURE,
        FactsConfig {
            sabotage: Some("ceown".into()),
            ..Default::default()
        },
    );
    let v = site(&pf, "at");
    assert!(!has(&v.receivers, STACK), "sabotage kept {:?}", v.receivers);
}
