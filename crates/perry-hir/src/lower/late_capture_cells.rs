//! A class in a function that reads a binding declared after it.
//!
//! ```js
//! function f(n) { class C { get() { return a; } } const a = [n]; return new C().get(); }
//! ```
//!
//! A class evaluation keeps the values of the outer bindings its members read.
//! Here it runs while `a` has no value yet, so the class has to hold the
//! binding itself, as a closure does. The binding becomes the one-element cell
//! [`super::shared_mutable_capture`] gives a capture that is written, and the
//! cell exists from the start of the block that declares it:
//!
//! ```js
//! let a = []; class C { get() { return a[0]; } } a[0] = [n];
//! ```
//!
//! Each run of the block makes its own cell, so every evaluation of the class
//! reads the binding of its own run. An empty cell is the dead zone (ECMA-262
//! 9.1.1.1.6): a read or a write that can run before the declaration, which is
//! one in a class member or in a closure made before it, tests the length and
//! throws the ReferenceError. References outside nested functions that stand
//! before the declaration were lowered to the throw already
//! ([`super::dead_zone`]).

use std::collections::{HashMap, HashSet};

use crate::ir::*;
use crate::tdz_check;
use crate::types::LocalId;
use crate::walker::walk_expr_children_mut;

use super::loop_head_cells::{Part, each_part_mut};

/// The bindings a cell is made for ahead of their declaration, and the name
/// the ReferenceError of a read in the dead zone reports. A binding without a
/// dead zone has no name here.
pub(super) type DeadNames = HashMap<LocalId, String>;

/// Declare each binding of `late` at the start of the block that declares it.
/// Its own declaration stays in place; [`guard`] turns it into the store.
/// Returns the names of those that have a dead zone, and calls `inserted` with
/// each index at which a statement was put into `body` itself.
pub(super) fn declare_early(
    body: &mut Vec<Stmt>,
    late: &HashSet<LocalId>,
    inserted: &mut dyn FnMut(usize),
) -> DeadNames {
    let mut pass = Early {
        late,
        names: HashMap::new(),
        plain: HashSet::new(),
    };
    pass.list(body, inserted);
    let Early {
        mut names, plain, ..
    } = pass;
    names.retain(|id, _| !plain.contains(id));
    names
}

struct Early<'a> {
    late: &'a HashSet<LocalId>,
    names: DeadNames,
    /// Bindings that read `undefined` before their declaration.
    plain: HashSet<LocalId>,
}

impl Early<'_> {
    fn list(&mut self, stmts: &mut Vec<Stmt>, inserted: &mut dyn FnMut(usize)) {
        for s in stmts.iter_mut() {
            self.parts(s);
        }
        self.declare(stmts, inserted, |_| true);
        self.release(stmts);
    }

    /// Declare early in `stmts` what those of them that `of` accepts declare.
    fn declare(
        &mut self,
        stmts: &mut Vec<Stmt>,
        inserted: &mut dyn FnMut(usize),
        of: impl Fn(&Stmt) -> bool,
    ) {
        let mut declared = Vec::new();
        for s in stmts.iter().filter(|s| of(s)) {
            self.declared_by(s, &mut declared);
        }
        for cell in declared {
            let Stmt::Let { id, name, .. } = &cell else {
                continue;
            };
            let id = *id;
            if self.names.insert(id, name.clone()).is_some() {
                continue;
            }
            let at = stmts.iter().position(|s| mentions(s, id)).unwrap_or(0);
            stmts.insert(at, cell);
            inserted(at);
        }
    }

    fn parts(&mut self, s: &mut Stmt) {
        // The cases share the block the `switch` opens: what they declare is
        // declared in front of it.
        if let Stmt::Switch {
            discriminant,
            cases,
            ..
        } = s
        {
            self.expr(discriminant);
            for case in cases {
                if let Some(test) = &mut case.test {
                    self.expr(test);
                }
                for s in case.body.iter_mut() {
                    self.parts(s);
                }
                // A `switch` in this one opens a block of its own.
                self.declare(&mut case.body, &mut |_| {}, |s| {
                    !matches!(s, Stmt::Let { .. })
                });
                self.release(&mut case.body);
            }
            return;
        }
        each_part_mut(s, &mut |part| match part {
            Part::List(list) => self.list(list, &mut |_| {}),
            Part::Expr(e) => self.expr(e),
        });
    }

    /// Take the bindings out of the boxes `stmts` allocates.
    fn release(&mut self, stmts: &mut Vec<Stmt>) {
        stmts.retain_mut(|s| {
            let (ids, plain) = match s {
                Stmt::PreallocateBoxes(ids) => (ids, true),
                Stmt::PreallocateTdzBoxes(ids) => (ids, false),
                _ => return true,
            };
            let before = ids.len();
            ids.retain(|id| {
                let late = self.late.contains(id);
                if late && plain {
                    self.plain.insert(*id);
                }
                !late
            });
            before == 0 || !ids.is_empty()
        });
    }

    /// The early declarations of what `stmt` declares in its own list. The
    /// cases of a `switch` share one block, which starts at the `switch`.
    fn declared_by(&self, stmt: &Stmt, out: &mut Vec<Stmt>) {
        match stmt {
            Stmt::Let {
                id,
                name,
                ty,
                byte_offset,
                lexical,
                ..
            } if self.late.contains(id) => out.push(Stmt::Let {
                id: *id,
                name: name.clone(),
                ty: ty.clone(),
                mutable: false,
                init: None,
                byte_offset: *byte_offset,
                lexical: *lexical,
            }),
            Stmt::Labeled { body, .. } => self.declared_by(body, out),
            Stmt::Switch { cases, .. } => {
                for s in cases.iter().flat_map(|case| &case.body) {
                    if matches!(s, Stmt::Let { .. }) {
                        self.declared_by(s, out);
                    }
                }
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if let Expr::Closure {
            body,
            mutable_captures,
            ..
        } = e
        {
            // The slot holds the cell and is never written again.
            mutable_captures.retain(|id| !self.late.contains(id));
            self.list(body, &mut |_| {});
        }
        walk_expr_children_mut(e, &mut |child| self.expr(child));
    }
}

/// Does `stmt` name the binding `id`, nested functions included?
fn mentions(stmt: &Stmt, id: LocalId) -> bool {
    if let Stmt::Let { id: declared, .. } = stmt {
        if *declared == id {
            return true;
        }
    }
    if let Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) = stmt {
        return ids.contains(&id);
    }
    let mut refs = Vec::new();
    crate::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut HashSet::new());
    refs.contains(&id)
}

