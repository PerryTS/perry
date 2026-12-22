//! R-INT-TWIN: the raw word of an integer element, kept beside the double a
//! `let` was initialized with, for a loop that wants it as an extent.
//!
//! ```ts
//! let lo = 0, hi = pages[g + 1];
//! while (lo < hi) { ... }
//! ```
//!
//! `hi` is a Number (or `undefined`), so its slot holds a double and the
//! indexed-owner region converts it back to an int32 at its entry. The two
//! conversions sit on the path from one element load to the next: in a tree
//! walk, whose every page depends on the page before, nothing hides them.
//!
//! The twin is only a guess. [`extent`] uses the word `w` when `w >= 0` and
//! `uitofp(w)` is the value the binding holds now, which is a complete proof
//! that `w` is that value's int32; otherwise it converts the double as
//! before. So a twin may be stale or never written (it starts at -1): no
//! write to the binding has to be tracked. The test is a predicted branch,
//! not a step on the data path.
//!
//! `PERRY_INT_TWIN=0` keeps no words.

use std::collections::{HashMap, HashSet};

use perry_hir::{CompareOp, Expr, Stmt};

use super::FnCtx;
use crate::types::{DOUBLE, I1, I32};

#[derive(Default)]
pub(crate) struct Twins {
    /// The bindings a loop of the body compares its counter with ([`plan`]).
    plan: HashSet<u32>,
    slots: HashMap<u32, String>,
    /// The slot an element read of the `let` being lowered fills, and
    /// whether one did.
    pending: Option<(String, bool)>,
}

impl Twins {
    pub(crate) fn of(body: &[Stmt]) -> Twins {
        Twins {
            plan: plan(body),
            ..Default::default()
        }
    }
}

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_INT_TWIN").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// The locals on either side of a loop's relational condition, and the local
/// a `for` counter starts from.
fn plan(body: &[Stmt]) -> HashSet<u32> {
    fn condition(e: &Expr, out: &mut HashSet<u32>) {
        if let Expr::Compare {
            op: CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge,
            left,
            right,
            ..
        } = e
        {
            for side in [left, right] {
                if let Expr::LocalGet(id) = side.as_ref() {
                    out.insert(*id);
                }
            }
        }
    }
    fn walk(stmts: &[Stmt], out: &mut HashSet<u32>) {
        for s in stmts {
            match s {
                Stmt::While { condition: c, body } => {
                    condition(c, out);
                    walk(body, out);
                }
                Stmt::DoWhile { body, .. } => walk(body, out),
                Stmt::For {
                    init,
                    condition: c,
                    body,
                    ..
                } => {
                    if let Some(c) = c {
                        condition(c, out);
                    }
                    if let Some(Stmt::Let {
                        init: Some(Expr::LocalGet(from)),
                        ..
                    }) = init.as_deref()
                    {
                        out.insert(*from);
                    }
                    walk(body, out);
                }
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    walk(then_branch, out);
                    if let Some(e) = else_branch {
                        walk(e, out);
                    }
                }
                Stmt::Labeled { body, .. } => walk(std::slice::from_ref(body), out),
                _ => {}
            }
        }
    }
    let mut out = HashSet::new();
    if enabled() {
        walk(body, &mut out);
    }
    out
}

/// The `let` of `id` is about to be lowered.
pub(crate) fn enter_let(ctx: &mut FnCtx<'_>, id: u32, init: Option<&Expr>) {
    ctx.int_twins.pending = None;
    if !ctx.int_twins.plan.contains(&id) {
        return;
    }
    match init {
        Some(Expr::IndexGet { .. }) => {
            let slot = match ctx.int_twins.slots.get(&id) {
                Some(slot) => slot.clone(),
                None => {
                    let slot = ctx.func.alloca_entry(I32);
                    ctx.func.entry_allocas_push_store(I32, "-1", &slot);
                    slot
                }
            };
            ctx.int_twins.pending = Some((slot, false));
        }
        // `for (let j = cnt; ...)`: the word of `cnt` serves `j`.
        Some(Expr::LocalGet(from)) => {
            if let Some(slot) = ctx.int_twins.slots.get(from).cloned() {
                ctx.int_twins.slots.insert(id, slot);
            }
        }
        _ => {}
    }
}

/// The `let` of `id` is lowered: it has a twin when an integer element read
/// ran inside it.
pub(crate) fn exit_let(ctx: &mut FnCtx<'_>, id: u32) {
    if let Some((slot, true)) = ctx.int_twins.pending.take() {
        ctx.int_twins.slots.insert(id, slot);
    }
}

/// The slot an element read being lowered stores its word in.
pub(crate) fn wanted(ctx: &mut FnCtx<'_>) -> Option<String> {
    let (slot, filled) = ctx.int_twins.pending.as_mut()?;
    *filled = true;
    Some(slot.clone())
}

/// `n`, the value binding `id` holds, as an int32 in `[0, 2^31)`: its twin
/// where that is proven here, else what `convert` makes of `n` (which may
/// leave for a miss path).
pub(crate) fn extent(
    ctx: &mut FnCtx<'_>,
    id: u32,
    n: &str,
    convert: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> String {
    let Some(slot) = ctx.int_twins.slots.get(&id).cloned() else {
        return convert(ctx);
    };
    let other = ctx.new_cold_block("int.twin.convert");
    let done = ctx.new_block("int.twin.done");
    let (other_l, done_l) = (ctx.block_label(other), ctx.block_label(done));
    let word = ctx.block().load(I32, &slot);
    let back = ctx.block().uitofp(I32, &word, DOUBLE);
    let same = ctx.block().fcmp("oeq", &back, n);
    let small = ctx.block().icmp_sge(I32, &word, "0");
    let ok = ctx.block().and(I1, &same, &small);
    let here = ctx.block().label.clone();
    ctx.block().cond_br(&ok, &done_l, &other_l);
    ctx.current_block = other;
    let converted = convert(ctx);
    let from = ctx.block().label.clone();
    ctx.block().br(&done_l);
    ctx.current_block = done;
    ctx.block().phi(I32, &[(&word, &here), (&converted, &from)])
}
