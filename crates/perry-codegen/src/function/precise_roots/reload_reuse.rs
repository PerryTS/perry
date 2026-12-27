//! Reuse a root reload across a stretch that cannot collect.
//!
//! Every read of a root slot is lowered to a load plus the
//! `ROOT_RELOAD_LAUNDER` identity (#9499), and every launder output is a
//! distinct opaque integer. Two reads of `this` in one loop body therefore
//! produce two unrelated bases as far as LLVM can tell: a store through the
//! first does not forward to a load through the second, the address arithmetic
//! is redone per access, and nothing derived from either can leave the loop.
//! On `this.rights &= a; this.rights |= b` that is a store, a reload of
//! `this`, a reload of the field and a second store per iteration.
//!
//! The launder is needed only where the slot's value can differ from the last
//! read: after a safepoint (a moving collection may have rewritten the slot)
//! or after a store to the slot. Between two reads with neither on ANY path
//! in between, the second read returns the first's bits, so it may name the
//! first's laundered integer instead of minting a new one.
//!
//! Soundness does not weaken the barrier:
//!
//! - What is reused is the launder's OUTPUT, an ordinary `i64`, never the
//!   `ptr addrspace(1)` it came from. No GC reference becomes the operand of
//!   two safepoints (the #9499 failure); there is no safepoint between the two
//!   reads at all.
//! - "No safepoint" is decided per path by a forward must-availability
//!   analysis (intersection at joins), so the reused value dominates the read
//!   it replaces and no path from it reaches the read through a collecting
//!   call. A loop back edge carrying a poll kills availability at the header.
//! - A call is a safepoint unless it carries `"gc-leaf-function"` at the call
//!   site (the parent lowering marks exactly the `gc_call_effects`
//!   `CannotCollect` callees and inline asm that way) or is a pure LLVM
//!   intrinsic from a short allowlist. Anything else, including every
//!   `invoke` that is not marked leaf, kills every availability.
//!
//! `PERRY_UNBOXED_CLASS_FIELDS=0` turns the pass off.
//! `PERRY_UNBOXED_CLASS_FIELDS=sabotage` is the test-only negative control:
//! it treats every call as unable to collect, i.e. it reuses reloads ACROSS
//! safepoints, which is exactly the stale-pointer bug the analysis exists to
//! prevent. `test-parity/language/class/class-field-loop-gc-pressure.ts`
//! must fail under it.

use super::super::ir_line::{Body, Line, Name, Op, Ty};
use std::collections::HashMap;

/// LLVM intrinsics that never lower to a call into the runtime. Anything with
/// `llvm.` not listed here is treated as a safepoint.
const PURE_INTRINSIC_PREFIXES: &[&str] = &[
    "llvm.aarch64.fjcvtzs",
    "llvm.read_register",
    "llvm.fabs.",
    "llvm.copysign.",
    "llvm.minnum.",
    "llvm.maxnum.",
    "llvm.minimum.",
    "llvm.maximum.",
    "llvm.sqrt.",
    "llvm.floor.",
    "llvm.ceil.",
    "llvm.trunc.",
    "llvm.rint.",
    "llvm.nearbyint.",
    "llvm.round.",
    "llvm.roundeven.",
    "llvm.ctlz.",
    "llvm.cttz.",
    "llvm.ctpop.",
    "llvm.bswap.",
    "llvm.bitreverse.",
    "llvm.fshl.",
    "llvm.fshr.",
    "llvm.smax.",
    "llvm.smin.",
    "llvm.umax.",
    "llvm.umin.",
    "llvm.abs.",
    "llvm.sadd.with.overflow.",
    "llvm.ssub.with.overflow.",
    "llvm.smul.with.overflow.",
    "llvm.uadd.with.overflow.",
    "llvm.usub.with.overflow.",
    "llvm.umul.with.overflow.",
    "llvm.fptosi.sat.",
    "llvm.fptoui.sat.",
    "llvm.expect.",
    "llvm.assume",
    "llvm.lifetime.",
    "llvm.prefetch",
];

/// `PERRY_UNBOXED_CLASS_FIELDS` value -> whether the pass runs.
fn switch_allows(value: Option<&str>) -> bool {
    !matches!(value, Some("0") | Some("off") | Some("false"))
}

