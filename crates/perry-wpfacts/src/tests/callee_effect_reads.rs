//! Rules R-THIS-CALLABLE and R-EFFECT-READ: solve-work cuts that keep every
//! value set. R-THIS-CALLABLE: the `this` half of a method call acts on a
//! function, ⊤ and the any-native only; a method node's replay for a new
//! call binds the functions of its set (`PERRY_FACTS_SABOTAGE=thiscallable`
//! takes a function for a value the half does nothing with). R-EFFECT-READ:
//! a declared effect's [[Get]] of a key on a node is one read per (node,
//! key, region) (`PERRY_FACTS_SABOTAGE=effectread` shares it across keys).
use super::*;

fn kind<'a>(pf: &'a ProgramFacts, class: &str, key: &str) -> &'a crate::derive::KindFact {
    &field(tmpl(pf, class), key).kind
}

fn holds(k: &crate::derive::KindFact, class: &str) -> bool {
    k.objs.iter().any(|d| d.ends_with(&format!(":{class}")))
}

// Node: prints `7 7 number`.
#[test]
fn a_second_call_through_one_method_node_binds_this() {
    let pf = facts(include_str!(
        "../../../../tests/parity/language/class/callee_this_callable_late_call.ts"
    ));
    for c in ["K1", "K2"] {
        let k = kind(&pf, c, "f");
        assert!(holds(k, "P"), "{c}.f {k:?}\n{}", pf.dump_text());
    }
}

// Node: prints `3 7 0`.
#[test]
fn each_key_read_of_a_set_record_is_its_own() {
    let pf = facts(include_str!(
        "../../../../tests/parity/language/class/effect_read_set_record.ts"
    ));
    let f = kind(&pf, "K", "f");
    assert!(holds(f, "P"), "K.f {f:?}\n{}", pf.dump_text());
}
