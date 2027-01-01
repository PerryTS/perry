//! The points where the walk of a value is over (rule R-WALK-END): a for-of or
//! for-in loop, an array pattern, the block of a `using` declaration.
//!
//! The collector reads the stack and the callee-saved registers of a live
//! frame, and the register allocator never empties a word whose value is dead:
//! a function that walked an array and runs on would keep the array. Compiled
//! code marks every way out of a walk with an empty inline asm; behind the
//! register allocator `inprocess/dead_words.cpp` empties, at each mark, the
//! callee-saved registers and spill slots that are dead there, and the words of
//! the frame nothing has written yet. A mark is no instruction, and it keeps no
//! value alive.
//!
//! An array pattern in a loop gets no mark of its own, which would be work in
//! every step: the end of that loop is marked instead. Until then the frame may
//! keep the source of the pattern's last run.
//!
//! A call to a runtime entry that begins with a collection, before it holds
//! anything but its arguments, has a mark directly in front of it (rule
//! R-COLLECT-FIRST, [`collects_first`]): the collection reads the frame that
//! asked for it, and the result of a loop's last step is dead there.
//!
//! wasm keeps locals outside the memory the scan reads and has its own scheme,
//! so it gets no mark.

use std::collections::HashSet;

use anyhow::Result;
use perry_hir::{BinaryOp, Expr, Stmt, types::LocalId};

use crate::expr::FnCtx;

/// Text of the mark; `inprocess/dead_words.cpp` looks for it.
pub(crate) const MARK: &str = "perry.walk.end";

/// How many walks the function being compiled has begun, how many of them
/// enclose the statement being lowered, and the compiler's own locals of the
/// walks that are no statement of their own.
#[derive(Clone, Default)]
pub(crate) struct Walks {
    begun: u32,
    open: u32,
    /// The loops around the statement being lowered.
    loops: u32,
    /// A pattern ended in the innermost of them.
    owed: bool,
    /// The source, the iterator and its `next` of an IteratorRecord. Its owner
    /// releases them with a store of `undefined`.
    record: HashSet<LocalId>,
    /// The key list of a for-in, then its length: the bound of the loop.
    keys: HashSet<LocalId>,
}

impl Walks {
    pub(super) fn begun(&self) -> u32 {
        self.begun
    }
}

fn runtime_call<'a>(e: &'a Expr, methods: &[&str]) -> Option<&'a [Expr]> {
    match e {
        Expr::NativeMethodCall {
            module,
            method,
            args,
            ..
        } if module == "__perry_runtime" && methods.contains(&method.as_str()) => Some(args),
        _ => None,
    }
}

/// The whole of a walk: the entry tests of a for-of walk (`perry_hir`
/// `for_of_guard`), the loop of an IteratorRecord or of a for-in, and the `try`
/// that disposes a `using` binding (`perry_hir` `lower_decl/block.rs`).
fn is_walk(walks: &Walks, stmt: &Stmt) -> bool {
    let asks = |e: &Expr, methods: &[&str]| runtime_call(e, methods).is_some();
    match stmt {
        Stmt::If {
            condition: Expr::Compare { left, .. },
            ..
        } => asks(left, &["arrayRecordNeedsIterator", "typedArrayForOfAdmits"]),
        Stmt::For {
            condition: Some(Expr::Compare { right, .. }),
            ..
        } => {
            asks(right, &["arrayRecordForBound"])
                || matches!(right.as_ref(), Expr::LocalGet(id) if walks.keys.contains(id))
        }
        Stmt::Try {
            catch: Some(catch), ..
        } => matches!(&catch.param, Some((_, name)) if name.starts_with("__perry_body_err_")),
        _ => false,
    }
}

