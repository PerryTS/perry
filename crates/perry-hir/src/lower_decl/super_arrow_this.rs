//! An arrow created before `super()` returns reads the derived constructor's
//! `this` binding, which `super()` initializes when it returns: to the object
//! the parent constructor returned, when it returned one. Closures capture
//! `this` when they are created, before that. The callable-class pattern
//! (`Callable`'s constructor returns
//! `Object.setPrototypeOf(fn.bind(this), new.target.prototype)`; ArkType's
//! `GenericRoot` and `BaseNode` pass the arrow `fn`) then ran the arrow on the
//! discarded allocation (`this.paramDefs` undefined). The same holds for an
//! arrow created in a statement before `super(...)` (the constructor's own
//! default parameters included: they are its first statements here) and for
//! arrows nested in such an arrow.
//!
//! When a statement list holds a `super(...)` statement and an arrow before
//! it (or in its arguments) reads `this`, it becomes
//!
//! ```text
//! const cell = {};
//! <statements before, their arrows reading cell.t>
//! super(.., () => .. cell.t .., ..);
//! cell.t = this;
//! ```
//!
//! Arrows created after `super()` returns read `this` as before. An arrow
//! that runs before `super()` returns finds the cell unset (`super()` always
//! binds an object) and throws the ReferenceError the uninitialized binding
//! throws: `cell.t` is read as
//! `cell.t === undefined ? <throw this-before-super> : cell.t`.
//!
//! When an arrow calls `super(...)`, it can run at any later point, or never.
//! The cell is then declared first in the constructor, every arrow reads
//! `this` from it, and every `super(...)` stores the `this` it bound:
//!
//! ```text
//! const cell = {};
//! const f = () => { super(..), cell.t = this; cell.t.x = 1; };
//! f();
//! this.y = 1;
//! ```
//!
//! The constructor's own code keeps `this`: codegen loads what the arrow bound
//! (`perry-codegen` `expr::this_super_call`), and refuses a second `super(...)`
//! of an arrow by the cell, which outlives the constructor.

use crate::ir::*;
use crate::iterator_record::walk_stmt;
use crate::lower::LoweringContext;
use crate::types::{LocalId, Type};

/// The name of the cell of a constructor whose arrows call `super(...)`.
const ARROW_SUPER_CELL: &str = "__perry_arrow_super_this";

/// The cell the arrows of this constructor body read `this` from, when one of
/// them calls `super(...)`.
pub fn arrow_super_cell(body: &[Stmt]) -> Option<LocalId> {
    body.iter().find_map(|stmt| match stmt {
        Stmt::Let { id, name, .. } if name == ARROW_SUPER_CELL => Some(*id),
        _ => None,
    })
}

/// What `super(...)` bound, `undefined` before that.
pub fn arrow_super_cell_read(cell: LocalId) -> Expr {
    cell_read(cell)
}

/// Stores the `this` that `super(...)` bound.
pub fn arrow_super_cell_store(cell: LocalId) -> Expr {
    cell_store(cell, 0)
}

/// `params` are the constructor's: `body` starts with a copy of their default
/// values, and both name the same closures.
pub(super) fn bind_constructor_arrows(
    ctx: &mut LoweringContext,
    params: &mut [Param],
    body: &mut Vec<Stmt>,
) {
    if !arrow_calls_super(body) {
        bind_super_argument_arrows(ctx, body);
        return;
    }
    let cell = ctx.fresh_local();
    let read = checked_cell_read(cell);
    for stmt in body.iter_mut() {
        read_cell_in_stmt(stmt, cell, &read, true);
        store_cell_in_stmt(stmt, cell);
    }
    for default in params.iter_mut().filter_map(|p| p.default.as_mut()) {
        read_cell_in_expr(default, cell, &read, true);
        store_cell_in_expr(default, cell);
    }
    body.insert(0, cell_decl(cell, ARROW_SUPER_CELL.to_string()));
}

