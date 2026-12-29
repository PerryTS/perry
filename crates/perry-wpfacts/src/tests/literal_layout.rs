//! R-DEL-HOLE rests on the compiler's layout of the literal
//! (`perry_hir::literal_layout_key`): a delete keeps the slots of a literal
//! that has one, whatever its keys are called, and of no other literal.
use super::*;

fn slot_after_delete(key: &str, cfg: FactsConfig) -> Option<u32> {
    let pf = facts_with(
        &format!(
            "const T: any = {{ A: 1, {key}: 7, C: 3 }};
             delete T[{key:?}]; console.log(T.A, T.C);",
        ),
        cfg,
    );
    let t = pf
        .templates
        .iter()
        .find(|t| t.kind == "litclass" && t.birth_keys.len() == 3)
        .unwrap_or_else(|| panic!("no literal template\n{}", pf.dump_text()));
    let c = t
        .fields
        .iter()
        .find(|f| f.key == "C")
        .expect("the row of C");
    c.slot.filter(|_| t.prefix_stable)
}

#[test]
fn a_key_called_constructor_is_an_ordinary_key_of_the_layout() {
    for key in ["B", "constructor", "toString"] {
        assert_eq!(
            slot_after_delete(key, FactsConfig::default()),
            Some(2),
            "{key}"
        );
    }
}

#[test]
fn a_literal_without_a_layout_keeps_no_slot_over_a_delete() {
    let long = "k".repeat(perry_hir::ATOM_MAX_BYTES + 1);
    assert_eq!(slot_after_delete(&long, FactsConfig::default()), None);
    let edge = "k".repeat(perry_hir::ATOM_MAX_BYTES);
    assert_eq!(slot_after_delete(&edge, FactsConfig::default()), Some(2));
}

#[test]
fn sabotage_litlayout_claims_the_slot_of_a_literal_without_a_layout() {
    let long = "k".repeat(perry_hir::ATOM_MAX_BYTES + 1);
    let cfg = FactsConfig {
        sabotage: Some("litlayout".into()),
        ..Default::default()
    };
    assert_eq!(slot_after_delete(&long, cfg), Some(2));
}
