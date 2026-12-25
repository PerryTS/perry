//! The types of a loop's bindings when the loop keeps its question.
//!
//! The bindings carry the element type of the `Map` / `Set` annotation. In
//! the collection's arm that is as good as any annotation; the iterator's arm
//! brings any value. Most uses of a typed local ask the value first, so their
//! type is a hint. The uses named by [`trusted`] do not: a store to an
//! element, a call of the local, a Date method. In a loop that keeps its
//! question [`untrust_items`] takes those types off the bindings and off each
//! local that got its type from one (`const y = x`, `x ?? [1]`, `x[0]`), and
//! turns the Date nodes on such a local back into the calls they are. A
//! proven loop has no such arm and keeps its types.
use super::{each_list, QUESTION, RUNTIME};
use crate::folded_call::{folded_call, Receiver};
use crate::ir::{Expr, Module, Stmt};
use crate::types::{LocalId, Type};
use crate::walker::walk_expr_children_mut;
use std::collections::{BTreeMap, BTreeSet};

/// Returns the number of locals that lost their type.
pub fn untrust_items(module: &mut Module) -> usize {
    // What each local is bound or set to may bring: a local's value, or a
    // part of it. `foreign` stands for the iterator's item.
    let mut questions = BTreeSet::new();
    let (mut typed, mut losing) = (BTreeSet::new(), BTreeSet::new());
    let mut dates: BTreeMap<LocalId, String> = BTreeMap::new();
    each_list(module, &mut |list| {
        each_let(list, &mut |id, name, ty, init| {
            if init.as_ref().is_some_and(is_question) {
                questions.insert(id);
            }
            if !plain(ty) {
                typed.insert(id);
            }
            if trusted(ty) {
                losing.insert(id);
            }
            if names_date(ty) {
                dates.insert(id, name.to_string());
            }
        })
    });
    if questions.is_empty() {
        return 0;
    }
    let mut brings: BTreeMap<LocalId, BTreeSet<LocalId>> = BTreeMap::new();
    let mut from: Vec<LocalId> = Vec::new();
    each_list(module, &mut |list| {
        each_let(list, &mut |id, _, _, init| {
            let Some(init) = init else { return };
            if let Expr::Compare { left, .. } = &*init {
                if matches!(left.as_ref(), Expr::LocalGet(it) if questions.contains(it)) {
                    from.push(id);
                }
            }
            if typed.contains(&id) {
                sources(init, &mut |of| {
                    brings.entry(of).or_default().insert(id);
                });
            }
        });
        for s in list.iter_mut() {
            own_exprs(s, &mut |e| {
                each_set(e, &mut |id, value| {
                    if typed.contains(&id) {
                        sources(value, &mut |of| {
                            brings.entry(of).or_default().insert(id);
                        });
                    }
                })
            });
        }
    });
    let mut items = BTreeSet::new();
    while let Some(of) = from.pop() {
        for &id in brings.get(&of).into_iter().flatten() {
            if items.insert(id) {
                from.push(id);
            }
        }
    }
    items.retain(|id| losing.contains(id));
    dates.retain(|id, _| items.contains(id));
    if items.is_empty() {
        return 0;
    }
    each_list(module, &mut |list| {
        each_let(list, &mut |id, _, ty, _| {
            if items.contains(&id) {
                *ty = Type::Any;
            }
        });
        if !dates.is_empty() {
            for s in list.iter_mut() {
                own_exprs(s, &mut |e| unfold_dates(e, &dates));
            }
        }
    });
    items.len()
}

/// Does codegen use a local of this type without asking its value?
fn trusted(ty: &Type) -> bool {
    match ty {
        Type::Array(_) | Type::Tuple(_) | Type::Function(_) => true,
        Type::Generic { base, .. } => base == "Array" || base == "ReadonlyArray",
        Type::Union(of) => of.iter().any(trusted),
        _ => names_date(ty),
    }
}

/// A type that says nothing about a part of the value.
fn plain(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Any
            | Type::Unknown
            | Type::Never
            | Type::Void
            | Type::Null
            | Type::Boolean
            | Type::Number
            | Type::Int32
            | Type::BigInt
            | Type::String
            | Type::StringLiteral(_)
            | Type::Symbol
    )
}

