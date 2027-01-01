//! Centralised HIR descent helpers.
//!
//! `walk_expr_children_mut` and `walk_expr_children` are the single source of
//! truth for "what are the direct sub-expressions of an `Expr` variant?"
//! Every analysis pass that needs to descend through the HIR
//! (substitute_locals, find_max_local_id, collect_local_refs_expr,
//! remap_local_ids_in_expr, …) delegates here for the boring descent and only
//! matches the variants it actually needs to act on.
//!
//! The match below is **exhaustive on purpose** — adding a new `Expr` variant
//! to `ir.rs` without listing it here is a compile error. A walker with a `_ => {}`
//! catch-all silently skips new variants like `Uint8ArrayGet` (issue #169) and
//! SSO-related shapes (#214), which produces runtime miscompiles. Concentrating the
//! descent in one match (which the compiler enforces) closes that bug class.
//!
//! `stmt_any_expr` provides exhaustive statement descent for expression
//! predicates, leaving expression and closure traversal to the caller; a
//! predicate that always returns `false` visits every expression.
//! `stmt_for_each_child` visits a statement's direct child statements.
//!
//! ## What this walker does (and doesn't)
//!
//! - **Visits direct `Expr` children** — `Box<Expr>`, `Vec<Expr>`, the inner
//!   `Expr` of `ArrayElement` / `CallArg`, value-position `Expr` of `Object`
//!   / `ObjectSpread` / `I18nString.params`, etc.
//! - **Visits `Param.default` exprs of `Closure`** — these are evaluated when
//!   the closure body runs and may contain any expression.
//! - **Does NOT visit the `Closure` body** (a `Vec<Stmt>`). Consumers handle
//!   closure body descent themselves because they often want different
//!   semantics there (`replace_this_in_expr` skips closures entirely;
//!   `substitute_locals` calls its companion `_in_stmts` helper).
//! - **Does NOT visit `LocalId` fields** — the consumers that care about
//!   `LocalGet(id)`, `Update.id`, `ArrayPush.array_id`, `Closure.captures`,
//!   etc. match those variants explicitly before delegating to this walker.
//!
//! ## Adding a new `Expr` variant
//!
//! 1. Add the variant to `ir.rs::Expr`.
//! 2. The match in `walk_expr_children_mut` / `walk_expr_children` will fail
//!    to compile. Add an arm that `f`s every `Expr`-bearing field. If the
//!    variant carries no `Expr` children (e.g. a new `Math.tau` constant) the
//!    arm is `=> {}` — group it with the existing leaf arm.
//!    `Expr::clone` (`expr_clone.rs`) relies on both walkers visiting the
//!    same fields in the same order: it lists the children with one and fills
//!    the holes of a node's shallow copy with the other.
//! 3. Add the variant's arm to `shallow` in `expr_clone.rs` (a compile
//!    error too), to the or-pattern of the `shallow_*` group it belongs to
//!    and to that group's match: a hole for each field the walkers visit, the rest cloned.
//! 4. **If the variant carries a `LocalId` field** (a recurring source of
//!    bug reports — see #167, #169, #212, #214), also add explicit handling
//!    to:
//!    - `perry_transform::inline::substitute_locals`
//!    - `perry_transform::inline::find_max_local_id::check_expr`
//!    - `perry_hir::analysis::collect_local_refs_expr`
//!    - `perry_hir::analysis::remap_local_ids_in_expr`

use crate::ir::*;

// Every recursive HIR analysis descends one nesting level per call of a
// walker below, and an unoptimized walker frame is several KiB (one giant
// match). Like `lower_expr` and `infer_type`, the descent grows the stack
// instead of overflowing it: an expression as deep as lowering admits (a
// 65-arm conditional chain in a closure body) is walked by every analysis
// on the thread that lowered it.
const WALK_STACK_RED_ZONE: usize = 256 * 1024;
const WALK_STACK_SEGMENT: usize = 2 * 1024 * 1024;

mod expr_clone;
mod expr_mut;
mod expr_ref;

pub(crate) use expr_clone::map_expr_children;
pub use expr_mut::walk_expr_children_mut;
pub use expr_ref::walk_expr_children;

/// Check direct operands in evaluation order. No later predicate runs after a miss.
pub fn all_expr_children<'a>(expr: &'a Expr, mut accepts: impl FnMut(&'a Expr) -> bool) -> bool {
    let mut all = true;
    walk_expr_children(expr, &mut |child| all = all && accepts(child));
    all
}

pub fn any_expr_child<'a>(expr: &'a Expr, mut accepts: impl FnMut(&'a Expr) -> bool) -> bool {
    !all_expr_children(expr, |child| !accepts(child))
}

mod stmt_ref;
pub use stmt_ref::{stmt_any_expr, stmt_for_each_child};

mod module_ref;
pub use module_ref::{function_for_each_expr, module_for_each_expr, stmts_for_each_expr};

mod module_mut;
pub use module_mut::{CodeRoot, module_for_each_code_root_mut};

mod writes;
pub use writes::{expr_writes_local_itself, let_stored_value, stmt_writes_local_itself};
