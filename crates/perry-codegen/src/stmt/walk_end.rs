//! The points where the walk of an array is over (rule R-WALK-END).
//!
//! The collector reads the stack and the callee-saved registers of a live
//! frame, and the register allocator never empties a word whose value is dead:
//! a function that walked an array and runs on would keep the array. Compiled
//! code marks every way out of a walk with an empty inline asm; behind the
//! register allocator `inprocess/dead_words.cpp` empties, at each mark, the
//! callee-saved registers and spill slots that are dead there. A mark is no
//! instruction, and it keeps no value alive.
//!
//! wasm keeps locals outside the memory the scan reads and has its own scheme,
//! so it gets no mark.

use anyhow::Result;
use perry_hir::{Expr, Stmt};

use crate::expr::FnCtx;

/// Text of the mark; `inprocess/dead_words.cpp` looks for it.
pub(crate) const MARK: &str = "perry.walk.end";

/// How many walks the function being compiled has begun, and how many of them
/// enclose the statement being lowered.
#[derive(Clone, Copy, Default)]
pub(crate) struct Walks {
    begun: u32,
    open: u32,
}

/// The entry tests of a for-of walk (`perry_hir` `for_of_guard`) and the bound
/// of an IteratorRecord's loop.
fn is_walk(stmt: &Stmt) -> bool {
    let asks = |e: &Expr, methods: &[&str]| {
        matches!(e, Expr::NativeMethodCall { module, method, .. }
            if module == "__perry_runtime" && methods.contains(&method.as_str()))
    };
    match stmt {
        Stmt::If {
            condition: Expr::Compare { left, .. },
            ..
        } => asks(left, &["arrayRecordNeedsIterator", "typedArrayForOfAdmits"]),
        Stmt::For {
            condition: Some(Expr::Compare { right, .. }),
            ..
        } => asks(right, &["arrayRecordForBound"]),
        _ => false,
    }
}

fn mark(ctx: &mut FnCtx<'_>) {
    let clobbers = match ctx.target_triple.split('-').next() {
        Some("x86_64") => "~{dirflag},~{fpsr},~{flags}",
        Some("aarch64" | "arm64") => "~{cc}",
        _ => return,
    };
    if !ctx.block().is_terminated() {
        ctx.block().emit_raw(format!(
            "call void asm sideeffect \"${{:comment}} {MARK}\", \"{clobbers}\"() \"gc-leaf-function\""
        ));
    }
}

/// Lower `stmt` with `lower` and mark the end of the walk it is, or the walks
/// a labeled jump leaves.
pub(super) fn around(
    ctx: &mut FnCtx<'_>,
    stmt: &Stmt,
    lower: fn(&mut FnCtx<'_>, &Stmt) -> Result<()>,
) -> Result<()> {
    if is_walk(stmt) {
        ctx.func.walks.begun += 1;
        ctx.func.walks.open += 1;
        lower(ctx, stmt)?;
        ctx.func.walks.open -= 1;
        mark(ctx);
        return Ok(());
    }
    if ctx.func.walks.open > 0 && matches!(stmt, Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_)) {
        mark(ctx);
    }
    lower(ctx, stmt)
}

/// At the start of a handler: a throw left the walks its `try` body began
/// (`before`: the function's state in front of that body).
pub(super) fn caught(ctx: &mut FnCtx<'_>, before: Walks) {
    if ctx.func.walks.begun != before.begun {
        mark(ctx);
    }
}
