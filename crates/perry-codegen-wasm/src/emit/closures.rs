//! Closure collection: `collect_closures_from_stmts` / `collect_closures_from_expr`.

use perry_hir::ir::*;
use perry_hir::types::{FuncId, LocalId};
use perry_hir::walker::{stmt_any_expr, walk_expr_children};

/// Where a closure's `this` comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ClosureThis {
    /// No own `this`: `Expr::This` reads local 0.
    None,
    /// An arrow's lexical `this`, passed after the other captures.
    Captured,
    /// A function expression's call receiver, read from `closure_this` on entry.
    Receiver,
}

pub(super) fn closure_this(captures_this: bool, is_arrow: bool, body: &[Stmt]) -> ClosureThis {
    if captures_this {
        ClosureThis::Captured
    } else if !is_arrow && body.iter().any(|s| stmt_any_expr(s, &mut reads_this)) {
        ClosureThis::Receiver
    } else {
        ClosureThis::None
    }
}

/// `expr` reads its function's own `this`; a nested closure does only by capturing it.
pub(super) fn reads_this(expr: &Expr) -> bool {
    match expr {
        Expr::This => true,
        Expr::Closure { captures_this, .. } => *captures_this,
        _ => {
            let mut found = false;
            walk_expr_children(expr, &mut |child| found = found || reads_this(child));
            found
        }
    }
}

/// A compiled function declaration that reads its own `this` takes the receiver of the
/// call on entry, as a `ClosureThis::Receiver` closure does. An async one runs as JS.
pub(super) fn function_receives_this(f: &Function) -> bool {
    !f.is_async && f.body.iter().any(|s| stmt_any_expr(s, &mut reads_this))
}

/// A collected closure: its id, params, body, captures, mutable captures, where its
/// `this` comes from, whether it is an arrow (which shares its enclosing
/// method's `this` and `super`), and its `is_async` / `is_generator` flags.
pub(super) type CollectedClosure = (
    FuncId,
    Vec<Param>,
    Vec<Stmt>,
    Vec<LocalId>,
    Vec<LocalId>,
    ClosureThis,
    bool,
    (bool, bool),
);

/// Recursively collect all Expr::Closure nodes from statements
pub(super) fn collect_closures_from_stmts(stmts: &[Stmt], out: &mut Vec<CollectedClosure>) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { init, .. } => {
                if let Some(e) = init {
                    collect_closures_from_expr(e, out);
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) => collect_closures_from_expr(e, out),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    collect_closures_from_expr(e, out);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                collect_closures_from_expr(condition, out);
                collect_closures_from_stmts(then_branch, out);
                if let Some(eb) = else_branch {
                    collect_closures_from_stmts(eb, out);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                collect_closures_from_expr(condition, out);
                collect_closures_from_stmts(body, out);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    collect_closures_from_stmts(std::slice::from_ref(i.as_ref()), out);
                }
                if let Some(c) = condition {
                    collect_closures_from_expr(c, out);
                }
                if let Some(u) = update {
                    collect_closures_from_expr(u, out);
                }
                collect_closures_from_stmts(body, out);
            }
            Stmt::Labeled { body, .. } => {
                collect_closures_from_stmts(std::slice::from_ref(body.as_ref()), out);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_closures_from_stmts(body, out);
                if let Some(c) = catch {
                    collect_closures_from_stmts(&c.body, out);
                }
                if let Some(f) = finally {
                    collect_closures_from_stmts(f, out);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                collect_closures_from_expr(discriminant, out);
                for case in cases {
                    if let Some(t) = &case.test {
                        collect_closures_from_expr(t, out);
                    }
                    collect_closures_from_stmts(&case.body, out);
                }
            }
            _ => {}
        }
    }
}

/// Collect every `Expr::Closure` under `expr`. Descends through `walk_expr_children`,
/// so a closure under any variant is registered; an unregistered one emits `undefined`.
pub(super) fn collect_closures_from_expr(expr: &Expr, out: &mut Vec<CollectedClosure>) {
    if let Expr::Closure {
        func_id,
        params,
        body,
        captures,
        mutable_captures,
        captures_this,
        is_arrow,
        is_async,
        is_generator,
        ..
    } = expr
    {
        out.push((
            *func_id,
            params.clone(),
            body.clone(),
            captures.clone(),
            mutable_captures.clone(),
            closure_this(*captures_this, *is_arrow, body),
            *is_arrow,
            (*is_async, *is_generator),
        ));
    }
    // A closure's children are its parameter defaults; its body is statements.
    walk_expr_children(expr, &mut |child| collect_closures_from_expr(child, out));
    if let Expr::Closure { body, .. } = expr {
        collect_closures_from_stmts(body, out);
    }
}

/// The captures of the sync generator resume record `body` returns, if it is a
/// lowered generator. The record writes its control slots and the runtime driver
/// reads them between calls, so every one of them lives in a cell.
pub(super) fn generator_record_captures(body: &[Stmt]) -> &[LocalId] {
    match body.last() {
        Some(Stmt::Return(
            Some(Expr::LinkGeneratorPrototype {
                obj,
                is_async: false,
                fixed_state: true,
                ..
            }),
            _,
        )) => match obj.as_ref() {
            Expr::Closure { captures, .. } => captures,
            _ => &[],
        },
        _ => &[],
    }
}