fn arrow_calls_super(body: &[Stmt]) -> bool {
    let mut found = false;
    crate::tdz_check::for_each_stmts_expr(body, &mut |e| {
        found |= is_this_arrow(e) && calls_super(e)
    });
    found
}

fn bind_super_argument_arrows(ctx: &mut LoweringContext, stmts: &mut Vec<Stmt>) {
    let mut i = 0;
    while i < stmts.len() {
        match &mut stmts[i] {
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                bind_super_argument_arrows(ctx, then_branch);
                if let Some(else_branch) = else_branch {
                    bind_super_argument_arrows(ctx, else_branch);
                }
            }
            Stmt::Expr(Expr::SuperCall(_, _)) => {
                if bind_before_super(ctx, stmts, i) {
                    // The cell declaration and its assignment were inserted.
                    i += 3;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// `stmts[at]` is a `super(...)` statement. Rewrites the arrows created
/// before it returns (in `stmts[..at]` and in its arguments) to read the
/// binding cell, when any of them reads `this`; true when it did.
fn bind_before_super(ctx: &mut LoweringContext, stmts: &mut Vec<Stmt>, at: usize) -> bool {
    let cell = ctx.fresh_local();
    let read = checked_cell_read(cell);
    // Rewrite a copy: only an arrow that reads `this` makes it read the cell,
    // so a constructor without one stays exactly as it was.
    let mut before: Vec<Stmt> = stmts[..at].to_vec();
    before
        .iter_mut()
        .for_each(|s| read_cell_in_stmt(s, cell, &read, false));
    let Stmt::Expr(Expr::SuperCall(args, super_offset)) = &stmts[at] else {
        return false;
    };
    let (mut args, super_offset) = (args.clone(), *super_offset);
    for arg in args.iter_mut().filter(|a| is_this_arrow(a)) {
        read_cell_in_expr(arg, cell, &read, false);
    }
    let mut refs = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for s in &before {
        crate::analysis::collect_local_refs_stmt(s, &mut refs, &mut visited);
    }
    for a in &args {
        crate::analysis::collect_local_refs_expr(a, &mut refs, &mut visited);
    }
    if !refs.contains(&cell) {
        return false;
    }
    before.iter_mut().for_each(|s| store_cell_in_stmt(s, cell));
    stmts.splice(..at, before);
    stmts[at] = Stmt::Expr(Expr::SuperCall(args, super_offset));
    stmts.insert(at + 1, Stmt::Expr(cell_store(cell, super_offset)));
    stmts.insert(0, cell_decl(cell, format!("__perry_super_this_{cell}")));
    true
}

/// Replaces each `this` with `read`, a read of `cell`; with `keep`, only those
/// in arrows. An arrow that calls `super(...)` still captures `this`, the
/// instance its call constructs.
fn read_cell_in_stmt(stmt: &mut Stmt, cell: LocalId, read: &Expr, keep: bool) {
    walk_stmt(stmt, &mut |e| read_cell_in_expr(e, cell, read, keep));
}

fn read_cell_in_expr(expr: &mut Expr, cell: LocalId, read: &Expr, keep: bool) {
    if is_this_arrow(expr) && !calls_super(expr) {
        crate::analysis::substitute_lexical_this_in_expr(expr, read);
        return;
    }
    match expr {
        Expr::This if !keep => *expr = read.clone(),
        Expr::Closure {
            params,
            body,
            captures_this: true,
            ..
        } => {
            for default in params.iter_mut().filter_map(|p| p.default.as_mut()) {
                read_cell_in_expr(default, cell, read, false);
            }
            for stmt in body {
                read_cell_in_stmt(stmt, cell, read, false);
            }
            capture_used_cell(expr, cell);
        }
        _ => crate::walker::walk_expr_children_mut(expr, &mut |child| {
            read_cell_in_expr(child, cell, read, keep)
        }),
    }
}

/// Follows each `super(...)` with the store of the `this` it bound in `cell`.
fn store_cell_in_stmt(stmt: &mut Stmt, cell: LocalId) {
    walk_stmt(stmt, &mut |e| store_cell_in_expr(e, cell));
}

fn store_cell_in_expr(expr: &mut Expr, cell: LocalId) {
    match expr {
        Expr::Closure {
            params,
            body,
            captures_this: true,
            ..
        } => {
            for default in params.iter_mut().filter_map(|p| p.default.as_mut()) {
                store_cell_in_expr(default, cell);
            }
            for stmt in body {
                store_cell_in_stmt(stmt, cell);
            }
            capture_used_cell(expr, cell);
        }
        _ => {
            crate::walker::walk_expr_children_mut(expr, &mut |child| {
                store_cell_in_expr(child, cell)
            });
            let offset = match expr {
                Expr::SuperCall(_, offset) => *offset,
                Expr::SuperCallSpread(_) => 0,
                _ => return,
            };
            let call = std::mem::replace(expr, Expr::Undefined);
            *expr = Expr::Sequence(vec![call, cell_store(cell, offset)]);
        }
    }
}

/// Adds `cell` to the captures of `closure` when its body uses it.
fn capture_used_cell(closure: &mut Expr, cell: LocalId) {
    let Expr::Closure { body, captures, .. } = closure else {
        return;
    };
    let mut refs = Vec::new();
    let mut visited = std::collections::HashSet::new();
    for stmt in body.iter() {
        crate::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut visited);
    }
    if refs.contains(&cell) && !captures.contains(&cell) {
        captures.push(cell);
    }
}

/// Does this expression call `super(...)`, the closures in it included?
pub fn calls_super(expr: &Expr) -> bool {
    let mut found = false;
    crate::tdz_check::for_each_expr_in(expr, &mut |e| {
        found |= matches!(e, Expr::SuperCall(..) | Expr::SuperCallSpread(_))
    });
    found
}

/// `cell.t = this`, at the offset of the `super(...)` that bound it.
fn cell_store(cell: LocalId, byte_offset: u32) -> Expr {
    Expr::PropertySet {
        object: Box::new(Expr::LocalGet(cell)),
        property: "t".to_string(),
        value: Box::new(Expr::This),
        byte_offset,
        byte_end: 0,
    }
}

fn cell_read(cell: LocalId) -> Expr {
    Expr::PropertyGet {
        object: Box::new(Expr::LocalGet(cell)),
        property: "t".to_string(),
        byte_offset: 0,
        byte_end: 0,
    }
}

/// The binding read: the bound `this`, or the ReferenceError of a `this`
/// read before `super()` returned (the cell is still unset).
fn checked_cell_read(cell: LocalId) -> Expr {
    Expr::Conditional {
        byte_offset: 0, /*HPOS*/
        condition: Box::new(Expr::Compare {
            byte_offset: 0, /*HPOS*/
            op: CompareOp::Eq,
            left: Box::new(cell_read(cell)),
            right: Box::new(Expr::Undefined),
        }),
        then_expr: Box::new(Expr::Call {
            callee: Box::new(Expr::ExternFuncRef {
                name: THIS_BEFORE_SUPER.to_string(),
                param_types: Vec::new(),
                return_type: Type::Any,
            }),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            byte_end: 0,
            callee_text: None,
        }),
        else_expr: Box::new(cell_read(cell)),
    }
}

/// Throws `ReferenceError: Must call super constructor ...`.
const THIS_BEFORE_SUPER: &str = "js_throw_reference_error_this_before_super";

fn is_this_arrow(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Closure {
            captures_this: true,
            is_arrow: true,
            ..
        }
    )
}

fn cell_decl(cell: LocalId, name: String) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0, /*HPOS*/
        id: cell,
        name,
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::Object(Vec::new())),
    }
}
