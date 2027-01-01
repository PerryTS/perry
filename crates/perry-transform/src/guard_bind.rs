//! Rule R-GUARD-BIND: the value of a parameter behind a leading guard gets
//! its own binding.
//!
//! ```text
//! function find(n: number, pos: number) {
//!     const remaining = n - pos;
//!     if (remaining < 4) return 0;
//!     const pos' = pos;            // inserted
//!     ...                          // every later `pos` reads `pos'`
//! }
//! ```
//!
//! A local has one representation, chosen from every value it holds. The
//! parameter holds whatever a caller passes, so it stays a double even where
//! the guard has bounded it: the guard itself computes on the entry value.
//! The reads behind the guard are of a bounded integer (the whole-program
//! facts narrow the read in the new binding's initializer), and the new
//! binding holds nothing else.
//!
//! The rewrite is exact for every value: the declaration copies the value
//! (ECMA-262 14.3.1.2), the parameter is never written, and no code can tell
//! which of the two bindings a read uses. Its conditions:
//!
//! * the body is not async and not a generator (those transforms run later
//!   and box every body local), and the function has no `arguments` object;
//! * the body's statement list starts with a *guard run*: `let`s with an
//!   initializer and `if`s without `else` whose branch always leaves and
//!   whose test writes no local and holds no closure;
//! * the parameter is plain (no default, not rest, not a pattern, no
//!   decorator) and declared `number` (a trigger only, never a proof);
//! * an ordered comparison in a test of the run reads it as `x`, `x + e`,
//!   `e + x`, `x - c` (`c` a literal) or `d - x`, or reads a `let` of the
//!   run initialized with one of these. The minuend `d` of a difference of
//!   two variables gets no binding of its own: the test bounds it only from
//!   below, by a value that is not known;
//! * nothing in the module writes it, and every occurrence of it in the
//!   module besides its declaration is a plain read in the body, outside
//!   every closure. The module-wide census counts capture lists, box
//!   preallocations, `arguments` mappings and id-carrying intrinsics, so any
//!   other use makes the counts differ and the parameter is left alone;
//! * the function is no clamp helper: codegen replaces a call of one by two
//!   integer compares, and knows it by its exact three statements
//!   (`perry-codegen/src/collectors/clamp_detect.rs`).
//!
//! The binding goes right after the last such guard, into the body's own
//! statement list: no loop, branch or nested list changes its shape. The pass
//! runs last in `post_inline_cleanups`, after `scoped_copies` has folded the
//! copies an inlined call leaves (a guard that tests a copy of a difference
//! is the guard of the difference only then).
//!
//! `PERRY_GUARD_BIND=0` turns the pass off; `PERRY_GUARD_BIND_TRACE=1`
//! prints one line per function it changes.

use std::collections::HashMap;

use perry_hir::types::{LocalId, Type};
use perry_hir::walker::walk_expr_children;
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Stmt};

use crate::inline::{is_clamp_u8, is_clamp3};
use crate::local_occurrences::{count_module, count_module_occurrences};
use crate::scoped_copies::{reads_in_stmts, rename_in_stmt};

fn enabled() -> bool {
    match std::env::var("PERRY_GUARD_BIND") {
        Ok(v) => !matches!(v.as_str(), "0" | "off" | "false"),
        Err(_) => true,
    }
}

pub fn run(module: &mut Module) {
    if !enabled() {
        return;
    }
    let all = count_module_occurrences(module);
    let writes = count_module(module, true);
    let mut next = crate::generator::compute_max_local_id(module).saturating_add(1);
    let trace = std::env::var_os("PERRY_GUARD_BIND_TRACE").is_some();
    let mut each = |f: &mut Function| {
        let n = bind_function(f, &all, &writes, &mut next);
        if trace && n > 0 {
            eprintln!("[guard-bind] {} {}", f.name, n);
        }
    };
    for f in module.functions.iter_mut().filter(|f| !is_clamp(f)) {
        each(f);
    }
    for class in &mut module.classes {
        for f in class.methods.iter_mut().chain(&mut class.static_methods) {
            each(f);
        }
    }
}

/// A body codegen's clamp detectors take. `is_clamp_u8` does not look at the
/// tail, and behind another one (`return table[v]`) the binding is wanted.
fn is_clamp(f: &Function) -> bool {
    is_clamp3(f)
        || is_clamp_u8(f)
            && matches!(
                &f.body[2],
                Stmt::Return(Some(Expr::Binary { op: BinaryOp::BitOr, left, right, .. }), _)
                    if matches!(left.as_ref(), Expr::LocalGet(id) if *id == f.params[0].id)
                        && matches!(right.as_ref(), Expr::Integer(0))
            )
}