pub(super) fn enabled() -> bool {
    switch_allows(std::env::var("PERRY_UNBOXED_CLASS_FIELDS").ok().as_deref())
}

/// `(X.rs4o, R)` when `line` and `next` are the parent lowering's reload,
/// `X.rs4p = load ptr addrspace(1), ptr R` and its launder.
fn reload(body: &Body, line: &Line, next: Option<&Line>) -> Option<(Name, Name)> {
    let (Op::Load { ty: Ty::Root, ptr }, Some(head)) = (line.op, line.result) else {
        return None;
    };
    let next = next?;
    let (Op::Launder { root }, Some(word)) = (next.op, next.result) else {
        return None;
    };
    let result = body.name(head).strip_suffix(".rs4p")?;
    (root == head && body.name(word).strip_suffix(".rs4o") == Some(result)).then_some((word, ptr))
}

/// The `.rs4o` whose bits a store of `value` into a root writes, when `value`
/// is the parent lowering's re-root of a re-read:
/// `%s = <root box>(i64 %b)`, `%b = bitcast double %v to i64`,
/// `%v = bitcast i64 %x.rs4o to double`.
fn stored_rs4o(body: &Body, defs: &[Op], value: Option<Name>) -> Option<Name> {
    let Op::RootBox { bits } = defs[value?.index()] else {
        return None;
    };
    let Op::WordCast { to: Ty::I64, src } = defs[bits.index()] else {
        return None;
    };
    let Op::WordCast {
        to: Ty::Double,
        src,
    } = defs[src.index()]
    else {
        return None;
    };
    body.name(src).ends_with(".rs4o").then_some(src)
}

/// Could executing `line` reach a safepoint?
fn may_collect(body: &Body, line: &Line) -> bool {
    let Op::Call(site) = line.op else {
        return false;
    };
    if site.leaf {
        return false;
    }
    let callee = site.callee.and_then(|callee| body.global(callee));
    site.invoke
        || !callee.is_some_and(|callee| {
            PURE_INTRINSIC_PREFIXES
                .iter()
                .any(|p| callee.starts_with(p))
        })
}

/// Per root slot, the laundered integer that still holds its bits.
type Avail = HashMap<Name, Name>;

struct Block {
    start: usize,
    end: usize,
    succs: Vec<usize>,
}

fn meet(into: &mut Option<Avail>, from: &Avail) -> bool {
    match into {
        None => {
            *into = Some(from.clone());
            true
        }
        Some(cur) => {
            let before = cur.len();
            cur.retain(|k, v| from.get(k) == Some(v));
            cur.len() != before
        }
    }
}

/// Walk one block's lines from `state`, returning the exit state. `emit`
/// receives each line and, for a reload whose value is available, the name to
/// reuse.
fn walk(
    body: &Body,
    defs: &[Op],
    block: &Block,
    sabotage: bool,
    mut state: Avail,
    mut emit: impl FnMut(usize, Option<Name>),
) -> Avail {
    let lines = &body.lines()[..block.end];
    let mut i = block.start;
    while i < block.end {
        let line = &lines[i];
        if let Some((word, root)) = reload(body, line, lines.get(i + 1)) {
            if let Some(&prev) = state.get(&root) {
                emit(i, Some(prev));
            } else {
                state.insert(root, word);
                emit(i, None);
                emit(i + 1, None);
            }
            i += 2;
            continue;
        }
        match line.op {
            // An unrecognised read of the slot: forget it.
            Op::Load { ty: Ty::Root, ptr } => {
                state.remove(&ptr);
            }
            // A store of a re-read's own bits (`bitcast` chain back to an
            // `.rs4o`) leaves the slot holding exactly those bits until the
            // next safepoint, so a later read of it may name them too.
            Op::Store {
                ty: Ty::Root,
                local,
                ptr,
                ..
            } => match stored_rs4o(body, defs, local) {
                Some(src) => {
                    state.insert(ptr, src);
                }
                None => {
                    state.remove(&ptr);
                }
            },
            _ if !sabotage && may_collect(body, line) => state.clear(),
            _ => {}
        }
        emit(i, None);
        i += 1;
    }
    state
}

