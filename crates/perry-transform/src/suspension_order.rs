//! Keep operands in source order around a suspension.
//!
//! The await and yield passes move a suspending operand to a statement before
//! the expression, ahead of any operand still inside it. The operands to its
//! left run first (`f(a(), await b())` calls `a` before `b`), so they move to
//! temps ahead of it.

use perry_hir::types::{LocalId, Type};
use perry_hir::{ArrayElement, CallArg, Expr, Stmt};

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
        Expr::ScopedTemp { value, body, .. } => runs_code(value) || runs_code(body),
        _ => false,
    }
}

/// Receives an operand, and whether it is a spread, whose iteration is part of
/// evaluating it.
type Visit<'v> = dyn FnMut(&mut Expr, bool) + 'v;

/// The parts of a call's callee that run code ahead of its arguments. A method
/// call keeps its member access, whose object is the `this` of the call.
fn callee_operands(callee: &mut Expr, visit: &mut Visit) {
    if !runs_code(callee) {
        return;
    }
    match callee {
        Expr::PropertyGet { object, .. } => visit(object, false),
        Expr::IndexGet { object, index, .. } => {
            visit(object, false);
            visit(index, false);
        }
        callee => visit(callee, false),
    }
}

fn call_args(args: &mut [CallArg], visit: &mut Visit) {
    for arg in args {
        let spread = matches!(arg, CallArg::Spread(_));
        let (CallArg::Expr(expr) | CallArg::Spread(expr)) = arg;
        visit(expr, spread);
    }
}

/// The heritage and the computed names of a class.
mod class_definition;

/// The parts of a callee, a receiver and an assignment target.
mod references;
pub use references::{ImportedName, assigned_exports, set_imported_names};
pub(crate) use references::{is_check_of_object, scan_module};

