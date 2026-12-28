//! What lowering proved about a local holds where it was proved. A loop
//! repeats its condition, update and body, so a proof made in front of the
//! loop holds inside it only when every iteration keeps it:
//!
//! ```js
//! let i = 1;
//! while (i <= 4) { a[i] = 0; i += 0.5; }   // `i` is an integer only at first
//! ```
//!
//! [`enter`] ends the proofs about every local the loop can write, and keeps
//! "a non-negative integer" (`FnCtx::nonnegative_integer_locals`) where it is
//! an induction: it holds on entry and every write in the loop preserves it.

use perry_hir::walker::{stmt_any_expr, stmt_for_each_child};
use perry_hir::{BinaryOp, CompareOp, Expr, LogicalOp, Stmt, UpdateOp};
use std::collections::{HashMap, HashSet};

use super::FnCtx;
use super::range_facts::{IntRange, int_range_expr};

/// One write of a local.
enum Write<'a> {
    Value(&'a Expr),
    Step(UpdateOp),
    /// A caught value, a declaration without a value.
    Other,
}

type Writes<'a> = HashMap<u32, Vec<Write<'a>>>;

#[derive(Default)]
struct Loop<'a> {
    writes: Writes<'a>,
    /// Locals declared by a `let` or `const` of the loop: no read of one
    /// comes before its declaration ran in the same iteration.
    fresh: HashSet<u32>,
}

impl<'a> Loop<'a> {
    fn expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::LocalSet(id, value) => self.write(*id, Write::Value(value)),
            Expr::Update { id, op, .. } => self.write(*id, Write::Step(*op)),
            Expr::Closure { params, body, .. } => {
                for default in params.iter().filter_map(|p| p.default.as_ref()) {
                    self.expr(default);
                }
                self.stmts(body);
            }
            _ => {
                if let Some(id) = crate::collectors::with_set_fallback_local(expr) {
                    self.write(id, Write::Other);
                }
            }
        }
        perry_hir::walker::walk_expr_children(expr, &mut |child| self.expr(child));
    }

    fn stmts(&mut self, stmts: &'a [Stmt]) {
        for stmt in stmts {
            self.declarations(stmt);
            stmt_any_expr(stmt, &mut |e| {
                self.expr(e);
                false
            });
        }
    }

    /// The writes that are statements: declarators and `catch` bindings.
    fn declarations(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Let {
                id, init, lexical, ..
            } => {
                if *lexical {
                    self.fresh.insert(*id);
                }
                self.write(*id, init.as_ref().map_or(Write::Other, Write::Value));
            }
            Stmt::Try { catch: Some(c), .. } => {
                if let Some((id, _)) = &c.param {
                    self.write(*id, Write::Other);
                }
            }
            _ => {}
        }
        stmt_for_each_child(stmt, &mut |child| self.declarations(child));
    }

    fn write(&mut self, id: u32, write: Write<'a>) {
        self.writes.entry(id).or_default().push(write);
    }
}

/// Lowering is about to emit one copy of a loop: end every proof about a
/// local that an iteration can change.
pub(crate) fn enter(
    ctx: &mut FnCtx<'_>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
) {
    let mut l = Loop::default();
    for expr in condition.into_iter().chain(update) {
        l.expr(expr);
    }
    l.stmts(body);
    if l.writes.is_empty() {
        return;
    }

    let mut keeps: HashSet<u32> = l
        .writes
        .keys()
        .copied()
        .filter(|&id| !shared(ctx, id))
        .filter(|&id| {
            l.fresh.contains(&id)
                || ctx.nonnegative_integer_locals.contains(&id)
                || int_range_expr(ctx, &Expr::LocalGet(id)).is_some_and(IntRange::is_nonnegative)
        })
        .collect();
    let entry: HashSet<u32> = keeps.difference(&l.fresh).copied().collect();

    let written = |id: &u32| l.writes.contains_key(id);
    ctx.int_range_facts.retain(|f| !written(&f.local_id));
    let stale: Vec<u32> = ctx
        .int_range_aliases
        .iter()
        .filter(|(id, value)| {
            (written(id) || mentions(value, &|id| written(&id)))
                && !super::index_key::is_char_code(ctx, value)
        })
        .map(|(id, _)| *id)
        .collect();
    for id in stale {
        ctx.int_range_aliases.remove(&id);
    }
    ctx.guarded_buffer_index_pairs
        .retain(|f| !written(&f.index_local_id) && !written(&f.buffer_local_id));
    let mut ids: Vec<u32> = l.writes.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        super::range_facts::invalidate_value_facts(ctx, id);
    }

    // Take the claim for granted for every candidate, and drop those whose
    // writes do not follow from it, until nothing changes.
    let candidates = keeps.clone();
    loop {
        let broken: Vec<u32> = keeps
            .iter()
            .copied()
            .filter(|&id| {
                !l.writes[&id]
                    .iter()
                    .all(|w| nonnegative_after(ctx, &keeps, w))
            })
            .collect();
        if broken.is_empty() {
            break;
        }
        for id in broken {
            keeps.remove(&id);
        }
    }
    // Counting down, the test in front of the body is what keeps the claim.
    // It is no claim about any other point: a write of another local can read
    // the counter below 0, so `keeps` was settled without it. A condition that
    // writes the counter itself does so behind its test.
    let mut test = Loop::default();
    if let Some(condition) = condition {
        test.expr(condition);
    }
    let tested: Vec<u32> = candidates
        .difference(&keeps)
        .copied()
        .filter(|&id| {
            condition.is_some_and(|c| bounds_below(c, id))
                && !test.writes.contains_key(&id)
                && l.writes[&id]
                    .iter()
                    .all(|w| integer_after(ctx, &keeps, id, w))
        })
        .collect();
    keeps.extend(tested);
    for id in l.writes.keys() {
        if entry.contains(id) && keeps.contains(id) {
            ctx.nonnegative_integer_locals.insert(*id);
        } else {
            ctx.nonnegative_integer_locals.remove(id);
        }
    }
}

