//! R-INLINE-PAYS: an inline site of a body that can record frames is admitted
//! only where the inlining pays (`inline_frames::prepare`).
//!
//! Inlining such a body copies all of it, its throw arms included, and every
//! copied call that can record frames adds a stack-map record and a chain.
//! Away from a loop the call it saves runs a bounded number of times, so the
//! copy is pure size. A site is admitted when
//! - the copy replaces the body: the callee has this one use and a linkage
//!   the inliner may drop, so the out-of-line body goes; or
//! - the call runs per iteration: its block is in a cycle of the caller's
//!   control flow and is not cold (it can avoid every `unreachable` and every
//!   edge `cold_paths` or a front end weighed unlikely), and the callee with
//!   what is inlined into it is at most [`HOT_BODY_MAX_INSTRUCTIONS`].
//!
//! Everything else gets call-site `noinline`, like a site [`prepare`] refuses
//! for want of a stack map: the call stays a call with its own frame.

use llvm_sys::LLVMLinkage;
use llvm_sys::core::*;
use llvm_sys::prelude::*;
use std::collections::{HashMap, HashSet};

/// Hot instructions of a body (with what is inlined into it) a site copies.
pub(super) const HOT_BODY_MAX_INSTRUCTIONS: usize = 320;

/// Hot instructions of the innermost cycle around a site: the saved call is
/// then a large share of each iteration.
pub(super) const HOT_LOOP_MAX_INSTRUCTIONS: usize = 1000;

/// The copies a module admits, in thousandths of its instructions.
pub(super) const COPY_BUDGET_PERMILLE: usize = 10;

/// The least budget of a module, in instructions: one small hot body
/// (a short loop helper, a recursive step) pays in a small program too,
/// where 1% would not hold one copy.
pub(super) const COPY_BUDGET_FLOOR: usize = 256;

/// An edge weighed at most 1 in this many is unlikely (LLVM's own
/// `llvm.expect` weights are 1 : 2000; `cold_paths` uses those).
const UNLIKELY_RATIO: u64 = 64;

fn blocks(f: LLVMValueRef) -> Vec<LLVMBasicBlockRef> {
    let mut out = Vec::new();
    unsafe {
        let mut b = LLVMGetFirstBasicBlock(f);
        while !b.is_null() {
            out.push(b);
            b = LLVMGetNextBasicBlock(b);
        }
    }
    out
}

fn successors(b: LLVMBasicBlockRef) -> Vec<LLVMBasicBlockRef> {
    unsafe {
        let t = LLVMGetBasicBlockTerminator(b);
        if t.is_null() {
            return Vec::new();
        }
        (0..LLVMGetNumSuccessors(t))
            .map(|i| LLVMGetSuccessor(t, i))
            .collect()
    }
}

/// `branch_weights` of a terminator, when it has them for every successor.
fn weights(t: LLVMValueRef, prof: u32) -> Option<Vec<u64>> {
    unsafe {
        let md = LLVMGetMetadata(t, prof);
        if md.is_null() {
            return None;
        }
        let n = LLVMGetMDNodeNumOperands(md) as usize;
        let mut ops: Vec<LLVMValueRef> = vec![std::ptr::null_mut(); n];
        LLVMGetMDNodeOperands(md, ops.as_mut_ptr());
        let mut len = 0u32;
        let tag = LLVMGetMDString(*ops.first()?, &mut len);
        if tag.is_null()
            || std::slice::from_raw_parts(tag.cast::<u8>(), len as usize) != b"branch_weights"
        {
            return None;
        }
        let w: Vec<u64> = ops[1..]
            .iter()
            .filter(|v| !LLVMIsAConstantInt(**v).is_null())
            .map(|v| LLVMConstIntGetZExtValue(*v))
            .collect();
        (w.len() == LLVMGetNumSuccessors(t) as usize).then_some(w)
    }
}

