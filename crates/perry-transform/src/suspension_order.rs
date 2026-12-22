//! Keep operands in source order around a suspension.
//!
//! The await and yield passes move a suspending operand to a statement before
//! the expression, ahead of any operand still inside it. The operands to its
//! left run first (`f(a(), await b())` calls `a` before `b`), so they move to
//! temps ahead of it.

use perry_hir::types::{LocalId, Type};
use perry_hir::{Expr, Stmt};

/// The operands whose values an expression consumes, in evaluation order.
/// Callees, receivers and assignment targets are references, not values.
fn operands(expr: &mut Expr) -> Vec<&mut Expr> {
    match expr {
        // The first argument of a dead-zone check names the binding whose slot
        // it tests, after the value: it is no read.
        check if perry_hir::tdz_check::checked_binding(check).is_some() => Vec::new(),
        Expr::Call { args, .. }
        | Expr::RegionCall { args, .. }
        | Expr::New { args, .. }
        | Expr::NewDynamic { args, .. } => args.iter_mut().collect(),
        Expr::Array(items, _) => items.iter_mut().collect(),
        Expr::Object(props) => props.iter_mut().map(|(_, value)| value).collect(),
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            vec![left.as_mut(), right.as_mut()]
        }
        _ => Vec::new(),
    }
}

/// Evaluating it later gives the same value and is not observable.
fn is_fixed(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Undefined
            | Expr::Null
            | Expr::Bool(_)
            | Expr::Number(_)
            | Expr::Integer(_)
            | Expr::BigInt(_)
            | Expr::String(_)
            | Expr::WtfString(_)
            | Expr::EnumMember { .. }
            | Expr::FuncRef(_)
            | Expr::ClassRef(_)
            | Expr::Closure { .. }
            | Expr::This
    )
}

/// Move every operand that precedes the last suspending one into a temp.
/// `hoist` is the pass's own full expression hoist.
pub(crate) fn spill_before_suspension(
    expr: &mut Expr,
    next_id: &mut LocalId,
    hoisted: &mut Vec<Stmt>,
    suspends: fn(&Expr) -> bool,
    hoist: fn(&mut Expr, &mut LocalId, &mut Vec<Stmt>),
) {
    let mut operands = operands(expr);
    let Some(last) = operands.iter().rposition(|operand| suspends(operand)) else {
        return;
    };
    for operand in &mut operands[..last] {
        let first_temp = *next_id;
        hoist(operand, next_id, hoisted);
        // A temp of the hoist itself is already written once, in order.
        let settled = matches!(operand, Expr::LocalGet(id) if *id >= first_temp);
        if settled || is_fixed(operand) {
            continue;
        }
        let id = *next_id;
        *next_id += 1;
        hoisted.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id,
            name: format!("__operand_{id}"),
            ty: Type::Any,
            mutable: false,
            init: Some(std::mem::replace(*operand, Expr::LocalGet(id))),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_await(expr: &Expr) -> bool {
        matches!(expr, Expr::Await(..))
    }

    fn hoist(expr: &mut Expr, next_id: &mut LocalId, hoisted: &mut Vec<Stmt>) {
        spill_before_suspension(expr, next_id, hoisted, is_await, hoist);
    }

    fn call(id: u32) -> Expr {
        Expr::Call {
            callee: Box::new(Expr::FuncRef(id)),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            byte_end: 0,
            callee_text: None,
        }
    }

    #[test]
    fn only_operands_before_the_suspension_move() {
        let awaited = Expr::Await(Box::new(Expr::Integer(1)), 0);
        let mut array = Expr::Array(
            vec![
                call(1),
                Expr::Integer(2),
                Expr::LocalGet(3),
                awaited,
                call(4),
            ],
            Default::default(),
        );
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut array, &mut next_id, &mut hoisted);
        assert!(
            matches!(
                hoisted.as_slice(),
                [
                    Stmt::Let {
                        id: 100,
                        init: Some(Expr::Call { .. }),
                        ..
                    },
                    Stmt::Let {
                        id: 101,
                        init: Some(Expr::LocalGet(3)),
                        ..
                    },
                ]
            ),
            "{hoisted:?}"
        );
        let Expr::Array(items, _) = &array else {
            unreachable!()
        };
        assert!(
            matches!(
                items.as_slice(),
                [
                    Expr::LocalGet(100),
                    Expr::Integer(2),
                    Expr::LocalGet(101),
                    Expr::Await(..),
                    Expr::Call { .. },
                ]
            ),
            "{items:?}"
        );
    }

    #[test]
    fn operands_without_a_suspension_stay() {
        let mut array = Expr::Array(vec![call(1), call(2)], Default::default());
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut array, &mut next_id, &mut hoisted);
        assert!(hoisted.is_empty() && next_id == 100);
    }

    /// `x = await 1` before `let x`: the check still tests `x` itself.
    #[test]
    fn a_dead_zone_check_keeps_its_binding() {
        let awaited = Expr::Await(Box::new(Expr::Integer(1)), 0);
        let mut check = perry_hir::tdz_check::check_then(3, "x", awaited, 0);
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut check, &mut next_id, &mut hoisted);
        assert!(hoisted.is_empty(), "{hoisted:?}");
        assert_eq!(perry_hir::tdz_check::checked_binding(&check), Some(3));
    }
}