/// Code that lowering does not see here can write `id`: a closure, or for a
/// module variable any function. No proof about its value survives a call.
pub(crate) fn shared(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.boxed_vars.contains(&id)
        || ctx.prealloc_boxes.contains(&id)
        || ctx.closure_captures.contains_key(&id)
        || ctx.module_globals.contains_key(&id)
}

fn mentions(expr: &Expr, of: &impl Fn(u32) -> bool) -> bool {
    if matches!(expr, Expr::LocalGet(id) if of(*id)) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        found = found || mentions(child, of);
    });
    found
}

/// `expr` reads the local `id`.
pub(crate) fn reads(expr: &Expr, id: u32) -> bool {
    mentions(expr, &|local| local == id)
}

/// Whether a local that is a non-negative integer is one after `write`.
fn nonnegative_after(ctx: &FnCtx<'_>, keeps: &HashSet<u32>, write: &Write<'_>) -> bool {
    match write {
        Write::Value(value) => nonnegative(ctx, keeps, value),
        Write::Step(op) => matches!(op, UpdateOp::Increment),
        Write::Other => false,
    }
}

/// Whether `id`, an integer, is one after `write` (which may go below 0).
fn integer_after(ctx: &FnCtx<'_>, keeps: &HashSet<u32>, id: u32, write: &Write<'_>) -> bool {
    match write {
        Write::Step(_) => true,
        Write::Value(Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub,
            left,
            right,
            ..
        }) if matches!(left.as_ref(), Expr::LocalGet(l) if *l == id) => {
            nonnegative(ctx, keeps, right)
        }
        _ => nonnegative_after(ctx, keeps, write),
    }
}

/// `expr` is a non-negative integer (or `Infinity`: a sum or a scaled value
/// never leaves the integers otherwise, and a compare against a bound, or the
/// i32 slot an index is read from, refuses it). Not a product of two locals:
/// `Infinity * 0` is NaN.
fn nonnegative(ctx: &FnCtx<'_>, keeps: &HashSet<u32>, expr: &Expr) -> bool {
    match expr {
        Expr::LocalGet(id) if keeps.contains(id) => true,
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => nonnegative(ctx, keeps, left) && nonnegative(ctx, keeps, right),
        Expr::Binary {
            op: BinaryOp::Mul,
            left,
            right,
            ..
        } => {
            positive_literal(left) && nonnegative(ctx, keeps, right)
                || positive_literal(right) && nonnegative(ctx, keeps, left)
        }
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => nonnegative(ctx, keeps, then_expr) && nonnegative(ctx, keeps, else_expr),
        _ => int_range_expr(ctx, expr).is_some_and(IntRange::is_nonnegative),
    }
}

fn positive_literal(expr: &Expr) -> bool {
    match expr {
        Expr::Integer(n) => *n > 0,
        Expr::Number(n) => n.is_finite() && n.fract() == 0.0 && *n > 0.0,
        _ => false,
    }
}

/// The first thing `condition` tests is that `id` is at least 0.
fn bounds_below(condition: &Expr, id: u32) -> bool {
    let mut condition = condition;
    while let Expr::Logical {
        op: LogicalOp::And,
        left,
        ..
    } = condition
    {
        condition = left;
    }
    match condition {
        Expr::Compare {
            op, left, right, ..
        } => {
            let is = |e: &Expr| matches!(e, Expr::LocalGet(l) if *l == id);
            let from_zero = |e: &Expr| matches!(e, Expr::Integer(0)) || positive_literal(e);
            match op {
                CompareOp::Ge | CompareOp::Gt => is(left) && from_zero(right),
                CompareOp::Le | CompareOp::Lt => from_zero(left) && is(right),
                _ => false,
            }
        }
        _ => false,
    }
}