/// Binds the guarded parameters of `f`; how many.
fn bind_function(
    f: &mut Function,
    all: &HashMap<LocalId, usize>,
    writes: &HashMap<LocalId, usize>,
    next: &mut LocalId,
) -> usize {
    if f.is_async || f.is_generator || f.was_plain_async {
        return 0;
    }
    if f.params.iter().any(|p| p.arguments_object.is_some()) {
        return 0;
    }
    let mut fired = 0;
    for pi in 0..f.params.len() {
        let p = &f.params[pi];
        if p.default.is_some()
            || p.is_rest
            || p.is_pattern()
            || !p.decorators.is_empty()
            || p.ty != Type::Number
        {
            continue;
        }
        let x = p.id;
        if writes.contains_key(&x) {
            continue;
        }
        let Some(g) = last_guard_of(&f.body, x) else {
            continue;
        };
        // The declaration, and plain reads in the body: nothing else.
        if all.get(&x).copied().unwrap_or(0) != reads_in_stmts(&f.body, x) + 1 {
            continue;
        }
        if reads_in_stmts(&f.body[g + 1..], x) == 0 {
            continue;
        }
        let id = *next;
        *next += 1;
        for s in &mut f.body[g + 1..] {
            rename_in_stmt(s, x, id);
        }
        let binding = Stmt::Let {
            id,
            name: format!("__perry_guard_{}_{}", p.name, id),
            ty: Type::Number,
            mutable: false,
            init: Some(Expr::LocalGet(x)),
            byte_offset: p.byte_offset,
            // Every read follows the declaration in the body's own list.
            lexical: true,
        };
        f.body.insert(g + 1, binding);
        fired += 1;
    }
    fired
}

/// The index of the last guard of the body's guard run whose test compares
/// `x` (module docs).
fn last_guard_of(body: &[Stmt], x: LocalId) -> Option<usize> {
    let mut lets: Vec<(LocalId, &Expr)> = Vec::new();
    let mut last = None;
    for (i, s) in body.iter().enumerate() {
        match s {
            Stmt::Let {
                id,
                init: Some(init),
                ..
            } => lets.push((*id, init)),
            Stmt::If {
                condition,
                then_branch,
                else_branch: None,
            } if leaves(then_branch) && !writes_or_closes(condition) => {
                if compares(condition, x, &lets) {
                    last = Some(i);
                }
            }
            _ => break,
        }
    }
    last
}

/// A branch of a function body's own list that never completes normally.
fn leaves(branch: &[Stmt]) -> bool {
    matches!(branch.last(), Some(Stmt::Return(..) | Stmt::Throw(_)))
}

fn any_expr(e: &Expr, pred: &mut dyn FnMut(&Expr) -> bool) -> bool {
    if pred(e) {
        return true;
    }
    let mut found = false;
    walk_expr_children(e, &mut |c| found = found || any_expr(c, pred));
    found
}

fn writes_or_closes(e: &Expr) -> bool {
    any_expr(e, &mut |c| {
        matches!(
            c,
            Expr::LocalSet(..) | Expr::Update { .. } | Expr::Closure { .. }
        )
    })
}

/// `e` is `x`, `x + e`, `e + x`, `x - c` (`c` a literal) or `d - x`.
fn reads_param(e: &Expr, x: LocalId) -> bool {
    let is_x = |e: &Expr| matches!(e, Expr::LocalGet(id) if *id == x);
    match e {
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => is_x(left) || is_x(right),
        Expr::Binary {
            op: BinaryOp::Sub,
            left,
            right,
            ..
        } => {
            is_x(right)
                || is_x(left) && matches!(right.as_ref(), Expr::Integer(_) | Expr::Number(_))
        }
        e => is_x(e),
    }
}

/// An ordered comparison in `test` has a side that reads `x`, directly or
/// through a `let` of the run.
fn compares(test: &Expr, x: LocalId, lets: &[(LocalId, &Expr)]) -> bool {
    let side = |e: &Expr| {
        reads_param(e, x)
            || matches!(e, Expr::LocalGet(v)
                if lets.iter().any(|(id, init)| id == v && reads_param(init, x)))
    };
    any_expr(test, &mut |c| match c {
        Expr::Compare {
            op: CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge,
            left,
            right,
            ..
        } => side(left) || side(right),
        _ => false,
    })
}

#[cfg(test)]
#[path = "guard_bind_tests.rs"]
mod tests;
