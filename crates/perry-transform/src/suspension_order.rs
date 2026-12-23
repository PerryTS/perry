//! Keep operands in source order around a suspension.
//!
//! The await and yield passes move a suspending operand to a statement before
//! the expression, ahead of any operand still inside it. The operands to its
//! left run first (`f(a(), await b())` calls `a` before `b`), so they move to
//! temps ahead of it.

use perry_hir::types::{LocalId, Type};
use perry_hir::{ArrayElement, CallArg, Expr, Stmt};

/// One operand: a value, or a spread whose iteration is part of evaluating it.
struct Operand<'a> {
    expr: &'a mut Expr,
    spread: bool,
}

fn values<'a>(exprs: impl IntoIterator<Item = &'a mut Expr>) -> Vec<Operand<'a>> {
    exprs
        .into_iter()
        .map(|expr| Operand {
            expr,
            spread: false,
        })
        .collect()
}

/// A callee or receiver whose evaluation runs code, which happens before the
/// arguments. Any other one is a reference: it stays in place, where codegen
/// reads what it names (a function, a module, a local).
fn runs_code(expr: &Expr) -> bool {
    match expr {
        Expr::Call { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::CallSpread { callee, .. } => !perry_hir::tdz_check::is_dead_zone_callee(callee),
        Expr::New { .. }
        | Expr::NewDynamic { .. }
        | Expr::NewDynamicSpread { .. }
        | Expr::NativeMethodCall { .. }
        | Expr::StaticMethodCall { .. }
        | Expr::SuperMethodCall { .. }
        | Expr::SuperMethodCallSpread { .. }
        | Expr::ObjectSuperMethodCall { .. }
        | Expr::Await(..)
        | Expr::Yield { .. } => true,
        Expr::PropertyGet { object, .. } => runs_code(object),
        Expr::IndexGet { object, index, .. } => runs_code(object) || runs_code(index),
        Expr::Logical { left, right, .. }
        | Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. } => runs_code(left) || runs_code(right),
        Expr::Unary { operand, .. }
        | Expr::StringCoerce(operand)
        | Expr::TemplateStringCoerce(operand) => runs_code(operand),
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => runs_code(condition) || runs_code(then_expr) || runs_code(else_expr),
        Expr::Sequence(parts) | Expr::Array(parts, _) => parts.iter().any(runs_code),
        Expr::Object(props) => props.iter().any(|(_, value)| runs_code(value)),
        Expr::ArraySpread(_) => true,
        _ => false,
    }
}

/// The parts of a call's callee that run code ahead of its arguments. A method
/// call keeps its member access, whose object is the `this` of the call.
fn callee_operands(callee: &mut Expr) -> Vec<Operand<'_>> {
    if !runs_code(callee) {
        return Vec::new();
    }
    match callee {
        Expr::PropertyGet { object, .. } => values([object.as_mut()]),
        Expr::IndexGet { object, index, .. } => values([object.as_mut(), index.as_mut()]),
        callee => values([callee]),
    }
}

fn call_args(args: &mut [CallArg]) -> impl Iterator<Item = Operand<'_>> {
    args.iter_mut().map(|arg| {
        let spread = matches!(arg, CallArg::Spread(_));
        let (CallArg::Expr(expr) | CallArg::Spread(expr)) = arg;
        Operand { expr, spread }
    })
}

/// The parts of a callee, a receiver and an assignment target.
mod references;
pub(crate) use references::scan_module;