fn names_date(ty: &Type) -> bool {
    match ty {
        Type::Named(name) => name == "Date",
        Type::Union(of) => of.iter().any(names_date),
        _ => false,
    }
}

fn is_question(e: &Expr) -> bool {
    matches!(e, Expr::NativeMethodCall { module, method, .. }
        if module == RUNTIME && method == QUESTION)
}

/// Each declaration `list` makes itself, a `for` head's included.
fn each_let(list: &mut [Stmt], f: &mut impl FnMut(LocalId, &str, &mut Type, &mut Option<Expr>)) {
    for s in list {
        let mut s = s;
        while let Stmt::Labeled { body, .. } = s {
            s = body;
        }
        if let Stmt::For {
            init: Some(head), ..
        } = s
        {
            s = head;
        }
        if let Stmt::Let {
            id, name, ty, init, ..
        } = s
        {
            f(*id, name, ty, init);
        }
    }
}

/// The expressions of `s` that are in no statement list inside it.
fn own_exprs(s: &mut Stmt, f: &mut impl FnMut(&mut Expr)) {
    match s {
        Stmt::Let { init: Some(e), .. }
        | Stmt::Expr(e)
        | Stmt::Throw(e)
        | Stmt::Return(Some(e), _)
        | Stmt::If { condition: e, .. }
        | Stmt::While { condition: e, .. }
        | Stmt::DoWhile { condition: e, .. } => f(e),
        Stmt::For {
            init,
            condition,
            update,
            ..
        } => {
            if let Some(head) = init {
                own_exprs(head, f);
            }
            condition.iter_mut().chain(update).for_each(f);
        }
        Stmt::Labeled { body, .. } => own_exprs(body, f),
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            f(discriminant);
            cases.iter_mut().filter_map(|c| c.test.as_mut()).for_each(f);
        }
        _ => {}
    }
}

/// Each assignment to a local in `e`. A closure's body is a list of its own.
fn each_set(e: &mut Expr, f: &mut impl FnMut(LocalId, &mut Expr)) {
    if let Expr::LocalSet(id, value) = e {
        f(*id, value);
    }
    walk_expr_children_mut(e, &mut |c| each_set(c, f));
}

/// The locals whose type may have given `e` its type. A value `e` makes
/// itself (a literal, `new`, an operator's result) has its own.
fn sources(e: &mut Expr, f: &mut impl FnMut(LocalId)) {
    match e {
        Expr::LocalGet(id) => f(*id),
        Expr::Closure { .. }
        | Expr::Array(..)
        | Expr::ArraySpread(..)
        | Expr::Object(..)
        | Expr::New { .. }
        | Expr::Binary { .. }
        | Expr::Compare { .. }
        | Expr::Unary { .. } => {}
        _ => walk_expr_children_mut(e, &mut |c| sources(c, f)),
    }
}

/// `Expr::DateGetTime(x)` and its like are `x.getTime()` for a local of
/// `dates`.
fn unfold_dates(e: &mut Expr, dates: &BTreeMap<LocalId, String>) {
    let date = |of: &Expr| match of {
        Expr::LocalGet(id) => dates.get(id),
        _ => None,
    };
    let call = match &*e {
        // One node for `toUTCString` and its old name `toGMTString`.
        Expr::DateToUTCString(of) => {
            date(of).map(|name| ((**of).clone(), name, "toUTCString", Vec::new()))
        }
        node => folded_call(node).and_then(|call| match call.receiver {
            Receiver::Expr(of) => date(of).map(|name| {
                let args = call.args.into_iter().cloned().collect();
                (of.clone(), name, call.method, args)
            }),
            Receiver::Local(_) => None,
        }),
    };
    if let Some((of, name, method, args)) = call {
        *e = Expr::Call {
            callee: Box::new(Expr::PropertyGet {
                object: Box::new(of),
                property: method.to_string(),
                byte_offset: 0,
                byte_end: 0,
            }),
            args,
            type_args: Vec::new(),
            byte_offset: 0,
            byte_end: 0,
            callee_text: Some(format!("{name}.{method}").into()),
        };
    }
    walk_expr_children_mut(e, &mut |c| unfold_dates(c, dates));
}