/// Where a call sits in its function's control flow.
pub(super) struct Shape {
    /// Block -> hot instructions of the innermost cycle holding it.
    loop_size: HashMap<usize, usize>,
    cold: HashSet<usize>,
}

impl Shape {
    pub(super) fn of(f: LLVMValueRef, prof: u32) -> Shape {
        let bs = blocks(f);
        let idx: HashMap<usize, usize> = bs
            .iter()
            .enumerate()
            .map(|(i, b)| (*b as usize, i))
            .collect();
        let succ: Vec<Vec<usize>> = bs
            .iter()
            .map(|b| {
                successors(*b)
                    .iter()
                    .filter_map(|s| idx.get(&(*s as usize)).copied())
                    .collect()
            })
            .collect();
        let n = bs.len();
        // Cold: cannot avoid `unreachable` (every way on is cold), or entered
        // only over unlikely edges.
        let mut cold: HashSet<usize> = HashSet::new();
        let mut unlikely_in: HashMap<usize, (usize, usize)> = HashMap::new(); // (unlikely, all)
        for (i, b) in bs.iter().enumerate() {
            let t = unsafe { LLVMGetBasicBlockTerminator(*b) };
            if t.is_null() {
                continue;
            }
            if unsafe { !LLVMIsAUnreachableInst(t).is_null() } {
                cold.insert(i);
            }
            let w = weights(t, prof);
            let total: u64 = w.as_ref().map(|w| w.iter().sum()).unwrap_or(0);
            for (k, &s) in succ[i].iter().enumerate() {
                let e = unlikely_in.entry(s).or_insert((0, 0));
                e.1 += 1;
                if let Some(w) = &w
                    && total > 0
                    && w[k].saturating_mul(UNLIKELY_RATIO) <= total
                {
                    e.0 += 1;
                }
            }
        }
        for (&s, &(u, all)) in &unlikely_in {
            if u > 0 && u == all {
                cold.insert(s);
            }
        }
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (p, ss) in succ.iter().enumerate() {
            for &s in ss {
                if s != p {
                    preds[s].push(p);
                }
            }
        }
        loop {
            let mut grew = false;
            for i in 0..n {
                if !cold.contains(&i)
                    && !succ[i].is_empty()
                    && succ[i].iter().all(|s| cold.contains(s))
                {
                    cold.insert(i);
                    grew = true;
                }
            }
            // Entered only from cold blocks.
            for s in 0..n {
                if !cold.contains(&s)
                    && !preds[s].is_empty()
                    && preds[s].iter().all(|p| cold.contains(p))
                {
                    cold.insert(s);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        // Innermost cycles: strongly connected components, then the same
        // inside each with the edges into its headers (entered from outside)
        // removed, until no cycle is left.
        let hot_len: Vec<usize> = (0..n)
            .map(|i| {
                if cold.contains(&i) {
                    0
                } else {
                    block_len(bs[i])
                }
            })
            .collect();
        let mut loop_size: HashMap<usize, usize> = HashMap::new();
        let all: Vec<usize> = (0..n).collect();
        // (blocks, is a cycle found by an earlier step). Every step below the
        // first removes the edges into the set's headers, so each component it
        // finds lacks at least the headers: the sets shrink and the walk ends.
        let mut work: Vec<(Vec<usize>, bool)> = vec![(all, false)];
        while let Some((set, cycle)) = work.pop() {
            let inside: HashSet<usize> = set.iter().copied().collect();
            // Headers: entered from outside the set (or the function entry).
            let headers: HashSet<usize> = if cycle {
                set.iter()
                    .copied()
                    .filter(|&b| b == 0 || preds[b].iter().any(|p| !inside.contains(p)))
                    .collect()
            } else {
                HashSet::new()
            };
            // A cycle nothing enters is not reachable from the entry: no
            // execution runs it, and with no header there is no edge to
            // remove, so it is not split further (it would come back whole).
            if cycle && headers.is_empty() {
                continue;
            }
            let edges = |v: usize| -> Vec<usize> {
                succ[v]
                    .iter()
                    .copied()
                    .filter(|w| inside.contains(w) && !headers.contains(w))
                    .collect()
            };
            for comp in sccs(&set, &edges) {
                let cyclic = comp.len() > 1 || edges(comp[0]).contains(&comp[0]);
                if !cyclic {
                    continue;
                }
                let size: usize = comp.iter().map(|&b| hot_len[b]).sum();
                for &b in &comp {
                    loop_size.insert(bs[b] as usize, size);
                }
                work.push((comp, true));
            }
        }
        Shape {
            loop_size,
            cold: cold.into_iter().map(|i| bs[i] as usize).collect(),
        }
    }

    /// (hot instructions of the innermost cycle holding the call, cold).
    pub(super) fn site(&self, call: LLVMValueRef) -> (Option<usize>, bool) {
        let b = unsafe { LLVMGetInstructionParent(call) } as usize;
        (self.loop_size.get(&b).copied(), self.cold.contains(&b))
    }

    /// Instructions outside cold blocks.
    pub(super) fn hot_instructions(&self, f: LLVMValueRef) -> usize {
        blocks(f)
            .into_iter()
            .filter(|b| !self.cold.contains(&(*b as usize)))
            .map(block_len)
            .sum()
    }
}

/// Every instruction of `f`, cold arms included: what a copy costs.
pub(super) fn instruction_count(f: LLVMValueRef) -> usize {
    blocks(f).into_iter().map(block_len).sum()
}

fn block_len(b: LLVMBasicBlockRef) -> usize {
    let mut n = 0;
    unsafe {
        let mut i = LLVMGetFirstInstruction(b);
        while !i.is_null() {
            n += 1;
            i = LLVMGetNextInstruction(i);
        }
    }
    n
}

/// Tarjan's strongly connected components of `nodes` under `edges`.
pub(super) fn sccs(nodes: &[usize], edges: &dyn Fn(usize) -> Vec<usize>) -> Vec<Vec<usize>> {
    let mut index: HashMap<usize, usize> = HashMap::new();
    let mut low: HashMap<usize, usize> = HashMap::new();
    let mut on: HashSet<usize> = HashSet::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    let mut next = 0usize;
    for &root in nodes {
        if index.contains_key(&root) {
            continue;
        }
        let mut work: Vec<(usize, Vec<usize>, usize)> = vec![(root, edges(root), 0)];
        index.insert(root, next);
        low.insert(root, next);
        next += 1;
        stack.push(root);
        on.insert(root);
        while let Some((v, succ, pos)) = work.last_mut() {
            let v = *v;
            if *pos < succ.len() {
                let w = succ[*pos];
                *pos += 1;
                if let std::collections::hash_map::Entry::Vacant(e) = index.entry(w) {
                    e.insert(next);
                    low.insert(w, next);
                    next += 1;
                    stack.push(w);
                    on.insert(w);
                    let e = edges(w);
                    work.push((w, e, 0));
                } else if on.contains(&w) {
                    let m = low[&v].min(index[&w]);
                    low.insert(v, m);
                }
                continue;
            }
            work.pop();
            if let Some((u, _, _)) = work.last() {
                let m = low[u].min(low[&v]);
                low.insert(*u, m);
            }
            if low[&v] == index[&v] {
                let mut comp = Vec::new();
                loop {
                    let w = stack.pop().expect("tarjan stack");
                    on.remove(&w);
                    comp.push(w);
                    if w == v {
                        break;
                    }
                }
                out.push(comp);
            }
        }
    }
    out
}

/// The body goes once its one use is inlined: one use, a linkage the
/// inliner may drop.
pub(super) fn copy_replaces_body(f: LLVMValueRef) -> bool {
    unsafe {
        let first = LLVMGetFirstUse(f);
        let single = !first.is_null() && LLVMGetNextUse(first).is_null();
        let local = matches!(
            LLVMGetLinkage(f),
            LLVMLinkage::LLVMInternalLinkage
                | LLVMLinkage::LLVMPrivateLinkage
                | LLVMLinkage::LLVMLinkOnceODRLinkage
                | LLVMLinkage::LLVMLinkOnceAnyLinkage
        );
        single && local
    }
}

/// The limits of [`admit`]; `PERRY_INLINE_PAYS_*` override them for
/// measurement (`PERRY_INLINE_PAYS=all` admits every site, `=single` only
/// copies that replace their body).
pub(super) struct Limits {
    pub(super) all: bool,
    single_only: bool,
    body: usize,
    iteration: usize,
    permille: usize,
    floor: usize,
}

impl Limits {
    pub(super) fn from_env() -> Limits {
        let mode = std::env::var("PERRY_INLINE_PAYS").unwrap_or_default();
        let num = |key: &str, default: usize| -> usize {
            std::env::var(key)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(default)
        };
        Limits {
            all: mode == "all",
            single_only: mode == "single",
            body: num("PERRY_INLINE_PAYS_MAX", HOT_BODY_MAX_INSTRUCTIONS),
            iteration: num("PERRY_INLINE_PAYS_LOOP", HOT_LOOP_MAX_INSTRUCTIONS),
            permille: num("PERRY_INLINE_PAYS_BUDGET", COPY_BUDGET_PERMILLE),
            floor: num("PERRY_INLINE_PAYS_FLOOR", COPY_BUDGET_FLOOR),
        }
    }
}

/// One inline site [`admit`] judges.
pub(super) struct Site {
    pub(super) caller: LLVMValueRef,
    pub(super) call: LLVMValueRef,
    pub(super) callee: LLVMValueRef,
    /// The caller calls itself directly.
    pub(super) recursive: bool,
}

/// Each function's [`Shape`], computed once.
struct Shapes {
    prof: u32,
    map: HashMap<usize, Shape>,
}

impl Shapes {
    fn get(&mut self, f: LLVMValueRef) -> &Shape {
        let prof = self.prof;
        self.map
            .entry(f as usize)
            .or_insert_with(|| Shape::of(f, prof))
    }
}

/// A body's own size plus that of every inlinable body it calls (an upper
/// bound: what its copy holds once those are inlined into it). Memoized; a
/// cycle counts nothing more.
fn transitive(
    f: usize,
    callees: &HashMap<usize, Vec<usize>>,
    memo: &mut HashMap<usize, usize>,
    open: &mut HashSet<usize>,
    own: &mut dyn FnMut(LLVMValueRef) -> usize,
) -> usize {
    if let Some(&n) = memo.get(&f) {
        return n;
    }
    if !open.insert(f) {
        return 0;
    }
    let mut n = own(f as LLVMValueRef);
    for &c in callees.get(&f).map(Vec::as_slice).unwrap_or(&[]) {
        n += transitive(c, callees, memo, open, own);
    }
    open.remove(&f);
    memo.insert(f, n);
    n
}

/// The calls of `sites` whose inlining pays, and a verdict line per site
/// (for `PERRY_INLINE_PAYS_DIAG`). A copy that replaces its body is always
/// admitted; the hot sites, hottest (smallest iteration) first, while their
/// full copies fit max(1% of the module's instructions, the floor).
pub(super) fn admit(
    ctx: LLVMContextRef,
    definitions: &[LLVMValueRef],
    sites: &[Site],
    callees: &HashMap<usize, Vec<usize>>,
    limits: &Limits,
    diag: bool,
) -> (HashSet<usize>, HashMap<usize, String>) {
    let prof = unsafe { LLVMGetMDKindIDInContext(ctx, c"prof".as_ptr(), 4) };
    let mut shapes = Shapes {
        prof,
        map: HashMap::new(),
    };
    let module: usize = definitions.iter().map(|&f| instruction_count(f)).sum();
    let mut budget = (module * limits.permille / 1000).max(limits.floor);
    let (mut hot_memo, mut full_memo) = (HashMap::new(), HashMap::new());
    let mut admitted = HashSet::new();
    let mut verdicts = HashMap::new();
    let mut candidates: Vec<(usize, usize, usize)> = Vec::new(); // (iteration, copy, call)
    for site in sites {
        let (in_loop, cold) = shapes.get(site.caller).site(site.call);
        let size = transitive(
            site.callee as usize,
            callees,
            &mut hot_memo,
            &mut HashSet::new(),
            &mut |f| shapes.get(f).hot_instructions(f),
        );
        let copy = transitive(
            site.callee as usize,
            callees,
            &mut full_memo,
            &mut HashSet::new(),
            &mut |f| instruction_count(f),
        );
        let single = copy_replaces_body(site.callee);
        // One iteration: the innermost cycle, or the recursive body.
        let iteration = match in_loop {
            Some(l) => Some(l),
            None if site.recursive => Some(shapes.get(site.caller).hot_instructions(site.caller)),
            None => None,
        };
        let hot = !cold && size <= limits.body && iteration.is_some_and(|l| l <= limits.iteration);
        if diag {
            verdicts.insert(
                site.call as usize,
                format!(
                    "loop={in_loop:?} rec={} cold={cold} size={size} copy={copy} single={single}",
                    site.recursive
                ),
            );
        }
        if single {
            admitted.insert(site.call as usize);
        } else if hot && !limits.single_only {
            candidates.push((iteration.unwrap_or(0), copy, site.call as usize));
        }
    }
    // Equal sites in program order: the budget may not reach all of them, and
    // the address of a call differs from one compile to the next.
    candidates.sort_by_key(|&(iteration, copy, _)| (iteration, copy));
    for &(_, copy, call) in &candidates {
        if copy <= budget {
            budget -= copy;
            admitted.insert(call);
        }
    }
    if diag {
        eprintln!(
            "[perry] inline pays: module {module} instructions, {} candidates, budget left {budget}",
            candidates.len()
        );
    }
    (admitted, verdicts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inprocess::parse_ir_text;
    use inkwell::context::Context;
    use inkwell::values::AsValueRef;

    // An outer loop around an inner loop; a throw arm that cannot avoid
    // `unreachable`; an arm entered only over a 1 : 2000 edge.
    const IR: &str = r#"
declare void @g()
declare void @throw()
define void @f(i1 %c, i1 %d) {
entry:
  br label %outer
outer:
  call void @g()
  br label %inner
inner:
  call void @g()
  br i1 %c, label %inner, label %latch
latch:
  br i1 %d, label %rare, label %next
rare:
  call void @g()
  br label %next
next:
  br i1 %c, label %outer, label %exit
exit:
  br i1 %d, label %fail, label %done
fail:
  call void @throw()
  unreachable
done:
  ret void
}
define void @w(i1 %c) {
entry:
  br i1 %c, label %slow, label %fast, !prof !0
slow:
  call void @g()
  br label %fast
fast:
  ret void
}
!0 = !{!"branch_weights", i32 1, i32 2000}
"#;

    // A cycle no block outside it enters (dead code left behind a trap) has
    // no header: the nest walk must end on it.
    #[test]
    fn a_cycle_nothing_enters_ends_the_nest_walk() {
        let ir = r#"
declare void @g()
define void @f(i1 %c) {
entry:
  br label %live
live:
  call void @g()
  br i1 %c, label %live, label %done
done:
  ret void
dead_a:
  call void @g()
  br label %dead_b
dead_b:
  br i1 %c, label %dead_a, label %dead_b
}
"#;
        let context = Context::create();
        let module = parse_ir_text(&context, ir, "m").expect("parse");
        let f = module.get_function("f").expect("f").as_value_ref();
        let prof = unsafe {
            LLVMGetMDKindIDInContext(LLVMGetTypeContext(LLVMTypeOf(f)), c"prof".as_ptr(), 4)
        };
        let shape = Shape::of(f, prof);
        let sites = calls(f);
        assert_eq!(shape.site(sites[0]).0, Some(2), "the live loop is sized");
        assert!(
            shape.site(sites[1]).0.is_some(),
            "the dead cycle keeps its one size"
        );
    }

    fn calls(f: LLVMValueRef) -> Vec<LLVMValueRef> {
        let mut out = Vec::new();
        for b in blocks(f) {
            unsafe {
                let mut i = LLVMGetFirstInstruction(b);
                while !i.is_null() {
                    if !LLVMIsACallInst(i).is_null() {
                        out.push(i);
                    }
                    i = LLVMGetNextInstruction(i);
                }
            }
        }
        out
    }

    #[test]
    fn innermost_cycle_sizes_and_cold_arms() {
        let ctx = Context::create();
        let module = parse_ir_text(&ctx, IR, "inline_pays").unwrap();
        let prof = unsafe {
            LLVMGetMDKindIDInContext(
                LLVMGetModuleContext(module.as_mut_ptr()),
                c"prof".as_ptr(),
                4,
            )
        };
        let f = module.get_function("f").unwrap().as_value_ref();
        let shape = Shape::of(f, prof);
        let c = calls(f);
        // outer: g in the outer cycle (outer, inner, latch, rare, next:
        // 2 + 2 + 1 + 2 + 1 = 8); inner: its own 2-instruction cycle.
        assert_eq!(shape.site(c[0]), (Some(8), false));
        assert_eq!(shape.site(c[1]), (Some(2), false));
        assert_eq!(shape.site(c[2]), (Some(8), false));
        // The throw arm is cold and in no cycle.
        assert_eq!(shape.site(c[3]), (None, true));
        assert_eq!(shape.hot_instructions(f), instruction_count(f) - 2);
        let w = module.get_function("w").unwrap().as_value_ref();
        let shape = Shape::of(w, prof);
        assert_eq!(shape.site(calls(w)[0]), (None, true));
    }

    #[test]
    fn a_copy_replaces_only_a_single_use_local_body() {
        let ctx = Context::create();
        let ir = r#"
define internal void @once() { ret void }
define internal void @twice() { ret void }
define void @public() { ret void }
define void @user() {
  call void @once()
  call void @twice()
  call void @twice()
  call void @public()
  ret void
}
"#;
        let module = parse_ir_text(&ctx, ir, "inline_pays_single").unwrap();
        let body = |n: &str| module.get_function(n).unwrap().as_value_ref();
        assert!(copy_replaces_body(body("once")));
        assert!(!copy_replaces_body(body("twice")));
        assert!(!copy_replaces_body(body("public")));
    }

    /// Two sites that weigh the same and a budget for one: the first in the
    /// order given is inlined, wherever the calls lie in memory.
    #[test]
    fn equal_sites_are_admitted_in_program_order() {
        let ctx = Context::create();
        let ir = r#"
declare void @g()
define void @body() {
  call void @g()
  ret void
}
define void @user(i1 %c) {
entry:
  br label %one
one:
  call void @body()
  br i1 %c, label %one, label %two
two:
  call void @body()
  br i1 %c, label %two, label %done
done:
  ret void
}
"#;
        let module = parse_ir_text(&ctx, ir, "inline_pays_order").unwrap();
        let function = |n: &str| module.get_function(n).unwrap().as_value_ref();
        let (body, user) = (function("body"), function("user"));
        let limits = Limits {
            permille: 0,
            floor: instruction_count(body),
            ..Limits::from_env()
        };
        let calls = calls(user);
        for order in [[0, 1], [1, 0]] {
            let sites = order.map(|i| Site {
                caller: user,
                call: calls[i],
                callee: body,
                recursive: false,
            });
            let llvm = unsafe { LLVMGetModuleContext(module.as_mut_ptr()) };
            let (admitted, _) = admit(llvm, &[body, user], &sites, &HashMap::new(), &limits, false);
            assert_eq!(admitted, HashSet::from([calls[order[0]] as usize]));
        }
    }
}
