//! Rule R-THIS-CALLABLE: a solve-work cut that keeps every value set. The
//! `this` half of a method call acts on a function, ⊤ and the any-native
//! only; a method node's replay for a new call binds the functions of its
//! set (`PERRY_FACTS_SABOTAGE=thiscallable` takes a function for a value the
//! half does nothing with).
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
