//! The types of the bindings of a `for...of` over a typed `Map` or `Set`.
//!
//! The annotation of the collection types them (`lower::collection_items`).
//! The loop also runs over a value that iterates otherwise, whose iterator
//! brings any value. Most uses of a typed local ask the value first, so their
//! type is a hint. The uses named by [`trusted`] do not: a store to an element,
//! a call of the local, a Date method. [`untrust_items`] takes those types off
//! the bindings and off each local that got its type from one (`const y = x`,
//! `x ?? [1]`, `x[0]`), and turns the Date nodes on such a local back into the
//! calls they are.
use crate::analysis::collect_local_refs_stmt;
use crate::folded_call::{Receiver, folded_call};
use crate::ir::{Expr, Module, Stmt};
use crate::iterator_record::{runtime, walk_stmt};
use crate::statement_lists::each_list;
use crate::types::{LocalId, Type};
use crate::walker::{stmt_any_expr, walk_expr_children, walk_expr_children_mut};
use std::collections::{BTreeMap, BTreeSet};

/// The name of the local that holds the item of a loop with such bindings
/// starts with this.
pub(crate) const VALUE: &str = "__collection_value_";

/// Runs once the type aliases are resolved: an alias may name a trusted type.
pub fn untrust_items(module: &mut Module) {
    // The locals that pass an item on: a typed one, and a temporary of the
    // lowering, such as those of a head that takes the item apart.
    let mut passing = BTreeSet::new();
    let (mut losing, mut reached) = (BTreeSet::new(), BTreeSet::new());
    let mut dates: BTreeMap<LocalId, String> = BTreeMap::new();
    each_list(module, &mut |list| {
        each_let(list, &mut |id, name, ty, _| {
            if name.starts_with(VALUE) {
                reached.insert(id);
            }
            if !plain(ty) || name.starts_with("__") {
                passing.insert(id);
            }
            if trusted(ty) {
                losing.insert(id);
            }
            if names_date(ty) {
                dates.insert(id, name.to_string());
            }
        })
    });
    if reached.is_empty() {
        return;
    }
    // What each local is bound or set to may bring: a local's value, or a
    // part of it.
    let mut brings: BTreeMap<LocalId, BTreeSet<LocalId>> = BTreeMap::new();
    each_list(module, &mut |list| {
        each_let(list, &mut |id, _, _, init| {
            let Some(init) = init else { return };
            if passing.contains(&id) {
                sources(init, &mut |of| {
                    brings.entry(of).or_default().insert(id);
                });
            }
        });
        for s in list.iter_mut() {
            own_exprs(s, &mut |e| {
                each_set(e, &mut |id, value| {
                    if passing.contains(&id) {
                        sources(value, &mut |of| {
                            brings.entry(of).or_default().insert(id);
                        });
                    }
                })
            });
        }
    });
    let mut from: Vec<LocalId> = reached.iter().copied().collect();
    while let Some(of) = from.pop() {
        for &id in brings.get(&of).into_iter().flatten() {
            if reached.insert(id) {
                from.push(id);
            }
        }
    }
    reached.retain(|id| losing.contains(id));
    dates.retain(|id, _| reached.contains(id));
    each_list(module, &mut |list| {
        each_let(list, &mut |id, _, ty, _| {
            if reached.contains(&id) {
                *ty = Type::Any;
            }
        });
        if !dates.is_empty() {
            for s in list.iter_mut() {
                own_exprs(s, &mut |e| unfold_dates(e, &dates));
            }
        }
    });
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

/// Each declaration `list` makes itself, a `for` head's included.
pub(crate) fn each_let(
    list: &mut [Stmt],
    f: &mut impl FnMut(LocalId, &str, &mut Type, &mut Option<Expr>),
) {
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

/// The runtime method that [`mark_reads`] wraps a read in.
pub const READ: &str = "collectionItemRead";

/// What a read takes from the item of a loop over entries.
#[derive(Clone, Copy)]
pub enum ItemPart {
    Key,
    Value,
    Length,
}

/// The local and the part that `e` reads, when it is `x[0]`, `x[1]` or
/// `x.length`.
pub fn read_of(e: &Expr) -> Option<(LocalId, ItemPart)> {
    let (object, part) = match e {
        Expr::IndexGet { object, index, .. } => match index.as_ref() {
            Expr::Integer(0) => (object, ItemPart::Key),
            Expr::Integer(1) => (object, ItemPart::Value),
            _ => return None,
        },
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => (object, ItemPart::Length),
        _ => return None,
    };
    match object.as_ref() {
        Expr::LocalGet(id) => Some((*id, part)),
        _ => None,
    }
}

/// Mark each read of the item of a loop over a typed collection that is only
/// read by [`read_of`]: codegen answers such a read from the entry and makes no
/// pair. The mark keeps the read apart from every lowering that knows an
/// element read by its form.
pub fn mark_reads(module: &mut Module) {
    let mut items = BTreeSet::new();
    each_list(module, &mut |list| {
        each_let(list, &mut |id, name, _, init| {
            let copies = matches!(init, Some(Expr::LocalGet(of)) if items.contains(of));
            if name.starts_with(VALUE) || copies {
                items.insert(id);
            }
        });
        for at in 1..list.len() {
            let (head, rest) = list.split_at_mut(at);
            let Stmt::Let {
                id,
                mutable: false,
                init: Some(Expr::LocalGet(_)),
                ..
            } = &head[at - 1]
            else {
                continue;
            };
            if !items.contains(id) {
                continue;
            }
            let mut reads = 0;
            for s in rest.iter_mut() {
                walk_stmt(s, &mut |e| each_read(e, *id, &mut |_| reads += 1));
            }
            if reads == 0 || reads != uses(rest, *id) {
                continue;
            }
            for s in rest {
                walk_stmt(s, &mut |e| {
                    each_read(e, *id, &mut |read| {
                        let of = std::mem::replace(read, Expr::Undefined);
                        *read = runtime(READ, vec![of], 0);
                    })
                });
            }
        }
    });
}

/// Whether `stmts` reads `item`, and by marked reads alone.
pub fn only_read(stmts: &[Stmt], item: LocalId) -> bool {
    fn marked(e: &Expr, item: LocalId) -> usize {
        let mut reads = 0;
        if let Expr::NativeMethodCall { method, args, .. } = e
            && method == READ
            && matches!(read_of(&args[0]), Some((id, _)) if id == item)
        {
            reads += 1;
        }
        walk_expr_children(e, &mut |c| reads += marked(c, item));
        reads
    }
    let mut reads = 0;
    for s in stmts {
        stmt_any_expr(s, &mut |e| {
            reads += marked(e, item);
            false
        });
    }
    reads > 0 && reads == uses(stmts, item)
}

fn uses(stmts: &[Stmt], item: LocalId) -> usize {
    let mut refs = Vec::new();
    let mut visited = Default::default();
    for s in stmts {
        collect_local_refs_stmt(s, &mut refs, &mut visited);
    }
    refs.iter().filter(|id| **id == item).count()
}

/// Hand `f` each read of `item` in `e`, a closure's body aside. A read that is
/// more than a value is left out: a callee (its receiver is `item`) and the
/// operand of `delete`.
fn each_read(e: &mut Expr, item: LocalId, f: &mut impl FnMut(&mut Expr)) {
    let reads = |e: &Expr| matches!(read_of(e), Some((id, _)) if id == item);
    match &*e {
        Expr::Closure { .. } => return,
        Expr::Call { callee, .. }
        | Expr::CallSpread { callee, .. }
        | Expr::RegionCall { callee, .. }
        | Expr::JsCallValue { callee, .. }
        | Expr::Delete(callee)
            if reads(callee) =>
        {
            return;
        }
        _ => {}
    }
    if reads(e) {
        return f(e);
    }
    walk_expr_children_mut(e, &mut |c| each_read(c, item, f));
}