/// The operands whose values an expression consumes, in evaluation order.
/// Assignment targets are references, not values.
fn operands(expr: &mut Expr) -> Vec<Operand<'_>> {
    match expr {
        // The first argument of a dead-zone check names the binding whose slot
        // it tests, after the value: it is no read.
        check if perry_hir::tdz_check::checked_binding(check).is_some() => Vec::new(),
        Expr::Call { callee, args, .. }
        | Expr::RegionCall { callee, args }
        | Expr::NewDynamic { callee, args, .. } => {
            let mut all = callee_operands(callee);
            all.extend(values(args));
            all
        }
        Expr::CallSpread { callee, args, .. } | Expr::NewDynamicSpread { callee, args, .. } => {
            let mut all = callee_operands(callee);
            all.extend(call_args(args));
            all
        }
        Expr::NativeMethodCall { object, args, .. } => {
            let mut all = match object {
                Some(object) if runs_code(object) => values([object.as_mut()]),
                _ => Vec::new(),
            };
            all.extend(values(args));
            all
        }
        Expr::New { args, .. }
        | Expr::StaticMethodCall { args, .. }
        | Expr::SuperMethodCall { args, .. }
        | Expr::ObjectSuperMethodCall { args, .. }
        | Expr::SuperCall(args, _)
        | Expr::Array(args, _)
        | Expr::DateNew(args)
        | Expr::DateUtc(args)
        | Expr::MathMin(args)
        | Expr::MathMax(args)
        | Expr::MathHypot(args)
        | Expr::PathJoin(args) => values(args),
        Expr::SuperMethodCallSpread { args, .. } | Expr::SuperCallSpread(args) => {
            call_args(args).collect()
        }
        Expr::ArraySpread(items) => items
            .iter_mut()
            .filter_map(|item| {
                let spread = matches!(item, ArrayElement::Spread(_));
                match item {
                    ArrayElement::Expr(expr) | ArrayElement::Spread(expr) => {
                        Some(Operand { expr, spread })
                    }
                    ArrayElement::Hole => None,
                }
            })
            .collect(),
        Expr::ObjectAssign { target, sources } => {
            values(std::iter::once(target.as_mut()).chain(sources))
        }
        Expr::Object(props) => values(props.iter_mut().map(|(_, value)| value)),
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            values([left.as_mut(), right.as_mut()])
        }
        _ => Vec::new(),
    }
}