/// Visit the operands of `expr` in evaluation order.
///
/// Every child of an expression is an operand, in the order of the HIR walker,
/// whose match over `Expr` is exhaustive: a call the runtime implements needs
/// no entry here. The arms before the last are the exceptions: a callee or a
/// reference, a spread, and a child that may not run or runs in another order.
fn for_each_operand(expr: &mut Expr, visit: &mut Visit) {
    match expr {
        // The first argument of a dead-zone check names the binding whose slot
        // it tests, after the value: it is no read.
        check if perry_hir::tdz_check::checked_binding(check).is_some() => {}
        Expr::Call { callee, args, .. }
        | Expr::RegionCall { callee, args }
        | Expr::NewDynamic { callee, args, .. } => {
            callee_operands(callee, visit);
            args.iter_mut().for_each(|arg| visit(arg, false));
        }
        Expr::CallSpread { callee, args, .. } | Expr::NewDynamicSpread { callee, args, .. } => {
            callee_operands(callee, visit);
            call_args(args, visit);
        }
        Expr::NativeMethodCall { object, args, .. } => {
            if let Some(object) = object.as_mut().filter(|object| runs_code(object)) {
                visit(object, false);
            }
            args.iter_mut().for_each(|arg| visit(arg, false));
        }
        Expr::ObjectSuperMethodCall { key, args, .. } => {
            visit(key, false);
            args.iter_mut().for_each(|arg| visit(arg, false));
        }
        Expr::SuperMethodCallSpread { args, .. } | Expr::SuperCallSpread(args) => {
            call_args(args, visit)
        }
        Expr::ArraySpread(items) => {
            for item in items {
                match item {
                    ArrayElement::Expr(expr) => visit(expr, false),
                    ArrayElement::Spread(expr) => visit(expr, true),
                    ArrayElement::Hole => {}
                }
            }
        }
        // `references` has moved the parts of these.
        Expr::PutValueSet { .. }
        | Expr::PropertySet { .. }
        | Expr::IndexSet { .. }
        | Expr::IndexGet { .. }
        | Expr::In { .. } => {}
        // The hoist lifts these before it gets here when a later part suspends,
        // or a later part belongs to a binding or a class the first one makes.
        Expr::Conditional { .. }
        | Expr::Logical { .. }
        | Expr::Sequence(_)
        | Expr::ScopedTemp { .. }
        | Expr::WithGet { .. }
        | Expr::ClassExprFresh { .. }
        | Expr::LiteralChunks(_)
        | Expr::LiteralSlotInit { .. } => {}
        // The walker visits the pattern first.
        Expr::StringMatch { string, regex } | Expr::StringMatchAll { string, regex } => {
            visit(string, false);
            visit(regex, false);
        }
        _ => perry_hir::walker::walk_expr_children_mut(expr, &mut |child| visit(child, false)),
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

/// A temp whose scope suspends becomes a statement ahead of the expression:
/// its value runs first and is still there when the body goes on. `hoist` is
/// the pass's own statement hoist.
pub(crate) fn lift_scoped_temp(
    expr: &mut Expr,
    next_id: &mut LocalId,
    hoisted: &mut Vec<Stmt>,
    suspends: fn(&Expr) -> bool,
    hoist: fn(Stmt, &mut LocalId, &mut Vec<Stmt>) -> Stmt,
) -> bool {
    if !matches!(expr, Expr::ScopedTemp { .. }) || !suspends(expr) {
        return false;
    }
    let Expr::ScopedTemp { id, value, body } = std::mem::replace(expr, Expr::Undefined) else {
        unreachable!()
    };
    references::bind_temp(id, &value);
    let declaration = Stmt::Let {
        lexical: false,
        byte_offset: 0, /*HPOS*/
        id,
        name: format!("__optional_base_{id}"),
        ty: Type::Any,
        mutable: false,
        init: Some(*value),
    };
    let declaration = hoist(declaration, next_id, hoisted);
    hoisted.push(declaration);
    *expr = *body;
    true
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
    class_definition::settle(expr, next_id, hoisted, suspends, hoist);
    let (mut count, mut last) = (0, 0);
    for_each_operand(expr, &mut |operand, _| {
        if suspends(operand) {
            last = count;
        }
        count += 1;
    });
    let mut index = 0;
    for_each_operand(expr, &mut |operand, spread| {
        if index < last {
            spill(operand, spread, next_id, hoisted, hoist);
        }
        index += 1;
    });
}

/// Evaluate one operand here, into a temp that takes its place.
fn spill(
    expr: &mut Expr,
    spread: bool,
    next_id: &mut LocalId,
    hoisted: &mut Vec<Stmt>,
    hoist: fn(&mut Expr, &mut LocalId, &mut Vec<Stmt>),
) {
    let first_temp = *next_id;
    hoist(expr, next_id, hoisted);
    // A temp of the hoist itself is already written once, in order.
    let settled = matches!(expr, Expr::LocalGet(id) if *id >= first_temp);
    // A spread is iterated here, and one of a constant can throw.
    if !spread && (settled || is_fixed(expr)) {
        return;
    }
    let mut value = std::mem::replace(expr, Expr::Undefined);
    if spread {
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
    *expr = Expr::LocalGet(id);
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
        let [
            Stmt::Let {
                id: 100,
                init: Some(Expr::ArraySpread(copy)),
                ..
            },
            Stmt::Let {
                id: 101,
                init: Some(Expr::Call { .. }),
                ..
            },
        ] = hoisted.as_slice()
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

    /// Calls with no entry of their own: every child is an operand.
    #[test]
    fn any_native_calls_operands_move_in_source_order() {
        let (a, b) = (|| Box::new(call(1)), || Box::new(call(2)));
        let awaited = || Box::new(Expr::Await(Box::new(Expr::Integer(1)), 0));
        let calls = [
            Expr::ArrayIndexOf {
                array: a(),
                value: b(),
                from_index: Some(awaited()),
            },
            Expr::JsonStringifyFull(a(), b(), awaited()),
            Expr::MapSet {
                map: a(),
                key: b(),
                value: awaited(),
            },
            Expr::ObjectDefineProperty(a(), b(), awaited()),
        ];
        for mut native in calls {
            let text = format!("{native:?}");
            let (mut next_id, mut hoisted) = (100, Vec::new());
            hoist(&mut native, &mut next_id, &mut hoisted);
            let ran: Vec<_> = hoisted
                .iter()
                .map(|stmt| match stmt {
                    Stmt::Let {
                        init: Some(Expr::Call { callee, .. }),
                        ..
                    } => format!("{callee:?}"),
                    other => panic!("{other:?}"),
                })
                .collect();
            assert_eq!(ran, ["FuncRef(1)", "FuncRef(2)"], "{text}");
        }
        // The walker visits the pattern first; the string runs first.
        let mut matched = Expr::StringMatch {
            string: a(),
            regex: awaited(),
        };
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut matched, &mut next_id, &mut hoisted);
        assert_eq!(hoisted.len(), 1, "{hoisted:?}");
    }

    /// The branches of a conditional run only when it takes them.
    #[test]
    fn a_child_that_may_not_run_stays() {
        let mut conditional = Expr::Conditional {
            byte_offset: 0,
            condition: Box::new(Expr::Await(Box::new(Expr::Integer(1)), 0)),
            then_expr: Box::new(call(1)),
            else_expr: Box::new(call(2)),
        };
        let (mut next_id, mut hoisted) = (100, Vec::new());
        hoist(&mut conditional, &mut next_id, &mut hoisted);
        assert!(hoisted.is_empty(), "{hoisted:?}");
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
            // Beside the moved values, the null check of the receiver.
            assert_eq!(hoisted.len(), moved + 1, "{hoisted:?}");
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
