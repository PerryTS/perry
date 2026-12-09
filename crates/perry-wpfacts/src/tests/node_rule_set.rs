//! A node's rules are a set the node owns (`NodeConstraints`): a rule is
//! found at the position it was first attached at, past the in-place scan
//! as well, a set-aside rule is no member, and the list keeps attach order.
use crate::model::{Cons, NodeConstraints};

#[test]
fn node_rule_set_keeps_attach_order_and_members() {
    let mut rules = NodeConstraints::default();
    let mut order = Vec::new();
    for r in 0..100u32 {
        let rule = Cons::Raise { region: r };
        assert_eq!(rules.find(&rule), None);
        rules.insert(rule, None);
        order.push(rule);
        if r % 3 == 0 {
            // An inert body's rule on a node it does not own: listed, no member.
            let aside = Cons::HandRaise { region: r };
            rules.set_aside(aside, None);
            order.push(aside);
            assert_eq!(rules.find(&aside), None);
            // The same rule as a member stays where it was first attached.
            rules.set_aside(rule, None);
            order.push(rule);
        }
    }
    assert_eq!(rules.iter().copied().collect::<Vec<_>>(), order);
    for r in 0..100u32 {
        let rule = Cons::Raise { region: r };
        let first = order.iter().position(|c| *c == rule).unwrap() as u32;
        assert_eq!(rules.find(&rule), Some(first));
        assert_eq!(rules.find(&Cons::HandRaise { region: r }), None);
    }
    // A set-aside rule is detached and restored in place; the set is unchanged.
    let at = order
        .iter()
        .position(|c| *c == Cons::HandRaise { region: 3 })
        .unwrap();
    rules[at] = Cons::Detached;
    rules[at] = Cons::HandRaise { region: 3 };
    assert_eq!(rules.iter().copied().collect::<Vec<_>>(), order);
    assert_eq!(rules.find(&Cons::HandRaise { region: 3 }), None);
}