/// Finish what [`declare_early`] began, once every use of the bindings goes
/// through its cell: each declaration becomes the store into the cell, and a
/// use that can run before it tests for the dead zone. `late` are the bindings
/// declared early in `stmts`; `names` also has the ones a class member holds.
pub(super) fn guard(stmts: &mut [Stmt], late: &HashSet<LocalId>, names: &DeadNames) {
    let mut pass = Guard {
        late,
        names,
        early: HashSet::new(),
        live: HashSet::new(),
    };
    pass.list(stmts);
}

/// [`guard`] for a field initializer or a computed key.
pub(super) fn guard_expr(e: &mut Expr, names: &DeadNames) {
    let mut pass = Guard {
        late: &HashSet::new(),
        names,
        early: HashSet::new(),
        live: HashSet::new(),
    };
    pass.expr(e);
}

struct Guard<'a> {
    late: &'a HashSet<LocalId>,
    names: &'a DeadNames,
    /// Bindings whose early declaration was passed.
    early: HashSet<LocalId>,
    /// Bindings whose declaration has run at this point.
    live: HashSet<LocalId>,
}

impl Guard<'_> {
    fn list(&mut self, stmts: &mut [Stmt]) {
        let mut ended = Vec::new();
        for s in stmts {
            each_part_mut(s, &mut |part| match part {
                Part::List(list) => self.list(list),
                Part::Expr(e) => self.expr(e),
            });
            let Stmt::Let { id, init, .. } = s else {
                continue;
            };
            if !self.late.contains(id) {
                continue;
            }
            let id = *id;
            let Some(Expr::Array(held, _)) = init else {
                continue;
            };
            if self.early.insert(id) {
                if self.names.contains_key(&id) {
                    held.clear();
                }
                continue;
            }
            let value = held.pop().unwrap_or(Expr::Undefined);
            *s = Stmt::Expr(Expr::IndexSet {
                object: Box::new(Expr::LocalGet(id)),
                index: Box::new(Expr::Integer(0)),
                value: Box::new(value),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            });
            self.live.insert(id);
            ended.push(id);
        }
        // Another case of the same `switch` can run without this one.
        for id in ended {
            self.live.remove(&id);
        }
    }

    /// The name of the cell `object[index]` reads or writes, when that can
    /// happen in its dead zone.
    fn dead(&self, object: &Expr, index: &Expr) -> Option<(LocalId, &str)> {
        let (Expr::LocalGet(id), Expr::Integer(0)) = (object, index) else {
            return None;
        };
        if self.live.contains(id) {
            return None;
        }
        self.names.get(id).map(|name| (*id, name.as_str()))
    }

    fn expr(&mut self, e: &mut Expr) {
        if let Expr::Closure { body, .. } = e {
            self.list(body);
        }
        if is_capture_refresh(e) {
            // The program does not read the class here: before its
            // declaration there is nothing to refresh.
            return;
        }
        if let Expr::ClassIsFirstEvaluation { value, .. } = e {
            // Nor here: a class in its dead zone is not the first evaluation,
            // and what runs then reads it and throws.
            let dead = match value.as_ref() {
                Expr::IndexGet { object, index, .. } => self.dead(object, index),
                _ => None,
            };
            if let Some((id, _)) = dead {
                let read = std::mem::replace(value.as_mut(), Expr::Undefined);
                **value = Expr::Conditional {
                    byte_offset: 0,
                    condition: Box::new(has_no_value(id, self.late.is_empty())),
                    then_expr: Box::new(Expr::Undefined),
                    else_expr: Box::new(read),
                };
                return;
            }
        }
        walk_expr_children_mut(e, &mut |child| self.expr(child));
        let (check, id) = match &*e {
            Expr::IndexGet { object, index, .. }
            | Expr::IndexUpdate { object, index, .. }
            | Expr::IndexSet { object, index, .. } => match self.dead(object, index) {
                Some((id, name)) => (check(id, name, self.late.is_empty()), id),
                None => return,
            },
            _ => return,
        };
        if let Expr::IndexSet { value, .. } = e {
            // PutValue tests the binding after the right-hand side ran.
            if always_checks(value, id) {
                return;
            }
            if let Expr::LocalGet(_) = value.as_ref() {
                // That binding can be in its dead zone too, and is read first.
                let read = value.as_ref().clone();
                let access = std::mem::replace(e, Expr::Undefined);
                *e = Expr::Sequence(vec![read, check, access]);
                return;
            }
            if !is_plain(value) {
                let v = std::mem::replace(value.as_mut(), Expr::Undefined);
                **value = Expr::IndexGet {
                    object: Box::new(Expr::Array(vec![v, check], None)),
                    index: Box::new(Expr::Integer(0)),
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                };
                return;
            }
        }
        let access = std::mem::replace(e, Expr::Undefined);
        *e = Expr::Sequence(vec![check, access]);
    }
}

