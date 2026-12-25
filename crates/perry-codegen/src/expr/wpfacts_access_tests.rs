//! `facts_read`: the facts half of a field read's proof, shared by `prove`
//! and the parameter fate. It admits a definite own data birth field of
//! every receiver class as a bare load, and refuses or guards each case the
//! fate relies on: a key that is not a birth data field of a class (an
//! accessor or an inherited key: the facts list only birth data fields), an
//! unknown or too large receiver set, a private key, and every guarded
//! verdict (checked binding, interpreted code, declared or reserved key).

use super::facts_read;
use crate::codegen::{ElisionFacts, FactsClass, FactsField, FactsRecv, FactsRep};

fn field(key: &str, slot: u32) -> FactsField {
    FactsField {
        key: key.into(),
        slot,
        readonly: false,
        kind_mask: 1,
        ta_stable: false,
        ta_kind: None,
        declared: false,
        reserved: false,
        adds_past_hole: false,
        cedes_slot: false,
        fns: vec![],
        classes: vec![],
        nullable: false,
        rep: FactsRep::Boxed,
        rest: false,
    }
}

/// Class 1 has own data fields `x`, `y`; class 2 only `x` (its `y` is an
/// accessor or inherited, so the facts do not list it); classes 3..=7
/// each have `x`.
fn facts() -> ElisionFacts {
    let mut f = ElisionFacts::default();
    let class = |fields| FactsClass {
        absent: Vec::new(),
        display: "C".into(),
        fixed_layout: true,
        fields,
    };
    f.classes
        .insert(1, class(vec![field("x", 0), field("y", 1)]));
    f.classes.insert(2, class(vec![field("x", 0)]));
    for cid in 3..=7 {
        f.classes.insert(cid, class(vec![field("x", 0)]));
    }
    f
}

fn recv(class_ids: &[u32]) -> FactsRecv {
    FactsRecv {
        class_ids: class_ids.to_vec(),
        nullable: false,
        checked: false,
    }
}

#[test]
fn an_own_data_field_of_every_class_is_a_bare_load() {
    let f = facts();
    assert_eq!(facts_read(&f, &recv(&[1]), "y"), Ok(true));
    assert_eq!(facts_read(&f, &recv(&[1, 2, 3, 4]), "x"), Ok(true));
}

#[test]
fn a_key_missing_from_one_class_is_refused() {
    // Accessor or inherited key: not a birth data field of class 2.
    let f = facts();
    assert!(facts_read(&f, &recv(&[2]), "y").is_err());
    assert!(facts_read(&f, &recv(&[1, 2]), "y").is_err());
    assert!(facts_read(&f, &recv(&[1]), "z").is_err());
    // A class the facts do not know at all.
    assert!(facts_read(&f, &recv(&[9]), "x").is_err());
}

#[test]
fn an_unknown_or_large_receiver_set_is_refused() {
    let f = facts();
    assert!(facts_read(&f, &recv(&[]), "x").is_err());
    // Five classes holding `x` at one slot, unguarded: one bare load.
    assert_eq!(facts_read(&f, &recv(&[3, 4, 5, 6, 7]), "x"), Ok(true));
    // Guarded, the site would compare five class ids: refused.
    let mut checked = recv(&[3, 4, 5, 6, 7]);
    checked.checked = true;
    assert!(facts_read(&f, &checked, "x").is_err());
    // Interpreted code is no guard (owner rule 2026-11-29).
    // Five classes that disagree on the slot would need a five-way select.
    let mut g = facts();
    g.classes.get_mut(&7).unwrap().fields[0].slot = 1;
    assert!(facts_read(&g, &recv(&[3, 4, 5, 6, 7]), "x").is_err());
}

#[test]
fn a_private_key_is_refused() {
    let mut f = facts();
    f.classes.get_mut(&1).unwrap().fields.push(field("#p", 2));
    assert!(facts_read(&f, &recv(&[1]), "#p").is_err());
}

#[test]
fn every_guarded_verdict_is_not_bare() {
    let f = facts();
    let mut checked = recv(&[1]);
    checked.checked = true;
    assert_eq!(facts_read(&f, &checked, "x"), Ok(false));

    for (declared, reserved) in [(true, false), (false, true)] {
        let mut g = facts();
        let y = &mut g.classes.get_mut(&1).unwrap().fields[1];
        y.declared = declared;
        y.reserved = reserved;
        assert_eq!(
            facts_read(&g, &recv(&[1]), "y"),
            Ok(false),
            "declared={declared} reserved={reserved}"
        );
        // One guarded class guards the whole read.
        assert_eq!(facts_read(&g, &recv(&[1]), "x"), Ok(true));
    }
}

/// R-WORD-UNSTABLE: a selector arm is a class-id compare and nothing else.
/// No layout word is loaded: a literal family's object (class 0) is told by
/// no arm and reads the default arm's slot, which `selector_order` makes its
/// own.
#[test]
fn a_selector_arm_is_a_class_id_compare_only() {
    use crate::block::{LlBlock, RegCounter};
    use std::rc::Rc;
    let mut blk = LlBlock::new("entry", Rc::new(RegCounter::new()));
    let slot = super::select_arms(&mut blk, "%biased", &[10, 11, 12], &[1, 2, 0], |s| {
        s.to_string()
    });
    let ir = blk.to_ir();
    assert!(!slot.is_empty());
    let count = |op: &str| ir.lines().filter(|l| l.contains(op)).count();
    assert_eq!(count("icmp eq i32"), 2, "{ir}");
    assert_eq!(count("select i1"), 2, "{ir}");
    assert_eq!(count("load i32"), 1, "only the class id is loaded\n{ir}");
    assert_eq!(count(" or i1"), 0, "{ir}");
    assert!(!ir.lines().any(|l| l.trim_end().ends_with(", 12")), "{ir}");
}

/// The word-unstable classes go last, where the default arm is; the classes
/// told by their class id keep their order in front.
#[test]
fn word_unstable_classes_take_the_default_arm() {
    use super::selector_order as order;
    // s2: the late-key literal first of three, three slots.
    assert_eq!(
        order(&[2, 1, 3], &[true, false, false], false),
        Some(vec![1, 2, 0])
    );
    // Already last, and no word-unstable class at all: unchanged.
    assert_eq!(
        order(&[1, 3, 2], &[false, false, true], false),
        Some(vec![0, 1, 2])
    );
    assert_eq!(
        order(&[1, 3, 2], &[false, false, false], false),
        Some(vec![0, 1, 2])
    );
    // Two word-unstable classes at one slot share the default arm.
    assert_eq!(
        order(&[2, 1, 2], &[true, false, true], false),
        Some(vec![1, 0, 2])
    );
    assert_eq!(order(&[4, 4], &[true, true], false), Some(vec![0, 1]));
}

/// Two word-unstable classes at different slots have no selector: nothing
/// constant tells one's objects from the other's.
#[test]
fn two_word_unstable_classes_at_different_slots_are_refused() {
    use super::selector_order as order;
    assert_eq!(order(&[2, 3], &[true, true], false), None);
    assert_eq!(order(&[2, 1, 3], &[true, false, true], false), None);
}

/// The negative control puts the word-unstable class on a tested position.
#[test]
fn the_wordsel_sabotage_takes_the_default_arm_away() {
    use super::selector_order as order;
    assert_eq!(
        order(&[1, 3, 2], &[false, false, true], true),
        Some(vec![2, 0, 1])
    );
    assert_eq!(order(&[2, 3], &[true, true], true), Some(vec![0, 1]));
}
