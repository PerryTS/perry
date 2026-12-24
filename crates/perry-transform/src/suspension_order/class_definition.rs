//! `class A extends h() { [a()]() {} [await b()]() {} }`: the heritage and the
//! names up to the last suspending one run once, in source order.
//!
//! A class whose definition may run again holds its name registrations twice,
//! for its first evaluation (the shared class) and for the later ones. Only one
//! of the two runs, so a suspension cannot leave from inside them.

use perry_hir::types::LocalId;
use perry_hir::{Expr, Stmt};

use super::spill;

/// The computed name that `step` registers.
fn name_of(step: &mut Expr) -> Option<&mut Expr> {
    match step {
        Expr::RegisterClassComputedMethod { key_expr, .. }
        | Expr::RegisterClassComputedAccessor { key_expr, .. } => Some(key_expr),
        Expr::StaticFieldSet { value, .. } => Some(value),
        _ => None,
    }
}

pub(super) fn settle(
    expr: &mut Expr,
    next_id: &mut LocalId,
    hoisted: &mut Vec<Stmt>,
    suspends: fn(&Expr) -> bool,
    hoist: fn(&mut Expr, &mut LocalId, &mut Vec<Stmt>),
) {
    let Expr::ClassExprFresh {
        evaluated_parent,
        definition_steps,
        shared_first_evaluation,
        ..
    } = expr
    else {
        return;
    };
    let names = definition_steps
        .iter()
        .rposition(suspends)
        .map_or(0, |last| last + 1);
    if let Some(parent) = evaluated_parent {
        if names > 0 || suspends(parent) {
            spill(parent, false, next_id, hoisted, hoist);
        }
    }
    let mut first = match shared_first_evaluation.as_deref_mut() {
        Some(Expr::Sequence(first)) => first.as_mut_slice(),
        _ => &mut [],
    }
    .iter_mut();
    for step in &mut definition_steps[..names] {
        let copy = first.next();
        let Some(name) = name_of(step) else {
            continue;
        };
        spill(name, false, next_id, hoisted, hoist);
        if let Some(copy) = copy {
            *name_of(copy).expect("the first evaluation registers the same names") = name.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_await(expr: &Expr) -> bool {
        matches!(expr, Expr::Await(..))
    }

    fn holds_await(expr: &Expr) -> bool {
        let mut found = is_await(expr);
        perry_hir::walker::walk_expr_children(expr, &mut |child| found |= holds_await(child));
        found
    }

    fn hoist(expr: &mut Expr, next_id: &mut LocalId, hoisted: &mut Vec<Stmt>) {
        super::super::spill_before_suspension(expr, next_id, hoisted, holds_await, hoist);
    }

    fn method(name: &str, key: Expr) -> Expr {
        Expr::RegisterClassComputedMethod {
            class_name: "A".into(),
            key_expr: Box::new(key),
            method_name: name.into(),
            is_static: false,
            param_count: 0,
            has_rest: false,
            definition_order: 0,
        }
    }

    /// `class A extends h() { [h()]() {} [await 1]() {} [h()]() {} }`
    #[test]
    fn both_evaluations_read_the_names_evaluated_once() {
        let call = || Expr::MathRandom;
        let awaited = Expr::Await(Box::new(Expr::Integer(1)), 0);
        let steps = vec![
            method("a", call()),
            method("b", awaited),
            method("c", call()),
        ];
        let mut class = Expr::ClassExprFresh {
            template: "A".into(),
            evaluation_owner: None,
            named_statics: Vec::new(),
            computed_keys: Vec::new(),
            computed_statics: Vec::new(),
            static_init_order: Vec::new(),
            captured_args: Vec::new(),
            shared_first_evaluation: Some(Box::new(Expr::Sequence(steps.clone()))),
            evaluated_parent: Some(Box::new(call())),
            definition_steps: steps,
        };
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut class, &mut next_id, &mut hoisted);
        // The heritage, `a` and the awaited name, in that order.
        assert!(
            matches!(
                hoisted.as_slice(),
                [
                    Stmt::Let {
                        init: Some(Expr::MathRandom),
                        ..
                    },
                    Stmt::Let {
                        init: Some(Expr::MathRandom),
                        ..
                    },
                    Stmt::Let {
                        init: Some(Expr::Await(..)),
                        ..
                    },
                ]
            ),
            "{hoisted:?}"
        );
        let Expr::ClassExprFresh {
            evaluated_parent: Some(parent),
            definition_steps,
            shared_first_evaluation: Some(first),
            ..
        } = &class
        else {
            unreachable!()
        };
        assert!(matches!(**parent, Expr::LocalGet(100)));
        let Expr::Sequence(first) = first.as_ref() else {
            unreachable!()
        };
        for names in [definition_steps, first] {
            let keys: Vec<_> = names
                .iter()
                .map(|step| match step {
                    Expr::RegisterClassComputedMethod { key_expr, .. } => format!("{key_expr:?}"),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(keys, ["LocalGet(101)", "LocalGet(102)", "MathRandom"]);
        }
    }
}