/// Evaluating it later gives the same value and is not observable. A literal
/// of such values stays too: a native call may need its written form.
fn is_fixed(expr: &Expr) -> bool {
    match expr {
        Expr::Object(props) => return props.iter().all(|(_, value)| is_fixed(value)),
        Expr::Array(items, _) => return items.iter().all(is_fixed),
        _ => {}
    }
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
    references::Hoist {
        next_id,
        hoisted,
        suspends,
        full: hoist,
    }
    .settle(expr);
    let mut operands = operands(expr);
    let Some(last) = operands.iter().rposition(|operand| suspends(operand.expr)) else {
        return;
    };
    for Operand { expr, spread } in &mut operands[..last] {
        let first_temp = *next_id;
        hoist(expr, next_id, hoisted);
        // A temp of the hoist itself is already written once, in order.
        let settled = matches!(expr, Expr::LocalGet(id) if *id >= first_temp);
        // A spread is iterated here, and one of a constant can throw.
        if !*spread && (settled || is_fixed(expr)) {
            continue;
        }
        let mut value = std::mem::replace(*expr, Expr::Undefined);
        if *spread {
            value = Expr::ArraySpread(vec![ArrayElement::Spread(value)]);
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
            init: Some(value),
        });
        **expr = Expr::LocalGet(id);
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

    /// A spread is iterated where it stands, so its values are copied.
    #[test]
    fn a_spread_before_the_suspension_is_iterated_first() {
        let awaited = Expr::Await(Box::new(Expr::Integer(1)), 0);
        let mut spread_call = Expr::CallSpread {
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![
                CallArg::Spread(Expr::LocalGet(3)),
                CallArg::Expr(call(2)),
                CallArg::Expr(awaited),
            ],
            type_args: Vec::new(),
            byte_offset: 0,
            byte_end: 0,
            callee_text: None,
        };
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut spread_call, &mut next_id, &mut hoisted);
        let [Stmt::Let {
            id: 100,
            init: Some(Expr::ArraySpread(copy)),
            ..
        }, Stmt::Let {
            id: 101,
            init: Some(Expr::Call { .. }),
            ..
        }] = hoisted.as_slice()
        else {
            panic!("{hoisted:?}");
        };
        assert!(matches!(
            copy.as_slice(),
            [ArrayElement::Spread(Expr::LocalGet(3))]
        ));
        let Expr::CallSpread { args, .. } = &spread_call else {
            unreachable!()
        };
        assert!(
            matches!(
                args.as_slice(),
                [
                    CallArg::Spread(Expr::LocalGet(100)),
                    CallArg::Expr(Expr::LocalGet(101)),
                    CallArg::Expr(Expr::Await(..)),
                ]
            ),
            "{args:?}"
        );
    }

    /// `Math.max(a(), await 1)` and other calls the runtime implements.
    #[test]
    fn a_native_calls_operands_move_and_fixed_literals_stay() {
        let mut native = Expr::MathMax(vec![
            Expr::Object(vec![("k".to_string(), Expr::Integer(1))]),
            call(1),
            Expr::Await(Box::new(Expr::Integer(1)), 0),
        ]);
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut native, &mut next_id, &mut hoisted);
        assert_eq!(hoisted.len(), 1, "{hoisted:?}");
        let Expr::MathMax(args) = &native else {
            unreachable!()
        };
        assert!(
            matches!(
                args.as_slice(),
                [Expr::Object(_), Expr::LocalGet(100), Expr::Await(..)]
            ),
            "{args:?}"
        );
    }

    /// `f(1)(...null, a(), await 1)`: the callee runs first, and the spread of
    /// a constant is iterated, so it throws, before `a`.
    #[test]
    fn a_computed_callee_and_a_constant_spread_run_first() {
        let mut spread_call = Expr::CallSpread {
            callee: Box::new(call(1)),
            args: vec![
                CallArg::Spread(Expr::Null),
                CallArg::Expr(call(2)),
                CallArg::Expr(Expr::Await(Box::new(Expr::Integer(1)), 0)),
            ],
            type_args: Vec::new(),
            byte_offset: 0,
            byte_end: 0,
            callee_text: None,
        };
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut spread_call, &mut next_id, &mut hoisted);
        assert!(
            matches!(
                hoisted.as_slice(),
                [
                    Stmt::Let {
                        init: Some(Expr::Call { .. }),
                        ..
                    },
                    Stmt::Let {
                        init: Some(Expr::ArraySpread(_)),
                        ..
                    },
                    Stmt::Let {
                        init: Some(Expr::Call { .. }),
                        ..
                    },
                ]
            ),
            "{hoisted:?}"
        );
    }

    /// `f(1).m(a(), await 1)` keeps the member access, so `m` gets its `this`;
    /// `o.m(a(), await 1)` keeps the whole callee.
    #[test]
    fn a_method_receiver_that_runs_code_moves_alone() {
        for (receiver, moved) in [(call(1), 2), (Expr::LocalGet(3), 1)] {
            let mut method_call = call(1);
            let Expr::Call { callee, args, .. } = &mut method_call else {
                unreachable!()
            };
            **callee = Expr::PropertyGet {
                object: Box::new(receiver),
                property: "m".to_string(),
                byte_offset: 0,
                byte_end: 0,
            };
            *args = vec![call(2), Expr::Await(Box::new(Expr::Integer(1)), 0)];
            let (mut next_id, mut hoisted) = (100, Vec::new());
            hoist(&mut method_call, &mut next_id, &mut hoisted);
            assert_eq!(hoisted.len(), moved, "{hoisted:?}");
            let Expr::Call { callee, .. } = &method_call else {
                unreachable!()
            };
            assert!(matches!(callee.as_ref(), Expr::PropertyGet { object, .. }
                if matches!(object.as_ref(), Expr::LocalGet(_))));
        }
    }

    /// `super.m(a(), await 1)`: the home object, key and receiver stay.
    #[test]
    fn a_super_calls_arguments_move() {
        let mut call_super = Expr::ObjectSuperMethodCall {
            home: Box::new(Expr::LocalGet(1)),
            key: Box::new(Expr::String("m".to_string())),
            receiver: Box::new(Expr::This),
            args: vec![call(1), Expr::Await(Box::new(Expr::Integer(1)), 0)],
            byte_offset: 0,
        };
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut call_super, &mut next_id, &mut hoisted);
        assert_eq!(hoisted.len(), 1, "{hoisted:?}");
        let Expr::ObjectSuperMethodCall { home, args, .. } = &call_super else {
            unreachable!()
        };
        assert!(matches!(home.as_ref(), Expr::LocalGet(1)));
        assert!(matches!(
            args.as_slice(),
            [Expr::LocalGet(100), Expr::Await(..)]
        ));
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