/// Rewrite one lowered function body. Leaves it unchanged when the pass is
/// off or finds nothing to reuse.
pub(in crate::function) fn reuse_root_reloads(body: &mut Body) {
    if !enabled() {
        return;
    }
    let sabotage = std::env::var("PERRY_UNBOXED_CLASS_FIELDS").as_deref() == Ok("sabotage");
    reuse_with(body, sabotage)
}

#[cfg(test)]
fn reuse(ir: &str) -> String {
    let mut body = Body::parse(ir.to_string());
    reuse_with(&mut body, false);
    body.into_text()
}

fn reuse_with(body: &mut Body, sabotage: bool) {
    let lines = body.lines();
    if !lines
        .iter()
        .any(|line| matches!(line.op, Op::Launder { .. }))
    {
        return;
    }
    let mut defs = vec![Op::Other; body.name_count()];
    for line in lines {
        if let Some(result) = line.result {
            defs[result.index()] = line.op;
        }
    }
    // Blocks: the text before the first label is the entry block.
    let mut blocks: Vec<Block> = Vec::new();
    let mut block_of: Vec<Option<usize>> = vec![None; body.name_count()];
    let mut start = 0usize;
    for (i, line) in lines.iter().enumerate() {
        if let Op::Label { name, .. } = line.op {
            if i > start || blocks.is_empty() {
                blocks.push(Block {
                    start,
                    end: i,
                    succs: Vec::new(),
                });
            }
            block_of[name.index()] = Some(blocks.len());
            start = i + 1;
        }
    }
    blocks.push(Block {
        start,
        end: lines.len(),
        succs: Vec::new(),
    });
    for b in &mut blocks {
        for line in &lines[b.start..b.end] {
            for target in body.targets(line) {
                match block_of[target.index()] {
                    Some(idx) => b.succs.push(idx),
                    // An edge we cannot resolve: refuse the whole function.
                    None => return,
                }
            }
        }
    }

    // Forward must-availability to a fixpoint. `None` = not yet reached.
    // The function's entry: the first labeled block (the `define` line's
    // pseudo-block falls into it without an edge), or the pseudo-block itself
    // when the body has no labels. A block nothing branches to is otherwise
    // unreachable — the dead arm of a branch folded at emission — and stays
    // unvisited, so it cannot weaken a join it never reaches.
    let entry_block = if blocks.len() > 1 { 1 } else { 0 };
    let mut entry: Vec<Option<Avail>> = vec![None; blocks.len()];
    let mut work: Vec<usize> = vec![entry_block];
    let mut queued = vec![false; blocks.len()];
    entry[entry_block] = Some(Avail::new());
    queued[entry_block] = true;
    let mut steps = 0usize;
    while let Some(b) = work.pop() {
        queued[b] = false;
        steps += 1;
        if steps > blocks.len().saturating_mul(64).max(4096) {
            // Pathological CFG: keep the original lowering.
            return;
        }
        let state = entry[b].clone().unwrap_or_default();
        let exit = walk(body, &defs, &blocks[b], sabotage, state, |_, _| {});
        for &s in &blocks[b].succs {
            if meet(&mut entry[s], &exit) && !queued[s] {
                queued[s] = true;
                work.push(s);
            }
        }
    }

    // `(line of the reload's head, the integer it reuses)`, in line order.
    let mut reused: Vec<(usize, Name)> = Vec::new();
    for (block, entry) in blocks.iter().zip(entry) {
        let state = entry.unwrap_or_default();
        walk(body, &defs, block, sabotage, state, |i, prev| {
            if let Some(prev) = prev {
                reused.push((i, prev));
            }
        });
    }
    let mut next = reused.into_iter().peekable();
    if next.peek().is_none() {
        return;
    }
    let mut reuse = None;
    body.rewrite(|out, i, line| {
        if let Some((_, prev)) = next.next_if(|reused| reused.0 == i) {
            // The head goes; its launder, the next line, names `prev`.
            reuse = Some(prev);
            return;
        }
        let (Some(prev), Some(word)) = (reuse.take(), line.result) else {
            return out.keep(line);
        };
        let body = out.body();
        let text = format!("  %{} = add i64 %{}, 0\n", body.name(word), body.name(prev));
        out.push(&text);
    });
}

#[cfg(test)]
#[path = "reload_reuse_tests.rs"]
mod tests;