/// Remember the locals of a walk whose parts are statements of their own.
fn begin(walks: &mut Walks, id: LocalId, init: &Expr) {
    if let Some(args) = runtime_call(init, &["arrayRecordNeedsIterator"]) {
        // A literal pattern source has no array and no argument.
        if let Some(Expr::LocalSet(source, _) | Expr::LocalGet(source)) = args.first() {
            walks.begun += 1;
            walks.record.insert(*source);
        }
        return;
    }
    if let Some(args) = runtime_call(init, &["arrayRecordPayload"]) {
        walks.record.extend(args.iter().filter_map(|arg| match arg {
            Expr::LocalSet(id, _) => Some(*id),
            _ => None,
        }));
        return;
    }
    match init {
        Expr::Conditional { then_expr, .. }
            if runtime_call(then_expr, &["iteratorNextMethod"]).is_some() =>
        {
            walks.record.insert(id);
        }
        Expr::ForInKeys(_) => {
            walks.begun += 1;
            walks.keys.insert(id);
        }
        Expr::Binary {
            op: BinaryOp::BitAnd,
            left,
            ..
        } => {
            if let Expr::PropertyGet {
                object, property, ..
            } = left.as_ref()
                && property == "length"
                && matches!(object.as_ref(), Expr::LocalGet(keys) if walks.keys.contains(keys))
            {
                walks.keys.insert(id);
            }
        }
        _ => {}
    }
}

/// The store that releases a local of an IteratorRecord.
fn releases(walks: &Walks, stmt: &Stmt) -> bool {
    matches!(stmt, Stmt::Expr(Expr::LocalSet(id, value))
        if matches!(value.as_ref(), Expr::Undefined) && walks.record.contains(id))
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

/// In front of the call of a runtime entry that begins with a collection
/// (`JSON.parse`): the frame keeps no dead word over it.
pub(crate) fn collects_first(ctx: &mut FnCtx<'_>) {
    mark(ctx);
}

/// An array pattern has bound its names.
pub(super) fn pattern(ctx: &mut FnCtx<'_>) {
    ctx.func.walks.begun += 1;
    pattern_over(ctx);
}

fn pattern_over(ctx: &mut FnCtx<'_>) {
    if ctx.func.walks.loops > 0 {
        ctx.func.walks.owed = true;
    } else {
        mark(ctx);
    }
}

/// Lower `stmt` with `lower` and mark the end of the walk it is, or the walks
/// a labeled jump leaves.
pub(super) fn around(
    ctx: &mut FnCtx<'_>,
    stmt: &Stmt,
    lower: fn(&mut FnCtx<'_>, &Stmt) -> Result<()>,
) -> Result<()> {
    let walk = u32::from(is_walk(&ctx.func.walks, stmt));
    let is_loop = matches!(
        stmt,
        Stmt::For { .. } | Stmt::While { .. } | Stmt::DoWhile { .. }
    );
    if walk > 0 || is_loop {
        let walks = &mut ctx.func.walks;
        walks.begun += walk;
        walks.open += walk;
        walks.loops += u32::from(is_loop);
        let around = walks.owed;
        walks.owed = around && !is_loop;
        lower(ctx, stmt)?;
        let walks = &mut ctx.func.walks;
        walks.open -= walk;
        walks.loops -= u32::from(is_loop);
        let over = walk > 0 || walks.owed;
        walks.owed = around || (walks.owed && !is_loop);
        if over {
            mark(ctx);
        }
        return Ok(());
    }
    if (ctx.func.walks.open > 0 || ctx.func.walks.owed)
        && matches!(stmt, Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_))
    {
        mark(ctx);
    }
    lower(ctx, stmt)?;
    match stmt {
        Stmt::Let {
            id,
            init: Some(init),
            ..
        } => begin(&mut ctx.func.walks, *id, init),
        _ if releases(&ctx.func.walks, stmt) => pattern_over(ctx),
        _ => {}
    }
    Ok(())
}

/// At the start of a handler: a throw left the walks its `try` body began
/// (`before`: how many the function had begun in front of that body).
pub(super) fn caught(ctx: &mut FnCtx<'_>, before: u32) {
    if ctx.func.walks.begun != before {
        mark(ctx);
    }
}