/// Is `e` what `guard_shared_first_capture_snapshot` makes?
pub(super) fn is_capture_refresh(e: &Expr) -> bool {
    matches!(e, Expr::Conditional { condition, then_expr, .. }
        if matches!(**condition, Expr::ClassIsFirstEvaluation { .. })
            && matches!(**then_expr, Expr::RegisterClassCaptures { .. }))
}

/// Throws while the cell `id` is empty.
fn check(id: LocalId, name: &str, held: bool) -> Expr {
    Expr::Conditional {
        byte_offset: 0,
        condition: Box::new(has_no_value(id, held)),
        then_expr: Box::new(tdz_check::throw(name, 0)),
        else_expr: Box::new(Expr::Undefined),
    }
}

/// Is the binding of the cell `id` in its dead zone?
///
/// A class member finds no cell at all (`held`) when its class is used before
/// it was evaluated. What the member reads is in its dead zone then, too.
fn has_no_value(id: LocalId, held: bool) -> Expr {
    if !held {
        return is_empty_cell(id);
    }
    Expr::Logical {
        op: LogicalOp::Or,
        left: Box::new(Expr::Compare {
            op: CompareOp::Eq,
            left: Box::new(Expr::LocalGet(id)),
            right: Box::new(Expr::Undefined),
            byte_offset: 0,
        }),
        right: Box::new(is_empty_cell(id)),
        byte_offset: 0,
    }
}

fn is_empty_cell(id: LocalId) -> Expr {
    Expr::Compare {
        op: CompareOp::Eq,
        left: Box::new(Expr::PropertyGet {
            object: Box::new(Expr::LocalGet(id)),
            property: "length".to_string(),
            byte_offset: 0,
            byte_end: 0,
        }),
        right: Box::new(Expr::Integer(0)),
        byte_offset: 0,
    }
}

/// Does evaluating `e` always read the binding `id` first, with its check?
fn always_checks(e: &Expr, id: LocalId) -> bool {
    match e {
        Expr::Binary { .. } => crate::walker::any_expr_child(e, |child| always_checks(child, id)),
        Expr::Sequence(items) => match items.first() {
            Some(Expr::Conditional { condition, .. }) => {
                let condition = match condition.as_ref() {
                    Expr::Logical { right, .. } => right,
                    _ => condition,
                };
                matches!(condition.as_ref(), Expr::Compare { left, .. }
                    if matches!(left.as_ref(), Expr::PropertyGet { object, .. }
                        if matches!(object.as_ref(), Expr::LocalGet(read) if *read == id)))
            }
            _ => false,
        },
        _ => false,
    }
}

/// A value whose evaluation nothing can observe.
fn is_plain(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Undefined
            | Expr::Null
            | Expr::Bool(_)
            | Expr::Integer(_)
            | Expr::Number(_)
            | Expr::String(_)
            | Expr::Closure { .. }
    )
}
